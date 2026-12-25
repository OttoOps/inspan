use std::time::Duration;

use crate::common::*;
use crate::merge_answer;
use inspan::board::{BOARD, Tracker, card_text, parse_issue, parse_remote, reply_options};
use inspan::config::Config;
use inspan::fake::{Failure, LimitedHarness, PrCounts, Rule, project, pull_request, thread};
use inspan::harness::Features;
use inspan::server;
use serde_json::{Value, json};

const GATE: &str = "PR #81 is green and reviewed.\n\
**ACTION NEEDED:** reply \"merge\" to merge #81, or reply \"merge and deploy\" to ship it too, here: https://github.com/o/widgets/pull/81";

pub(crate) async fn join_board(h: &H, who: &str, label: &str) {
    h.wf(who, "join", json!({"parent": BOARD, "label": label, "role": "ticket"})).await;
}

fn cards(h: &H) -> Vec<Value> {
    h.app.wf.cards().unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

fn sent_to(h: &H, id: &str) -> Vec<Value> {
    h.sent().into_iter().filter(|s| s["threadId"] == id).collect()
}

#[test]
fn parsing_issues_remotes_and_options() {
    let i = parse_issue("https://github.com/Acme/widgets/issues/41#issuecomment-1").unwrap();
    assert_eq!(i.tracker, Tracker::Github);
    assert_eq!(i.host.as_deref(), Some("github.com"));
    assert_eq!((i.scope.as_str(), i.key.as_str()), ("Acme/widgets", "41"));
    assert_eq!(i.url(), Some("https://github.com/Acme/widgets/issues/41"));
    assert_eq!(i.label(), "widgets#41");
    assert_eq!(i.slug(), "Acme/widgets#41");
    assert_eq!(parse_issue("Acme/widgets#7").unwrap().key, "7");
    assert_eq!(parse_issue("github.com/o/r/issues/3").unwrap().scope, "o/r");
    assert!(parse_issue("https://gitlab.com/o/r/issues/3").is_none());
    assert!(parse_issue("o/r#0").is_none());
    for url in [
        "git@github.com:Acme/WIDGETS.git",
        "https://github.com/acme/widgets",
        "https://x-access-token:abc@github.com/Acme/widgets.git",
        "ssh://git@github.com:22/Acme/widgets.git",
    ] {
        let remote = parse_remote(url).unwrap_or_else(|| panic!("{url}"));
        assert_eq!(remote.host, "github.com", "{url}");
        assert!(remote.path.eq_ignore_ascii_case("acme/widgets"), "{url}: {}", remote.path);
    }
    let gl = parse_remote("git@gitlab.com:o/r.git").unwrap();
    assert_eq!((gl.host.as_str(), gl.path.as_str()), ("gitlab.com", "o/r"));
    assert_eq!(reply_options(GATE), ["merge", "merge and deploy"]);
    assert_eq!(reply_options("Reply 'yes' or reply \u{201c}no\u{201d}; prereply \"x\""), ["yes", "no"]);
    assert!(card_text(GATE).starts_with("reply \"merge\" to merge #81"));
    assert_eq!(card_text("\n  first line\nsecond"), "first line");
    assert_eq!(card_text("Intro\n**ACTION NEEDED:**\n**ACTION NEEDED:** merge #81"), "Intro");
}

#[test]
fn every_quoted_answer_on_an_action_line_is_an_option() {
    let corpus: &[(&str, &[&str])] = &[
        (
            "**ACTION NEEDED:** reply how to track the finding (...): \"advisory\" for a private \
             security advisory, \"issue\" for a public issue, or \"nothing\", here: https://github.com/acme/widgets/pull/37",
            &["advisory", "issue", "nothing"],
        ),
        (
            "**ACTION NEEDED:** reply \"file follow-ups\" to open issues for the 3 items deferred from #39 (...), or \"no follow-ups\", here: acme/widgets#39",
            &["file follow-ups", "no follow-ups"],
        ),
        (
            "**ACTION NEEDED:** reply \"merge\" to merge #81, or review it first, here: https://github.com/acme/widgets/pull/81",
            &["merge"],
        ),
        (
            "**ACTION NEEDED:** reply \"merge and deploy\" to merge #81 and push content/v1.4.2, or \"merge\" alone, \
             or review it first, here: https://github.com/acme/widgets/pull/81",
            &["merge and deploy", "merge"],
        ),
        (
            "**ACTION NEEDED:** reply \"deploy\" to push content/v1.4.2, or review it first, here: https://github.com/acme/widgets/pull/81",
            &["deploy"],
        ),
        (
            "**ACTION NEEDED:** reopen #81, then reply \"merge\" to merge it, here: https://github.com/acme/widgets/pull/81",
            &["merge"],
        ),
        (
            "**ACTION NEEDED:** reply \"advisory\" to open a private security advisory, reply \"issue\" to file a \
             public issue, or reply \"nothing\" to leave it, here: https://github.com/acme/widgets/pull/37",
            &["advisory", "issue", "nothing"],
        ),
        ("**ACTION NEEDED:** answer \"A\", \"B\", or \"C\"", &["A", "B", "C"]),
        ("**ACTION NEEDED:** Say \u{201c}ship it\u{201d} or \u{201c}hold\u{201d}", &["ship it", "hold"]),
        (
            "**ACTION NEEDED:** reply 'keep' or \u{2018}drop\u{2019} for the user's draft, here: acme/widgets#5",
            &["keep", "drop"],
        ),
        ("**ACTION NEEDED:** reply 'the user's call' or 'skip'", &["the user's call", "skip"]),
        ("**ACTION NEEDED:** don't reply 'yet', it's \u{2018}pending\u{2019}", &["yet", "pending"]),
        ("**ACTION NEEDED:** in \"draft\" mode, reply \"go\"", &["go"]),
        ("**ACTION NEEDED:** replying \"x\" or essay \"y\" does nothing", &[]),
        ("**ACTION NEEDED:** change \"no reply\" to \"pending\", then reply \"done\" or \"skip\"", &["done", "skip"]),
        ("**ACTION NEEDED:** set reply_mode \"on\" or auto_reply \"x\", then answer \"ok\"", &["ok"]),
        ("**ACTION NEEDED:** start the code-mode service, here: `inspan serve`", &[]),
        ("**ACTION NEEDED:** reply \"\", \"   \", or \"Merge\" or \"merge\"", &["Merge"]),
    ];
    for (line, want) in corpus {
        assert_eq!(reply_options(line), *want, "{line}");
    }
}

#[test]
fn quoted_text_off_the_action_line_makes_no_button() {
    let body = "Earlier the user said \"ship it\", and the reviewer asked us to reply \"later\".\n\
        **ACTION NEEDED:** reply \"merge\" to merge #81, here: https://github.com/acme/widgets/pull/81\n\
        Notes: \"draft\" mode was off.";
    assert_eq!(reply_options(body), ["merge"]);
    let none = "We reply \"merge\" on green.\n**ACTION NEEDED:** review #81 first, here: acme/widgets#81";
    assert!(reply_options(none).is_empty());
    let two = "**ACTION NEEDED:** reply \"merge\" to merge #81\n**ACTION NEEDED:** answer \"retry\" or \"skip\" for the flaky check";
    assert_eq!(reply_options(two), ["merge", "retry", "skip"]);
    let many: String = (1..=12).map(|n| format!(" \"o{n}\"")).collect();
    assert_eq!(reply_options(&format!("**ACTION NEEDED:** reply{many}")).len(), 8);
    let long = format!("**ACTION NEEDED:** reply \"{}\" or \"ok\"", "x".repeat(61));
    assert_eq!(reply_options(&long), ["ok"]);
}

#[tokio::test]
async fn glance_keeps_context_missing_from_the_first_line_or_a_quoted_marker() {
    let long = format!("{}Please confirm the pilot rollout. {}", "Checked. ".repeat(50), "x".repeat(2000));
    for body in [
        "Checks passed.\n\nPlease confirm the pilot rollout.",
        "Earlier “**ACTION NEEDED:** reply ‘hold’.” Action: publish the pilot.",
        "The old note read “\n\n**ACTION NEEDED:** reply ‘hold’.\n\nEnd.”\nPlease publish the pilot.",
        &long,
        GATE,
    ] {
        let h = H::new();
        join_board(&h, TICKET, "widgets#41").await;
        h.wf(TICKET, "send", json!({"kind": "gate", "body": body})).await;
        let card = &snapshot(&h)["cards"][0];
        assert_eq!(card["text"], card_text(body));
        assert_eq!(card["options"], json!(reply_options(body)));
        if body == long {
            let preview = card["glanceText"].as_str().unwrap();
            assert!(preview.contains("Please confirm the pilot rollout."));
            assert_eq!(preview.chars().count(), 2003);
            assert_eq!((&card["textCut"], &card["glanceCut"]), (&json!(true), &json!(true)));
        } else {
            assert_eq!(card["glanceText"].as_str(), Some(body));
            assert_eq!((&card["textCut"], &card["glanceCut"]), (&Value::Null, &Value::Null));
        }
    }
}

#[tokio::test]
async fn a_card_cut_short_of_a_link_says_so_and_keeps_the_link_out() {
    let link = "[the release PR](https://github.com/acme/widgets/pull/81)";
    let line = format!("{}Please confirm {link} for the pilot.", "Checked. ".repeat(40));
    let body = format!("{line}\n\n{}See {link}.", "Checked. ".repeat(171));
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": body})).await;
    let card = &snapshot(&h)["cards"][0];
    let text = card["text"].as_str().unwrap();
    assert!(text.ends_with("Checked. Please confirm..."), "{text}");
    assert!(text.chars().count() < 400);
    assert_eq!(card["textCut"], json!(true));
    let glance = card["glanceText"].as_str().unwrap();
    assert!(glance.starts_with(&line) && glance.ends_with("Checked. See..."), "{glance}");
    assert!(glance.chars().count() < 2000);
    assert_eq!(card["glanceCut"], json!(true));
}

#[tokio::test]
async fn a_gate_to_the_board_becomes_a_card_with_its_reply_buttons() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    assert_eq!(r["delivery"], "board");
    assert_eq!(r["card"], "a1");
    let c = cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["id"], "a1");
    assert_eq!(c[0]["kind"], "gate");
    assert_eq!(c[0]["label"], "widgets#41");
    assert_eq!(c[0]["ticket"], TICKET);
    assert_eq!(c[0]["link"], "https://t3/mcp:ticket");
    assert_eq!(c[0]["handle"], r["handle"]);
    assert_eq!(c[0]["options"], json!(["merge", "merge and deploy"]));
    assert!(c[0]["text"].as_str().unwrap().starts_with("reply \"merge\""));
    assert!(h.sent().is_empty(), "nothing goes to T3: {:?}", h.sent());
}

#[tokio::test]
async fn blockers_and_reports_become_cards_and_events_only_feed() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "blocker", "ask": "Need an AWS SSO login"})).await;
    h.wf(TICKET, "send", json!({"kind": "report", "body": "Worker 2 died twice"})).await;
    let r = h.wf(TICKET, "send", json!({"kind": "event", "body": "PR 1/2 merged", "wake": true})).await;
    assert_eq!(r["delivery"], "noted");
    h.wf(TICKET, "send", json!({"kind": "note", "body": "starting PR 2/2"})).await;
    let kinds: Vec<Value> = cards(&h).iter().map(|c| c["kind"].clone()).collect();
    assert_eq!(kinds, [json!("blocker"), json!("report")]);
    assert_eq!(cards(&h)[0]["ask"], "Need an AWS SSO login");
    assert_eq!(cards(&h)[0]["text"], "Need an AWS SSO login");
    let feed = h.wf(TICKET, "feed", json!({})).await;
    let heads: Vec<&str> = feed.as_array().unwrap().iter().map(|f| f["head"].as_str().unwrap()).collect();
    assert_eq!(heads, ["starting PR 2/2", "PR 1/2 merged"]);
    assert_eq!(feed[0]["label"], "widgets#41");
    assert!(h.sent().is_empty());
    assert!(h.app.store.outbox_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_handoff_resolves_the_tickets_cards_and_marks_it_done() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, WORKER, "widgets#42").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    h.wf(TICKET, "send", json!({"kind": "blocker", "ask": "stuck"})).await;
    h.wf(WORKER, "send", json!({"kind": "blocker", "ask": "other ticket"})).await;
    let r = h.wf(TICKET, "send", json!({"kind": "handoff", "body": "merged and deployed"})).await;
    assert_eq!(r["closed"], true);
    let left = cards(&h);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["label"], "widgets#42");
    let tree = h.app.wf.tree().unwrap();
    let t = tree.iter().find(|t| t["label"] == "widgets#41").unwrap();
    assert_eq!((t["done"].clone(), t["status"].clone()), (json!(true), json!("done")));
    assert!(h.sent().is_empty());
}

#[tokio::test]
async fn an_ask_can_see_finished_tickets_and_resolved_cards() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "merged and deployed"})).await;
    let open = result(
        &h.exec(
            "async () => ({ b: (await wf.board({ parent: 'board' })).children.length, c: (await wf.cards()).length })",
        )
        .await,
    );
    assert_eq!(open, json!({"b": 0, "c": 0}));
    let all = result(
        &h.exec(
            "async () => ({ b: (await wf.board({ parent: 'board', all: true })).children.map(c => c.label), \
             c: (await wf.cards({ all: true })).map(c => [c.id, c.kind, typeof c.resolved, c.resolution]) })",
        )
        .await,
    );
    assert_eq!(all["b"], json!(["widgets#41"]));
    assert_eq!(all["c"][0][0], "a1");
    assert_eq!(all["c"][0][1], "gate");
    assert_eq!(all["c"][0][2], "string");
    assert!(all["c"][0][3].is_string());
    assert!(inspan::board::ask_brief("q", Some(&[])).contains("all: true"));
}

#[tokio::test]
async fn clearing_the_gate_in_the_ticket_resolves_its_gate_card() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    h.wf(TICKET, "send", json!({"kind": "blocker", "ask": "also this"})).await;
    h.wf(TICKET, "gate", json!({"clear": true})).await;
    let left = cards(&h);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["kind"], "blocker");
}

#[tokio::test]
async fn a_newer_gate_supersedes_the_old_gate_card() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": "reply \"go\" to split"})).await;
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    assert_eq!(r["card"], "a2");
    let left = cards(&h);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["id"], "a2");
}

#[tokio::test]
async fn execute_can_list_answer_and_see_the_whole_board() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "#41 PR 1/2"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let out = h.exec("async () => (await wf.cards()).map(c => c.id + ':' + c.options.join('|'))").await;
    assert_eq!(result(&out), json!(["a1:merge|merge and deploy"]));
    let b = result(&h.exec("async () => wf.board({ parent: 'board' })").await);
    assert_eq!(b["children"][0]["label"], "widgets#41");
    assert_eq!(b["children"][0]["workers"][0]["label"], "#41 PR 1/2");
    assert_eq!(b["cards"], 1);
    let r = result(&h.exec("async () => wf.answer('a1', 'merge')").await);
    assert_eq!(r["delivery"], "sent");
    assert_eq!(sent_to(&h, TICKET).len(), 1);
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn launch_ticket_maps_the_repo_to_a_project_and_preregisters_the_link() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-docs", "/src/docs"), project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/docs", "git@github.com:Acme/docs.git");
    h.remotes.set("/src/widgets", "https://github.com/acme/WIDGETS.git");
    let out = h
        .exec("async () => wf.launchTicket({ issue: 'https://github.com/Acme/widgets/issues/41', title: 'Fix the grader' })")
        .await;
    let r = result(&out);
    assert_eq!(r["ok"], true);
    assert_eq!(r["label"], "widgets#41");
    assert_eq!(r["projectId"], "p-widgets");
    let l = &h.fake.launched()[0];
    assert_eq!(l["projectId"], "p-widgets");
    assert_eq!(l["title"], "widgets#41: Fix the grader");
    assert!(l.get("workspaceStrategy").is_none());
    assert_eq!(l["modelSelection"]["model"], "claude-opus-5-5");
    assert_eq!(l["modelSelection"]["options"], json!([{"id": "effort", "value": "high"}]));
    let msg = l["message"].as_str().unwrap();
    assert!(msg.starts_with("Work https://github.com/Acme/widgets/issues/41 with the inspan-ticket skill."), "{msg}");
    assert!(
        msg.contains(
            r#"wf.join({ parent: "board", label: "widgets#41", role: "ticket", issue: "Acme/widgets#41", launchId: ""#
        ),
        "{msg}"
    );
    let pending = h.app.store.pending_all().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].parent, BOARD);
    assert_eq!(pending[0].thread.as_deref(), Some("launch:1"));
    let tree = h.app.wf.tree().unwrap();
    assert_eq!(tree[0]["joined"], false);
    assert_eq!((&tree[0]["status"], &tree[0]["launch"]), (&json!("launching"), &json!("joining")));
    assert_eq!(tree[0]["repo"], "acme/WIDGETS");
    assert_eq!(tree[0]["project"], json!({"id": "p-widgets", "title": "p-widgets"}));
    assert_eq!(tree[0]["title"], "widgets#41: Fix the grader");
    assert_eq!(tree[0]["issue"], "Acme/widgets#41");
    let again = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    assert!(err_text(&again).contains("has not joined yet"), "{}", again.text);
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let ln = h.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!(ln.params.down, 75);
    assert_eq!(ln.identity.issue.as_deref(), Some("Acme/widgets#41"));
}

#[tokio::test]
async fn a_relaunched_issue_keeps_its_label_after_each_ticket_closes() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    for _ in 0..3 {
        let r = result(&h.exec("async () => wf.launchTicket({ issue: 'o/widgets#7' })").await);
        assert_eq!(r["label"], "widgets#7", "{r}");
        let thread = r["thread"].as_str().unwrap().to_string();
        h.wf(&thread, "join", json!({"parent": BOARD, "label": "widgets#7", "role": "ticket"})).await;
        let done = h.wf(&thread, "send", json!({"kind": "handoff", "body": "done"})).await;
        assert_eq!(done["closed"], true, "{done}");
    }
}

#[tokio::test]
async fn launch_ticket_carries_the_parent_issue_and_part_to_the_ticket_link() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
    let out = h
        .exec(
            "async () => wf.launchTicket({ issue: 'acme/widgets#115', \
             parentIssue: 'https://github.com/acme/widgets/issues/105', part: '1/4' })",
        )
        .await;
    assert_eq!(result(&out)["ok"], true, "{}", out.text);
    let msg = h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    let call = msg.lines().find(|l| l.starts_with("async () =>")).expect("join call in brief");
    assert!(
        call.contains(
            r#"role: "ticket", issue: "acme/widgets#115", parentIssue: "acme/widgets#105", part: "1/4", launchId: ""#
        ),
        "{call}"
    );
    let tree = h.app.wf.tree().unwrap();
    assert_eq!(
        (&tree[0]["issue"], &tree[0]["parentIssue"], &tree[0]["part"]),
        (&json!("acme/widgets#115"), &json!("acme/widgets#105"), &json!("1/4"))
    );
    h.exec_as("launch:1", call).await;
    let tree = h.app.wf.tree().unwrap();
    assert_eq!(tree[0]["joined"], true);
    assert_eq!(tree[0]["issue"], "acme/widgets#115");
    assert_eq!(tree[0]["parentIssue"], "acme/widgets#105");
    assert_eq!(tree[0]["part"], "1/4");
}

#[tokio::test]
async fn launch_ticket_refuses_a_bad_part_before_launching() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
    let out = h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#115', part: '5/4' })").await;
    assert!(err_text(&out).contains("part \"5/4\" must be n/N"), "{}", out.text);
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

fn dispatch_projects(h: &H) {
    let mut codemode = project("p-codemode", "/src/inspan");
    codemode["title"] = json!("inspan");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), codemode]);
    h.remotes.set("/src/inspan", "git@github.com:Acme/inspan.git");
}

#[tokio::test]
async fn dispatch_launches_the_request_in_the_named_project_and_it_joins_the_board() {
    let h = H::new();
    dispatch_projects(&h);
    let out = h
        .exec("async () => wf.dispatch({ project: 'Inspan', request: 'Cut a new release for inspan.', title: 'release' })")
        .await;
    let r = result(&out);
    assert_eq!(r["ok"], true);
    assert_eq!(r["label"], "inspan: release");
    assert_eq!(r["projectId"], "p-codemode");
    assert_eq!(r["thread"], "launch:1");
    assert_eq!(r["modelSource"], "default");
    let l = &h.fake.launched()[0];
    assert_eq!(l["projectId"], "p-codemode");
    assert_eq!(l["title"], "inspan: release");
    assert_eq!(l["modelSelection"]["model"], "claude-opus-5-5");
    let msg = l["message"].as_str().unwrap();
    assert!(msg.starts_with("Cut a new release for inspan.\n\n## inspan link\n"), "{msg}");
    assert!(
        msg.contains(r#"wf.join({ parent: "board", label: "inspan: release", role: "ticket", launchId: ""#),
        "{msg}"
    );
    assert!(!msg.contains("inspan-ticket skill"), "{msg}");
    let pending = h.app.store.pending_all().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].parent.as_str(), pending[0].label.as_str()), (BOARD, "inspan: release"));
    assert_eq!(pending[0].thread.as_deref(), Some("launch:1"));
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "inspan: release", "role": "ticket"})).await;
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let b = h.wf(BOSS, "board", json!({"parent": BOARD})).await;
    assert_eq!(b["children"][0]["label"], "inspan: release");
    assert_eq!(b["children"][0]["thread"], "launch:1");
}

#[tokio::test]
async fn dispatch_suffixes_a_label_already_on_the_board() {
    let h = H::new();
    dispatch_projects(&h);
    let go = "async () => wf.dispatch({ project: 'p-codemode', request: 'Cut a new release.', title: 'release' })";
    assert_eq!(result(&h.exec(go).await)["label"], "inspan: release");
    assert_eq!(result(&h.exec(go).await)["label"], "inspan: release (2)");
    h.wf("launch:1", "join", json!({"parent": BOARD, "label": "inspan: release", "role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "done"})).await;
    assert_eq!(result(&h.exec(go).await)["label"], "inspan: release (3)");
    let l = &h.fake.launched()[2];
    assert!(l["message"].as_str().unwrap().contains(r#"label: "inspan: release (3)""#));
}

#[tokio::test]
async fn dispatch_without_a_title_labels_by_the_request() {
    let h = H::new();
    dispatch_projects(&h);
    let r = result(
        &h.exec("async () => wf.dispatch({ project: 'p-widgets', request: '  Bump   the grader to v2 and open a PR for it  ' })")
            .await,
    );
    assert_eq!(r["label"], "p-widgets: Bump the grader to v2 and");
    assert!(
        h.fake.launched()[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("  Bump   the grader to v2 and open a PR for it  \n\n")
    );
}

#[tokio::test]
async fn dispatch_to_an_unknown_project_launches_nothing() {
    let h = H::new();
    dispatch_projects(&h);
    let out = h.exec("async () => wf.dispatch({ project: 'gadgets', request: 'Cut a release.' })").await;
    assert!(err_text(&out).contains(r#"no T3 project with id or title "gadgets""#), "{}", out.text);
    let out = h.exec("async () => wf.dispatch({ project: 'p-widgets', request: '   ' })").await;
    assert!(err_text(&out).contains("request must not be empty"), "{}", out.text);
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn dispatch_prefers_an_exact_project_id_over_a_title() {
    let h = H::new();
    let mut decoy = project("p-decoy", "/src/decoy");
    decoy["title"] = json!("p-widgets");
    h.fake.set_projects(vec![decoy, project("p-widgets", "/src/widgets")]);
    let out = h.exec("async () => wf.dispatch({ project: 'p-widgets', request: 'Cut a release.' })").await;
    assert_eq!(result(&out)["projectId"], "p-widgets");
    assert_eq!(h.fake.launched()[0]["projectId"], "p-widgets");
}

#[tokio::test]
async fn a_failed_dispatch_launch_frees_its_label_and_leaves_an_error_card() {
    let h = H::new();
    dispatch_projects(&h);
    h.fake.fault(Rule::on("t3_thread_launch").fail(Failure::refused("t3_thread_launch: launch refused")));
    let out =
        h.exec("async () => wf.dispatch({ project: 'p-codemode', request: 'Cut a release.', title: 'release' })").await;
    assert!(err_text(&out).contains("Launching inspan: release failed"), "{}", out.text);
    assert!(h.app.store.pending_all().unwrap().is_empty());
    let c = cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["kind"], "error");
    assert_eq!(c[0]["label"], "inspan: release");
}

#[tokio::test]
async fn an_ask_that_dispatches_records_the_launched_thread() {
    let h = H::new();
    dispatch_projects(&h);
    h.app.wf.ask("Cut a new release for inspan").await.unwrap();
    let r = result(
        &h.exec_as(
            "launch:1",
            "async () => wf.dispatch({ project: 'inspan', request: 'Cut a new release for inspan', title: 'release' })",
        )
        .await,
    );
    assert_eq!(r["thread"], "launch:2");
    let asks = h.app.wf.asks().unwrap();
    assert_eq!(
        asks[0]["dispatched"],
        json!({"thread": "launch:2", "link": r["link"], "projectId": "p-codemode", "project": "inspan", "label": "inspan: release"})
    );
    result(&h.exec_as(WORKER, "async () => wf.dispatch({ project: 'p-widgets', request: 'Tidy up.' })").await);
    assert_eq!(h.app.wf.asks().unwrap().len(), 1);
}

#[tokio::test]
async fn an_ask_dispatch_confirmed_only_by_a_resend_still_records_the_launched_thread() {
    let h = H::new();
    dispatch_projects(&h);
    h.app.wf.ask("Cut a new release for inspan").await.unwrap();
    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let out = h
        .exec_as(
            "launch:1",
            "async () => wf.dispatch({ project: 'inspan', request: 'Cut a new release for inspan', title: 'release' })",
        )
        .await;
    assert!(out.text.contains("did not confirm launching inspan: release"), "{}", out.text);
    assert!(!out.text.contains("board card"), "{}", out.text);
    assert!(h.app.wf.asks().unwrap()[0]["dispatched"].is_null());

    h.app.wf.resume_launches().await.unwrap();

    let d = &h.app.wf.asks().unwrap()[0]["dispatched"];
    assert_eq!(
        (&d["thread"], &d["projectId"], &d["project"], &d["label"]),
        (&json!("launch:2"), &json!("p-codemode"), &json!("inspan"), &json!("inspan: release")),
        "{d}"
    );
}

#[tokio::test]
async fn an_ask_brief_lists_the_projects_and_sends_work_to_wf_dispatch() {
    let h = H::new();
    dispatch_projects(&h);
    let mut named = project("p-gadgets", "/src/gadgets");
    named["repositoryIdentity"] = json!({"owner": "Acme", "name": "gadgets"});
    let mut gone = project("p-old", "/src/old");
    gone["archivedAt"] = json!("2026-11-02T00:00:00Z");
    let mut codemode = project("p-codemode", "/src/inspan");
    codemode["title"] = json!("inspan");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), codemode, named, gone]);
    h.app.wf.ask("Cut a new release for inspan").await.unwrap();
    let l = &h.fake.launched()[0];
    assert_eq!(l["scratch"], true);
    assert!(l.get("projectId").is_none());
    let msg = l["message"].as_str().unwrap();
    assert!(msg.contains("\n\nCut a new release for inspan\n\n"), "{msg}");
    assert!(msg.contains(r#"- id "p-widgets", title "p-widgets", repository null"#), "{msg}");
    assert!(msg.contains(r#"- id "p-codemode", title "inspan", repository "Acme/inspan""#), "{msg}");
    assert!(msg.contains(r#"- id "p-gadgets", title "p-gadgets", repository "Acme/gadgets""#), "{msg}");
    assert!(!msg.contains("p-old"), "{msg}");
    assert!(msg.contains("wf.dispatch({ project: \"<project id>\""), "{msg}");
    assert!(msg.contains("do not do it in this thread"), "{msg}");
    assert!(msg.contains("or more than one could, launch nothing"), "{msg}");
    assert!(msg.contains("answer it read-only"), "{msg}");
    assert!(!msg.contains("by its link") && !msg.contains("by the link"), "{msg}");
    assert!(msg.contains("with no URLs"), "{msg}");
    for t in ["[[ticket:", "[[worker:", "[[pr:", "[[issue:", "[[card:", "[[commit:"] {
        assert!(msg.contains(t), "the brief teaches {t}: {msg}");
    }
    assert!(msg.contains("the launched ticket as [[ticket:<the label the call returns>]]"), "{msg}");
    assert!(msg.contains("start the item with its one [[ticket:...]] or [[card:...]] token, then say why"), "{msg}");
    assert!(msg.contains("- wf.flow.runs(): every active or paused flow run"), "{msg}");
    assert!(msg.contains("each member's status"), "{msg}");
    assert!(msg.contains("call it on its own when the question is about an epic or a run"), "{msg}");
    assert!(msg.contains("async () => (await wf.flow.runs()).map(r => ({ id: r.id, state: r.state"), "{msg}");
    assert!(msg.contains("members: r.members.map(m => [m.id, m.status])"), "{msg}");
    assert!(
        msg.contains(
            "whose gate starts with epic_run is watching its own flow run while that run is active or paused \
             and no open card names the ticket"
        ),
        "{msg}"
    );
    assert!(msg.contains("That run is the active or paused run the gate names (epic_run_run-6 names run-6)"), "{msg}");
    assert!(msg.contains("else an active or paused run whose target is the ticket's epic"), "{msg}");
    assert!(msg.contains("under its repository's old or new name"), "{msg}");
    assert!(
        msg.contains("never call the ticket blocked or waiting on the user, or paused because of its gate"),
        "{msg}"
    );
    assert!(msg.contains("With an open card, the ticket waits on the user"), "{msg}");
    assert!(msg.contains("once it is done or cancelled, the gate says nothing"), "{msg}");
    assert!(msg.contains("or dismissed when the user closed it without one"), "{msg}");
    assert!(msg.contains("An open ticket is paused exactly when its paused field is true"), "{msg}");
    assert!(msg.contains("A finished ticket is not paused"), "{msg}");
    assert!(msg.contains("a paused watcher's run goes on"), "{msg}");
    assert!(msg.contains("does not by itself say that its board ticket finished or that its issue is closed"), "{msg}");
    assert_eq!(h.fake.launched().len(), 1);
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn an_ask_still_asks_when_t3_lists_no_projects() {
    let h = H::new();
    h.app.wf.ask("Which tickets wait on me?").await.unwrap();
    h.fake.fail_tool("t3_project_list");
    h.app.wf.ask("Which tickets wait on me?").await.unwrap();
    let msgs: Vec<String> = h.fake.launched().iter().map(|l| l["message"].as_str().unwrap().to_string()).collect();
    assert_eq!(msgs.len(), 2);
    assert!(msgs[0].contains("T3 projects:\n- (none: T3 listed no projects)\n"), "{}", msgs[0]);
    assert!(
        msgs[1].contains("T3 projects:\n- (unavailable: T3 could not list its projects, so launch nothing"),
        "{}",
        msgs[1]
    );
    assert!(msgs[1].contains("answer it read-only"), "{}", msgs[1]);
}

#[tokio::test]
async fn an_unmapped_repo_leaves_an_error_card() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-docs", "/src/docs")]);
    h.remotes.set("/src/docs", "git@github.com:Acme/docs.git");
    let out = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    assert!(err_text(&out).contains("no T3 project has github.com/Acme/widgets"), "{}", out.text);
    let c = cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["kind"], "error");
    assert_eq!(c[0]["ticket"], Value::Null);
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_project_lookup_leaves_an_error_card() {
    let h = H::new();
    h.fake.fail_tool("t3_project_list");
    let out = h.exec("async () => wf.launchTicket({ issue: 'Acme/widgets#41' })").await;
    assert!(err_text(&out).contains("Cannot launch widgets#41: "), "{}", out.text);
    let c = cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["kind"], "error");
    assert_eq!(c[0]["label"], "widgets#41");
    assert!(h.fake.launched().is_empty());
    assert!(h.app.store.pending_all().unwrap().is_empty());
}

#[tokio::test]
async fn a_ticket_that_joins_before_its_launch_returns_is_not_reported() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h.wf("launch:1", "init", json!({"role": "ticket"})).await;
    h.exec("async () => wf.launchTicket({ issue: 'o/widgets#9', part: '2/3' })").await;
    let ln = h.app.store.link_get("launch:1").unwrap().unwrap();
    assert_eq!((ln.identity.issue.as_deref(), ln.identity.part.as_deref()), (Some("o/widgets#9"), Some("2/3")));
    let again = h.exec("async () => wf.launchTicket({ issue: 'o/widgets#9' })").await;
    assert!(err_text(&again).contains("widgets#9 is already on the board"), "{}", again.text);
    assert!(!h.tick(76).await.iter().any(|a| a.starts_with("report never-joined")));
    assert!(cards(&h).iter().all(|c| c["kind"] != "report"), "{:?}", cards(&h));
}

#[tokio::test]
async fn a_launched_ticket_keeps_its_issue_label_over_a_custom_one() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h.exec("async () => wf.launchTicket({ issue: 'o/widgets#9' })").await;
    let r = result(&h.exec_as("launch:1", "async () => wf.init({ role: 'ticket', label: 'Custom' })").await);
    assert_eq!(r["label"], "widgets#9", "{r}");
    let again = h.exec("async () => wf.launchTicket({ issue: 'o/widgets#9' })").await;
    assert!(err_text(&again).contains("widgets#9 is already on the board"), "{}", again.text);
}

#[tokio::test]
async fn a_ticket_that_finishes_before_its_launch_returns_is_not_reported() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h.wf("launch:1", "init", json!({"role": "ticket"})).await;
    h.wf("launch:1", "send", json!({"kind": "handoff", "body": "done"})).await;
    h.exec("async () => wf.launchTicket({ issue: 'o/widgets#9' })").await;
    assert!(!h.tick(76).await.iter().any(|a| a.starts_with("report never-joined")));
    assert!(cards(&h).iter().all(|c| c["kind"] != "report"), "{:?}", cards(&h));
}

#[tokio::test]
async fn a_launched_ticket_that_calls_init_clears_its_own_launch() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h.exec("async () => wf.launchTicket({ issue: 'o/widgets#9', title: 'Fix the grader' })").await;
    let r = result(&h.exec_as("launch:1", "async () => wf.init({ role: 'ticket' })").await);
    assert_eq!(r["parent"], BOARD, "{r}");
    assert_eq!(r["label"], "widgets#9", "{r}");
    let tree = h.app.wf.tree().unwrap();
    assert_eq!(tree.len(), 1, "{tree:?}");
    assert_eq!(tree[0]["joined"], true);
    assert!(!h.tick(76).await.iter().any(|a| a.starts_with("report never-joined")));
    assert!(cards(&h).iter().all(|c| c["kind"] != "report"), "{:?}", cards(&h));
}

#[tokio::test]
async fn a_never_joined_board_ticket_becomes_a_card() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h.app.wf.launch_ticket(serde_json::from_value(json!({"issue": "o/widgets#9"})).unwrap()).await.unwrap();
    assert!(h.tick(70).await.is_empty());
    assert!(h.tick(76).await.contains(&"report never-joined widgets#9".to_string()));
    let c = cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["kind"], "report");
    assert_eq!(c[0]["ticket"], "launch:1");
    assert_eq!(c[0]["link"], "https://t3/launch:1");
    assert!(c[0]["text"].as_str().unwrap().contains("never joined"));
    assert!(sent_to(&h, BOARD).is_empty());
}

type EndCase = (&'static str, fn(&H), i64, &'static str);

fn one_ticket_board() -> H {
    let h = H::build(Vec::new(), Config::from_value(json!({"maxTicketsTotal": 1})).unwrap());
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    h
}

async fn launch_issue(h: &H, issue: &str) -> Value {
    h.app.wf.launch_ticket(serde_json::from_value(json!({"issue": issue})).unwrap()).await.unwrap()
}

#[tokio::test]
async fn a_launched_ticket_whose_thread_ends_before_joining_frees_its_slot() {
    let cases: [EndCase; 4] = [
        ("gone", |h| h.fake.remove("launch:1"), 1, "dropped pending widgets#9: thread was deleted"),
        ("archived", |h| h.fake.archive("launch:1"), 1, "dropped pending widgets#9: thread was archived"),
        (
            "settled",
            |h| h.fake.update("launch:1", json!({"settled": true})),
            1,
            "dropped pending widgets#9: thread was settled",
        ),
        (
            "failed",
            |h| h.fake.update("launch:1", json!({"status": "failed"})),
            6,
            "dropped pending widgets#9: ended failed",
        ),
    ];
    for (case, end, minutes, action) in cases {
        let h = one_ticket_board();
        assert_eq!(launch_issue(&h, "o/widgets#9").await["thread"], "launch:1", "{case}");
        assert_eq!(launch_issue(&h, "o/widgets#8").await["atCap"], true, "{case}");
        end(&h);
        assert_eq!(h.tick(minutes).await, vec![action.to_string()], "{case}");
        assert!(h.app.store.pending_all().unwrap().is_empty(), "{case}");
        assert!(h.tick(200).await.is_empty(), "{case}");
        assert_eq!(launch_issue(&h, "o/widgets#9").await["thread"], "launch:2", "{case}");
    }
}

#[tokio::test]
async fn a_launched_ticket_that_fails_before_joining_waits_out_the_grace_then_leaves_a_card() {
    let h = one_ticket_board();
    launch_issue(&h, "o/widgets#9").await;
    h.fake.update("launch:1", json!({"status": "failed", "updatedAt": at(2)}));
    assert!(h.tick(6).await.is_empty());
    assert_eq!(h.tick(7).await, vec!["dropped pending widgets#9: ended failed"]);
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!((c[0]["kind"].as_str(), c[0]["ticket"].as_str()), (Some("report"), Some("launch:1")));
    let text = c[0]["text"].as_str().unwrap();
    assert!(text.contains("widgets#9's thread ended failed 5 min ago before it joined"), "{text}");
    assert!(!text.contains("wf.sweep"), "{text}");
}

#[tokio::test]
async fn a_launch_that_cannot_leave_its_card_does_not_stop_the_pass() {
    let h = one_ticket_board();
    launch_issue(&h, "o/widgets#9").await;
    h.wf(TICKET, "init", json!({"role": "ticket", "root": true})).await;
    h.wf(TICKET, "openChild", json!({"role": "worker", "label": "w1"})).await;
    for id in inspan::wf::waiting_ids() {
        let item = inspan::store::WaitingItem { id, text: "x".into(), from: None, link: None, at: T0.into() };
        h.app.store.waiting_insert(BOARD, &item, None).unwrap();
    }
    h.fake.update("launch:1", json!({"status": "failed", "updatedAt": T0}));
    h.fake.remove(TICKET);
    assert_eq!(h.tick(6).await, vec!["dropped pending w1: parent closed"]);
    let left: Vec<String> = h.app.store.pending_all().unwrap().into_iter().map(|p| p.label).collect();
    assert_eq!(left, vec!["widgets#9"]);
}

#[tokio::test]
async fn dropping_a_reported_launch_resolves_its_never_joined_card() {
    let h = one_ticket_board();
    launch_issue(&h, "o/widgets#9").await;
    assert_eq!(h.tick(76).await, vec!["report never-joined widgets#9"]);
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    let text = c[0]["text"].as_str().unwrap();
    assert!(text.contains("never joined. Open its thread"), "{text}");
    assert!(!text.contains("wf.sweep"), "{text}");
    h.fake.archive("launch:1");
    assert_eq!(h.tick(77).await, vec!["dropped pending widgets#9: thread was archived"]);
    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert_eq!(launch_issue(&h, "o/widgets#9").await["thread"], "launch:2");
}

#[tokio::test]
async fn a_launched_ticket_that_stops_without_joining_is_nudged_once_with_its_join_call() {
    for status in ["idle", "completed"] {
        let h = one_ticket_board();
        launch_issue(&h, "o/widgets#9").await;
        h.fake.update("launch:1", json!({"status": status}));
        assert!(h.tick(4).await.is_empty(), "{status}");
        assert_eq!(h.tick(5).await, vec!["nudge pending widgets#9"], "{status}");
        let nudge = sent_to(&h, "launch:1");
        assert_eq!(nudge.len(), 1, "{status}");
        let m = nudge[0]["message"].as_str().unwrap();
        assert!(m.starts_with("[inspan nudge from=watcher"), "{m}");
        assert!(
            m.contains(
                r#"wf.join({ parent: "board", label: "widgets#9", role: "ticket", issue: "o/widgets#9", launchId: ""#
            ),
            "{m}"
        );
        assert!(h.tick(30).await.is_empty(), "{status}");
        assert_eq!(h.tick(76).await, vec!["report never-joined widgets#9"], "{status}");
        assert_eq!(sent_to(&h, "launch:1").len(), 1, "{status}");
    }
}

#[tokio::test]
async fn a_running_launched_ticket_is_tracked_until_its_deadline() {
    let h = one_ticket_board();
    launch_issue(&h, "o/widgets#9").await;
    for status in ["preparing", "queued", "starting", "running"] {
        h.fake.update("launch:1", json!({"status": status}));
        assert!(h.tick(30).await.is_empty(), "{status}");
    }
    assert!(sent_to(&h, "launch:1").is_empty());
    assert_eq!(h.app.store.pending_all().unwrap().len(), 1);
}

#[tokio::test]
async fn watcher_escalations_about_board_children_are_cards_never_sends() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    assert_eq!(h.tick(75).await, vec!["nudge widgets#41 (1/2)"]);
    assert_eq!(h.tick(150).await, vec!["nudge widgets#41 (2/2)"]);
    let out = h.tick(225).await;
    assert!(out.iter().any(|a| a.starts_with("escalate widgets#41")), "{out:?}");
    let c = cards(&h);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["kind"], "escalate");
    assert_eq!(c[0]["ticket"], TICKET);
    h.fake.update(TICKET, json!({"status": "waiting", "pendingRequestCount": 1, "latestRunId": "run:2"}));
    h.tick(400).await;
    let c = cards(&h);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!(c[0]["kind"], "report");
    assert!(sent_to(&h, BOARD).is_empty());
    assert!(h.sent().iter().all(|s| s["threadId"] == TICKET));
}

#[tokio::test]
async fn an_ask_launches_a_scratch_thread_and_captures_its_answer() {
    let h = H::new();
    let a = h.app.wf.ask("Which tickets wait on me?").await.unwrap();
    assert_eq!(a["id"], "q1");
    let l = &h.fake.launched()[0];
    assert_eq!(l["scratch"], true);
    assert!(l.get("projectId").is_none());
    assert_eq!(l["modelSelection"]["model"], "claude-haiku-5-5");
    let msg = l["message"].as_str().unwrap();
    assert!(msg.contains("Which tickets wait on me?") && msg.contains("mcp__inspan__execute"), "{msg}");
    assert!(h.app.wf.check_asks(None).await.unwrap(), "still running");
    h.fake.update("launch:1", json!({"status": "completed"}));
    h.fake.set_items(
        "launch:1",
        vec![
            json!({"type": "user_message", "position": 0, "text": msg}),
            json!({"type": "assistant_message", "position": 3, "text": "widgets#41 waits on a merge: a1."}),
        ],
    );
    assert!(!h.app.wf.check_asks(None).await.unwrap());
    let asks = h.app.wf.asks().unwrap();
    assert_eq!(asks[0]["status"], "answered");
    assert_eq!(asks[0]["answer"], "widgets#41 waits on a merge: a1.");
    assert_eq!(asks[0]["archived"], true);
    assert_eq!(h.fake.organized(), vec![json!({"threadId": "launch:1", "action": "archive"})]);
    assert!(h.sent().is_empty());
}

pub(crate) struct Srv {
    pub(crate) base: String,
    pub(crate) http: reqwest::Client,
    pub(crate) h: H,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Srv {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

pub(crate) async fn start(h: H) -> Srv {
    let (listener, addr) = server::bind(0).await.unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let app = h.app.clone();
    tokio::spawn(async move {
        server::serve(app, listener, async move {
            let _ = rx.await;
        })
        .await
        .unwrap();
    });
    Srv {
        base: format!("http://{addr}"),
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        h,
        stop: Some(tx),
    }
}

impl Srv {
    pub(crate) async fn post(
        &self,
        path: &str,
        body: Value,
        csrf: Option<&str>,
        origin: Option<&str>,
    ) -> reqwest::Response {
        let mut req = self.http.post(format!("{}{path}", self.base)).json(&body);
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        if let Some(o) = origin {
            req = req.header("Origin", o);
        }
        req.send().await.unwrap()
    }

    pub(crate) async fn put(&self, path: &str, body: Value, csrf: Option<&str>) -> reqwest::Response {
        let mut req = self.http.put(format!("{}{path}", self.base)).json(&body);
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        req.send().await.unwrap()
    }

    pub(crate) async fn put_raw(&self, path: &str, body: &str, csrf: &str) -> reqwest::Response {
        let req = self.http.put(format!("{}{path}", self.base)).header("content-type", "application/json");
        req.header("X-Inspan-CSRF", csrf).body(body.to_string()).send().await.unwrap()
    }

    async fn delete(&self, path: &str, csrf: Option<&str>) -> reqwest::Response {
        let mut req = self.http.delete(format!("{}{path}", self.base));
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        req.send().await.unwrap()
    }

    pub(crate) async fn delete_json(&self, path: &str, body: Value, csrf: Option<&str>) -> reqwest::Response {
        let mut req = self.http.delete(format!("{}{path}", self.base)).json(&body);
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        req.send().await.unwrap()
    }

    pub(crate) fn csrf(&self) -> String {
        self.h.app.csrf.clone()
    }

    pub(crate) async fn get(&self, path: &str) -> Value {
        self.http.get(format!("{}{path}", self.base)).send().await.unwrap().json().await.unwrap()
    }

    async fn context(&self, method: reqwest::Method, id: &str, body: Value, csrf: Option<&str>) -> (u16, Value) {
        let url = format!("{}/api/contexts/{}", self.base, id.replace(' ', "%20"));
        let mut req = self.http.request(method, url).json(&body).header("Origin", &self.base);
        if let Some(c) = csrf {
            req = req.header("X-Inspan-CSRF", c);
        }
        let r = req.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    pub(crate) async fn restart(mut self) -> Srv {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let mut h = std::mem::replace(&mut self.h, H::new());
        h.reopen();
        start(h).await
    }
}

#[tokio::test]
async fn the_answer_endpoint_sends_one_reply_and_resolves_the_card() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let r = s.post("/api/cards/a1/answer", json!({"text": "merge and deploy"}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let sent = sent_to(&s.h, TICKET);
    assert_eq!(sent.len(), 1);
    let msg = sent[0]["message"].as_str().unwrap();
    assert!(msg.starts_with("[inspan reply from=board msg="), "{msg}");
    assert!(msg.contains("The user says \"merge and deploy\" about a1: reply \"merge\" to merge #81"), "{msg}");
    assert!(cards(&s.h).is_empty());
    let r = s.post("/api/cards/a1/answer", json!({"text": "again"}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 404);
    assert_eq!(sent_to(&s.h, TICKET).len(), 1);
}

#[tokio::test]
async fn card_actions_for_an_older_decision_with_the_same_id_do_nothing() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let old = cards(&s.h)[0].clone();
    assert_eq!(old["id"], "a1");
    let want = |c: &Value| json!({"at": c["at"], "token": c["token"]});
    let r = s.post("/api/cards/a1/dismiss", want(&old), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    for batch in [2..=19, 20..=36] {
        let issues: Vec<String> = batch.map(|n| format!("o/nowhere#{n}")).collect();
        assert_eq!(s.post("/api/launch", json!({"issues": issues}), Some(&s.csrf()), None).await.status(), 200);
    }
    assert_eq!(cards(&s.h).len(), 35);
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let new = cards(&s.h).into_iter().find(|c| c["id"] == "a1").unwrap();
    assert_eq!(new["at"], old["at"]);
    assert_ne!(new["token"], old["token"]);
    let mut stale = want(&old);
    stale["text"] = json!("merge");
    let r = s.post("/api/cards/a1/answer", stale, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 404);
    let r = s.post("/api/cards/a1/dismiss", want(&old), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 404);
    assert!(sent_to(&s.h, TICKET).is_empty());
    assert!(cards(&s.h).iter().any(|c| c["id"] == "a1"));
    let mut fresh = want(&new);
    fresh["text"] = json!("merge");
    let r = s.post("/api/cards/a1/answer", fresh, Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(sent_to(&s.h, TICKET).len(), 1);
}

#[tokio::test]
async fn an_answer_sent_before_wf_adopt_moved_the_card_does_nothing() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    let blocker = "**ACTION NEEDED:** sign in to GitHub, then reply \"retry\", here: `gh auth login`";
    let id =
        s.h.wf(WORKER, "send", json!({"kind": "blocker", "body": blocker})).await["card"].as_str().unwrap().to_string();
    let seen = cards(&s.h).into_iter().find(|c| c["id"] == id).unwrap();
    join_board(&s.h, BOSS, "widgets#41 again").await;
    s.h.wf(BOSS, "adopt", json!({"from": TICKET})).await;
    let moved = cards(&s.h).into_iter().find(|c| c["id"] == id).unwrap();
    assert_eq!(moved["ticket"], BOSS);
    assert_eq!(moved["at"], seen["at"]);
    assert_ne!(moved["token"], seen["token"]);
    let path = format!("/api/cards/{id}/answer");
    for text in ["retry", "use the other account"] {
        let stale = json!({"text": text, "at": seen["at"], "token": seen["token"]});
        let r = s.post(&path, stale, Some(&s.csrf()), None).await;
        assert_eq!(r.status(), 404);
        let msg = r.json::<Value>().await.unwrap()["error"].as_str().unwrap_or_default().to_string();
        assert!(msg.contains("moved to another ticket"), "{msg}");
    }
    assert!(sent_to(&s.h, BOSS).is_empty());
    assert!(sent_to(&s.h, WORKER).is_empty());
    assert!(cards(&s.h).iter().any(|c| c["id"] == id));
    let fresh = json!({"text": "retry", "at": moved["at"], "token": moved["token"]});
    assert_eq!(s.post(&path, fresh, Some(&s.csrf()), None).await.status(), 200);
    assert_eq!(sent_to(&s.h, WORKER).len(), 1);
}

#[tokio::test]
async fn a_self_adopt_keeps_the_card_token() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    let blocker = "**ACTION NEEDED:** sign in to GitHub, then reply \"retry\", here: `gh auth login`";
    let id =
        s.h.wf(WORKER, "send", json!({"kind": "blocker", "body": blocker})).await["card"].as_str().unwrap().to_string();
    let seen = cards(&s.h).into_iter().find(|c| c["id"] == id).unwrap();
    s.h.wf(TICKET, "adopt", json!({"from": TICKET})).await;
    let after = cards(&s.h).into_iter().find(|c| c["id"] == id).unwrap();
    assert_eq!(after["token"], seen["token"]);
    let answer = json!({"text": "retry", "at": seen["at"], "token": seen["token"]});
    assert_eq!(s.post(&format!("/api/cards/{id}/answer"), answer, Some(&s.csrf()), None).await.status(), 200);
}

#[tokio::test]
async fn a_reply_in_flight_resolves_only_the_card_it_answered() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let old = cards(&s.h)[0].clone();
    s.h.fake.set_delay(Duration::from_millis(400));
    let body = json!({"text": "merge", "at": old["at"], "token": old["token"]});
    let csrf = s.csrf();
    let reply = s.post("/api/cards/a1/answer", body, Some(&csrf), None);
    let reuse = async {
        while s.h.app.store.outbox_all().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        s.h.app.store.waiting_resolve(BOARD, "a1", Some("resolved elsewhere"), "2026-11-17T12:00:00Z").unwrap();
        let item = inspan::store::WaitingItem {
            id: "a1".into(),
            text: "a newer gate".into(),
            from: None,
            link: None,
            at: old["at"].as_str().unwrap().into(),
        };
        s.h.app.store.waiting_insert(BOARD, &item, Some(&json!({"kind": "gate", "ticket": TICKET}))).unwrap();
    };
    let (r, ()) = tokio::join!(reply, reuse);
    s.h.fake.set_delay(Duration::ZERO);
    assert_eq!(r.status(), 200);
    let open = cards(&s.h);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["id"], "a1");
    assert_eq!(open[0]["text"], "a newer gate");
    assert_ne!(open[0]["token"], old["token"]);
}

#[tokio::test]
async fn posts_need_the_csrf_token_and_the_boards_own_origin() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let body = json!({"text": "merge"});
    assert_eq!(s.post("/api/cards/a1/answer", body.clone(), None, None).await.status(), 403);
    assert_eq!(s.post("/api/cards/a1/answer", body.clone(), Some("nope"), None).await.status(), 403);
    let foreign = s.post("/api/cards/a1/answer", body.clone(), Some(&s.csrf()), Some("https://evil.example")).await;
    assert_eq!(foreign.status(), 403);
    let other_port = s.post("/api/cards/a1/answer", body.clone(), Some(&s.csrf()), Some("http://127.0.0.1:1")).await;
    assert_eq!(other_port.status(), 403);
    assert_eq!(s.post("/api/launch", json!({"issues": ["o/r#1"]}), None, None).await.status(), 403);
    assert_eq!(s.post("/api/ask", json!({"question": "x"}), Some("nope"), None).await.status(), 403);
    let r = s.http.get(format!("{}/api/state", s.base)).header("Origin", "https://evil.example").send().await.unwrap();
    assert_eq!(r.status(), 403);
    let r = s.http.get(format!("{}/api/state", s.base)).header("Host", "evil.example:80").send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert!(s.h.sent().is_empty());
    assert_eq!(cards(&s.h).len(), 1);
}

#[tokio::test]
async fn dismiss_resolves_without_messaging() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "blocker", "ask": "stuck"})).await;
    let r = s.post("/api/cards/a1/dismiss", json!({}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    assert!(cards(&s.h).is_empty());
    assert!(s.h.sent().is_empty());
}

#[tokio::test]
async fn blockers_with_the_same_cause_are_one_grouped_decision_answered_per_card() {
    let s = start(H::new()).await;
    let cause = "main red: pools::the_default_claude_instance_reads_usage_through_a_t3code_server";
    join_board(&s.h, TICKET, "widgets#843").await;
    join_board(&s.h, WORKER, "widgets#919").await;
    join_board(&s.h, "mcp:other", "widgets#950").await;
    let held = |ask: &str, cause: &str| json!({"kind": "blocker", "ask": ask, "cause": cause, "options": ["fix main first", "merge past it"]});
    s.h.wf(TICKET, "send", held("Fix main's red pools test first, or merge #946 past it?", cause)).await;
    s.h.wf("mcp:other", "send", held("Renew the HeyDeer credits, or skip the review?", "HeyDeer out of credits")).await;
    s.h.wf(WORKER, "send", held("Fix main first, or merge #944 past it?", &format!("  {}  ", cause.to_uppercase())))
        .await;

    let state = s.get("/api/state").await;
    assert_eq!(state["causes"], json!([{"cause": cause, "cards": ["a1", "a3"]}]));
    let by_id = |id: &str| state["cards"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(by_id("a1")["cause"], cause);
    assert_eq!(by_id("a3")["cause"], cause.to_uppercase());
    assert_eq!(by_id("a2")["cause"], "HeyDeer out of credits");

    let r = s.post("/api/cards/a1/answer", json!({"text": "fix main first"}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(sent_to(&s.h, TICKET).len(), 1);
    assert!(sent_to(&s.h, WORKER).is_empty(), "an answer on one card of a group reaches only that card's thread");
    let state = s.get("/api/state").await;
    assert_eq!(state["causes"], json!([]));
    let left: Vec<&str> = state["cards"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(left, ["a2", "a3"]);
}

#[tokio::test]
async fn a_cause_is_checked_and_applies_only_to_blockers() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    assert_eq!(
        h.wf_err(TICKET, "send", json!({"kind": "gate", "body": GATE, "cause": "main red"})).await,
        "wf.send: cause applies only to kind blocker"
    );
    for bad in [" ", "main red\nand more", &"x".repeat(121)] {
        let err = h.wf_err(TICKET, "send", json!({"kind": "blocker", "ask": "Fix main?", "cause": bad})).await;
        assert!(err.starts_with("wf.send: cause "), "{bad:?}: {err}");
    }
    assert!(cards(&h).is_empty());
    h.wf(TICKET, "send", json!({"kind": "blocker", "ask": "Fix main?", "cause": "  main red  "})).await;
    assert_eq!(cards(&h)[0]["cause"], "main red");
}

#[tokio::test]
async fn state_launch_and_message_endpoints() {
    let s = start(H::new()).await;
    s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    s.h.remotes.set("/src/widgets", "git@github.com:o/widgets.git");
    let r =
        s.post("/api/launch", json!({"issues": ["o/widgets#1", "o/other#2", "nonsense"]}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let res: Value = r.json().await.unwrap();
    let ok: Vec<Value> = res["results"].as_array().unwrap().iter().map(|x| x["ok"].clone()).collect();
    assert_eq!(ok, [json!(true), json!(false), json!(false)]);
    assert_eq!(res["results"][1]["card"], "a1");
    join_board(&s.h, TICKET, "widgets#41").await;
    let sent = s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    s.h.fake.put(thread("launch:1", "running", T0));
    let st: Value = s.http.get(format!("{}/api/state", s.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["counts"]["cards"], 2);
    assert_eq!(st["cards"][1]["options"], json!(["merge", "merge and deploy"]));
    let labels: Vec<Value> = st["tree"].as_array().unwrap().iter().map(|t| t["label"].clone()).collect();
    assert_eq!(labels, [json!("widgets#41"), json!("widgets#1")]);
    assert_eq!(st["service"]["t3"]["connected"], true);
    let handle = sent["handle"].as_str().unwrap();
    let m: Value = s.http.get(format!("{}/api/msg/{handle}", s.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(m["body"], GATE);
}

#[tokio::test]
async fn a_cards_context_is_the_asking_threads_last_message_read_only() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    join_board(&s.h, "mcp:quiet", "widgets#42").await;
    let gate = s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let blocker = s.h.wf("mcp:quiet", "send", json!({"kind": "blocker", "ask": "stuck"})).await;
    let checklist = "Windows signing checklist:\n- [ ] pick Azure Artifact Signing, an OV cert or SignPath\n- [ ] store the identity";
    s.h.fake.set_items(
        TICKET,
        vec![
            json!({"type": "user_message", "position": 0, "text": "ship it"}),
            json!({"type": "assistant_message", "position": 2, "text": "Earlier plan."}),
            json!({"type": "assistant_message", "position": 5, "text": checklist}),
            json!({"type": "tool_call", "position": 6, "title": "wf.send"}),
        ],
    );
    s.h.fake.put(thread("mcp:quiet", "idle", T0));
    let get = |id: &str| s.http.get(format!("{}/api/cards/{id}/context", s.base)).send();
    let r = get("a1").await.unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v, json!({"id": "a1", "handle": gate["handle"], "thread": TICKET, "message": checklist}));
    let v: Value = get("a2").await.unwrap().json().await.unwrap();
    assert_eq!(
        v,
        json!({"id": "a2", "handle": blocker["handle"], "thread": "mcp:quiet", "message": null}),
        "a thread with no message says so"
    );
    assert_eq!(get("zz").await.unwrap().status(), 404);
    let r = s.post("/api/cards/a1/context", json!({}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 405, "the context route only reads");
    assert!(s.h.sent().is_empty(), "reading a card's context messages no thread");
}

#[tokio::test]
async fn the_event_stream_pushes_state_when_a_card_appears() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let mut r = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    let first = tokio::time::timeout(Duration::from_secs(5), r.chunk()).await.unwrap().unwrap().unwrap();
    let first = String::from_utf8_lossy(&first).to_string();
    assert!(first.starts_with("event: state\ndata: {"), "{first}");
    assert!(first.contains("\"cards\":[]"), "{first}");
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !seen.contains("\"id\":\"a1\"") {
        let chunk =
            tokio::time::timeout_at(deadline, r.chunk()).await.expect("a state event in time").unwrap().unwrap();
        seen.push_str(&String::from_utf8_lossy(&chunk));
    }
    assert!(seen.contains("event: state"), "{seen}");
    assert!(seen.contains("merge and deploy"), "{seen}");
}

fn settle_calls(h: &H, action: &str) -> Vec<Value> {
    h.fake.organized().into_iter().filter(|o| o["action"] == action).collect()
}

async fn done_ticket(h: &H, who: &str, label: &str) {
    join_board(h, who, label).await;
    h.wf(who, "send", json!({"kind": "handoff", "body": "merged and deployed"})).await;
}

async fn closed_ask(h: &H, question: &str) -> String {
    answered_ask(h, question, "all quiet").await
}

async fn answered_ask(h: &H, question: &str, answer: &str) -> String {
    let a = h.app.wf.ask(question).await.unwrap();
    let thread = a["thread"].as_str().unwrap().to_string();
    h.fake.update(&thread, json!({"status": "completed"}));
    h.fake.set_items(&thread, vec![json!({"type": "assistant_message", "position": 1, "text": answer})]);
    h.app.wf.check_asks(None).await.unwrap();
    a["id"].as_str().unwrap().to_string()
}

pub(crate) fn snapshot(h: &H) -> Value {
    h.app.wf.snapshot().unwrap()
}

fn labels(v: &Value) -> Vec<Value> {
    v.as_array().unwrap().iter().map(|t| t["label"].clone()).collect()
}

#[tokio::test]
async fn done_tickets_and_closed_asks_settle_once_the_threshold_passes() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    join_board(&h, WORKER, "widgets#42").await;
    let ask = closed_ask(&h, "What is waiting?").await;
    h.clock.advance_minutes(24 * 60 - 1);
    h.app.wf.board_tick().await.unwrap();
    let st = snapshot(&h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#42"), json!("widgets#41")]);
    assert_eq!(st["asks"][0]["id"], ask.as_str());
    assert_eq!(st["counts"]["settled"], 0);
    assert!(settle_calls(&h, "settle").is_empty());
    h.clock.advance_minutes(1);
    h.app.wf.board_tick().await.unwrap();
    let st = snapshot(&h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#42")]);
    assert_eq!(st["asks"], json!([]));
    assert_eq!(labels(&st["settled"]["tickets"]), [json!("widgets#41")]);
    assert_eq!(st["settled"]["tickets"][0]["done"], true);
    assert!(st["settled"]["tickets"][0]["settledAt"].as_str().unwrap().contains(':'));
    assert_eq!(st["settled"]["asks"][0]["id"], ask.as_str());
    assert!(st["settled"]["asks"][0]["settledAt"].is_string());
    assert_eq!(st["counts"]["settled"], 2);
    assert_eq!(settle_calls(&h, "settle"), vec![json!({"threadId": TICKET, "action": "settle"})]);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(settle_calls(&h, "settle").len(), 1);
    let board = h.wf(BOSS, "board", json!({"parent": BOARD, "all": true})).await;
    assert_eq!(board["children"][0]["settled"], true);
    assert_eq!(board["children"][1]["settled"], false);
}

#[tokio::test]
async fn a_failed_ask_settles_from_when_it_was_asked() {
    let h = H::new();
    let a = h.app.wf.ask("Will this fail?").await.unwrap();
    h.fake.update(a["thread"].as_str().unwrap(), json!({"status": "failed"}));
    h.app.wf.check_asks(None).await.unwrap();
    assert!(h.app.wf.asks().unwrap()[0]["answeredAt"].is_null());
    h.clock.advance_minutes(24 * 60 + 1);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(snapshot(&h)["settled"]["asks"][0]["status"], "failed");
}

#[tokio::test]
async fn zero_settle_after_hours_turns_auto_settle_off() {
    let config = Config::from_value(json!({"board": {"settleAfterHours": 0}})).unwrap();
    let h = H::build(Vec::new(), config);
    done_ticket(&h, TICKET, "widgets#41").await;
    closed_ask(&h, "What is waiting?").await;
    h.clock.advance_minutes(30 * 24 * 60);
    h.app.wf.board_tick().await.unwrap();
    let st = snapshot(&h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#41")]);
    assert_eq!(st["asks"].as_array().unwrap().len(), 1);
    assert_eq!(st["counts"]["settled"], 0);
    assert!(settle_calls(&h, "settle").is_empty());
}

#[tokio::test]
async fn a_ticket_settled_or_archived_in_t3_settles_on_the_board() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    done_ticket(&h, WORKER, "widgets#42").await;
    done_ticket(&h, BOSS, "widgets#43").await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(snapshot(&h)["counts"]["settled"], 0);
    h.fake.update(TICKET, json!({"settled": true, "settledAt": "2026-11-17T12:05:00.123Z"}));
    h.fake.update(WORKER, json!({"archived": true, "updatedAt": "2026-11-17T12:05:00.000Z"}));
    h.clock.advance_minutes(10);
    h.app.wf.board_tick().await.unwrap();
    let st = snapshot(&h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#43")]);
    let mut settled = labels(&st["settled"]["tickets"]);
    settled.sort_by_key(|v| v.to_string());
    assert_eq!(settled, [json!("widgets#41"), json!("widgets#42")]);
    assert!(settle_calls(&h, "settle").is_empty());
}

#[tokio::test]
async fn a_ticket_that_settles_itself_mid_turn_settles_once_its_turn_ends() {
    let mut h = H::with_tools();
    h.load_catalog().await;
    done_ticket(&h, TICKET, "widgets#41").await;
    done_ticket(&h, WORKER, "widgets#42").await;
    h.fake.start_run(TICKET, None);
    h.fake.start_run(WORKER, None);
    let no_target = result(&h.exec_as(TICKET, r#"async () => t3.thread_organize({ action: "settle" })"#).await);
    let own_id = result(
        &h.exec_as(WORKER, &format!(r#"async () => t3.thread_organize({{ threadId: "{WORKER}", action: "settle" }})"#))
            .await,
    );
    for (out, me) in [(no_target, TICKET), (own_id, WORKER)] {
        assert_eq!(out["threadId"], me, "{out}");
        assert_eq!(out["deferred"], true, "{out}");
    }
    h.app.wf.tick().await.unwrap();
    assert!(settle_calls(&h, "settle").is_empty());
    h.reopen();
    h.fake.finish_run(TICKET, "idle");
    h.app.wf.tick().await.unwrap();
    assert_eq!(settle_calls(&h, "settle"), vec![json!({"threadId": TICKET, "action": "settle"})]);
    assert_eq!(h.fake.thread(TICKET).unwrap()["settled"], true);
    h.fake.finish_run(WORKER, "completed");
    h.app.wf.tick().await.unwrap();
    h.app.wf.board_tick().await.unwrap();
    let mut settled = labels(&snapshot(&h)["settled"]["tickets"]);
    settled.sort_by_key(|v| v.to_string());
    assert_eq!(settled, [json!("widgets#41"), json!("widgets#42")]);
    h.app.wf.tick().await.unwrap();
    assert_eq!(settle_calls(&h, "settle").len(), 2);
}

#[tokio::test]
async fn a_self_settle_is_dropped_when_its_turn_fails_or_a_newer_turn_runs() {
    let h = H::with_tools();
    h.load_catalog().await;
    h.fake.start_run(TICKET, None);
    h.fake.start_run(WORKER, None);
    h.fake.start_run(BOSS, None);
    for me in [TICKET, WORKER, BOSS] {
        result(&h.exec_as(me, r#"async () => t3.thread_organize({ action: "settle" })"#).await);
    }
    h.fake.finish_run(BOSS, "rolled_back");
    h.fake.finish_run(TICKET, "failed");
    h.fake.finish_run(WORKER, "idle");
    h.fake.start_run(WORKER, None);
    h.fake.finish_run(WORKER, "idle");
    let actions = h.app.wf.tick().await.unwrap();
    assert!(settle_calls(&h, "settle").is_empty(), "{actions:?}");
    assert!(actions.iter().any(|a| a.contains(TICKET) && a.contains("did not finish")), "{actions:?}");
    assert!(actions.iter().any(|a| a.contains(WORKER) && a.contains("newer turn")), "{actions:?}");
    assert!(actions.iter().any(|a| a.contains(BOSS) && a.contains("did not finish")), "{actions:?}");
    assert!(h.app.wf.tick().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_thread_that_unsettles_itself_cancels_its_held_settle() {
    let h = H::with_tools();
    h.load_catalog().await;
    h.fake.start_run(TICKET, None);
    result(&h.exec_as(TICKET, r#"async () => t3.thread_organize({ action: "settle" })"#).await);
    let code = format!(r#"async () => t3.thread_organize({{ threadId: "{TICKET}", action: "unsettle" }})"#);
    result(&h.exec_as(TICKET, &code).await);
    h.fake.finish_run(TICKET, "idle");
    h.app.wf.tick().await.unwrap();
    assert!(settle_calls(&h, "settle").is_empty());
    assert_eq!(settle_calls(&h, "unsettle").len(), 1);
}

#[tokio::test]
async fn a_self_settle_is_refused_when_t3_cannot_name_the_turn() {
    let h = H::with_tools();
    h.load_catalog().await;
    h.fake.start_run(TICKET, None);
    h.fake.fail_tool("t3_thread_read");
    let err = err_text(&h.exec_as(TICKET, r#"async () => t3.thread_organize({ action: "settle" })"#).await).to_string();
    assert!(err.contains("try again"), "{err}");
    h.fake.clear_faults();
    h.fake.update(TICKET, json!({"latestRunId": null}));
    let err = err_text(&h.exec_as(TICKET, r#"async () => t3.thread_organize({ action: "settle" })"#).await).to_string();
    assert!(err.contains("names no run"), "{err}");
    h.fake.finish_run(TICKET, "idle");
    h.app.wf.tick().await.unwrap();
    assert!(settle_calls(&h, "settle").is_empty());
}

#[tokio::test]
async fn an_idle_thread_settling_itself_through_execute_settles_at_once() {
    let h = H::with_tools();
    h.load_catalog().await;
    let out = result(&h.exec_as(TICKET, r#"async () => t3.thread_organize({ action: "settle" })"#).await);
    assert_eq!(out["settled"], true, "{out}");
    assert_eq!(settle_calls(&h, "settle"), vec![json!({"threadId": TICKET, "action": "settle"})]);
}

#[tokio::test]
async fn a_failed_board_settle_stays_unsettled_and_the_next_pass_retries_it() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    h.fake.fail_tool("t3_thread_organize");
    let out = h.app.wf.settle_ticket(TICKET).await.unwrap();
    assert_eq!(out["settled"], false, "{out}");
    assert_eq!(out["t3"]["ok"], false, "{out}");
    assert_eq!(snapshot(&h)["counts"]["settled"], 0);
    h.clock.advance_minutes(24 * 60);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(labels(&snapshot(&h)["tree"]), [json!("widgets#41")]);
    h.fake.clear_faults();
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(labels(&snapshot(&h)["settled"]["tickets"]), [json!("widgets#41")]);
    assert_eq!(settle_calls(&h, "settle"), vec![json!({"threadId": TICKET, "action": "settle"})]);
}

#[tokio::test]
async fn a_settle_that_lands_after_a_restore_leaves_the_ticket_restored() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    h.fake.set_delay(Duration::from_millis(300));
    let app = h.app.clone();
    let slow = tokio::spawn(async move { app.wf.settle_ticket(TICKET).await.unwrap() });
    tokio::time::sleep(Duration::from_millis(50)).await;
    h.fake.set_delay(Duration::ZERO);
    assert_eq!(h.app.wf.settle_ticket(TICKET).await.unwrap()["settled"], true);
    h.clock.advance_minutes(1);
    h.app.wf.restore_ticket(TICKET).await.unwrap();
    let late = slow.await.unwrap();
    assert_eq!(late["settled"], false, "{late}");
    assert_eq!(labels(&snapshot(&h)["tree"]), [json!("widgets#41")]);
    assert_eq!(snapshot(&h)["counts"]["settled"], 0);
}

#[tokio::test]
async fn a_ticket_whose_thread_is_gone_settles_on_the_board() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    h.fake.remove(TICKET);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(labels(&snapshot(&h)["settled"]["tickets"]), [json!("widgets#41")]);
    assert!(settle_calls(&h, "settle").is_empty());
}

#[tokio::test]
async fn a_restored_ticket_ignores_a_t3_settle_older_than_the_restore() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    h.app.wf.settle_ticket(TICKET).await.unwrap();
    h.clock.advance_minutes(10);
    h.fake.fail_tool("t3_thread_organize");
    h.app.wf.restore_ticket(TICKET).await.unwrap();
    h.fake.update(TICKET, json!({"settled": true, "settledAt": "2026-11-17T12:00:00.000Z"}));
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(labels(&snapshot(&h)["tree"]), [json!("widgets#41")]);
    h.clock.advance_minutes(10);
    h.fake.update(TICKET, json!({"settledAt": "2026-11-17T12:15:00.000Z"}));
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(labels(&snapshot(&h)["settled"]["tickets"]), [json!("widgets#41")]);
}

#[tokio::test]
async fn a_restored_ticket_stays_restored_while_its_thread_is_archived() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    h.fake.update(TICKET, json!({"archived": true}));
    h.app.wf.board_tick().await.unwrap();
    h.clock.advance_minutes(10);
    h.app.wf.restore_ticket(TICKET).await.unwrap();
    h.fake.update(TICKET, json!({"updatedAt": "2026-11-17T12:30:00.000Z"}));
    h.clock.advance_minutes(30);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(labels(&snapshot(&h)["tree"]), [json!("widgets#41")]);
}

#[tokio::test]
async fn a_restored_ticket_is_not_settled_again_at_once() {
    let h = H::new();
    done_ticket(&h, TICKET, "widgets#41").await;
    let ask = closed_ask(&h, "What is waiting?").await;
    h.clock.advance_minutes(25 * 60);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(snapshot(&h)["counts"]["settled"], 2);
    h.app.wf.restore_ticket(TICKET).await.unwrap();
    h.app.wf.restore_ask(&ask).unwrap();
    h.clock.advance_minutes(60);
    h.app.wf.board_tick().await.unwrap();
    let st = snapshot(&h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#41")]);
    assert_eq!(st["asks"][0]["id"], ask.as_str());
    assert_eq!(st["counts"]["settled"], 0);
    h.clock.advance_minutes(24 * 60);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(snapshot(&h)["counts"]["settled"], 2);
}

#[tokio::test]
async fn settle_and_restore_work_through_the_routes_and_call_t3() {
    let s = start(H::new()).await;
    done_ticket(&s.h, TICKET, "widgets#41").await;
    let ask = closed_ask(&s.h, "What is waiting?").await;
    let ticket_settle = format!("/api/tickets/{TICKET}/settle");
    assert_eq!(s.post(&ticket_settle, json!({}), None, None).await.status(), 403);
    assert_eq!(s.post(&ticket_settle, json!({}), Some("nope"), None).await.status(), 403);
    let ask_settle = format!("/api/asks/{ask}/settle");
    assert_eq!(s.post(&ask_settle, json!({}), None, None).await.status(), 403);
    assert_eq!(s.post("/api/settle-done", json!({}), None, None).await.status(), 403);
    assert_eq!(snapshot(&s.h)["counts"]["settled"], 0);
    assert!(settle_calls(&s.h, "settle").is_empty());

    let r = s.post(&ticket_settle, json!({}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    assert_eq!((body["settled"].clone(), body["t3"]["ok"].clone()), (json!(true), json!(true)));
    assert_eq!(s.post(&ask_settle, json!({}), Some(&s.csrf()), None).await.status(), 200);
    let st = snapshot(&s.h);
    assert_eq!(st["tree"], json!([]));
    assert_eq!(st["asks"], json!([]));
    assert_eq!(st["settled"]["tickets"][0]["thread"], TICKET);
    assert_eq!(st["settled"]["asks"][0]["id"], ask.as_str());
    assert_eq!(st["counts"]["settled"], 2);
    assert_eq!(settle_calls(&s.h, "settle"), vec![json!({"threadId": TICKET, "action": "settle"})]);
    assert_eq!(s.post(&ticket_settle, json!({}), Some(&s.csrf()), None).await.status(), 400);

    let ticket_restore = format!("/api/tickets/{TICKET}/restore");
    let ask_restore = format!("/api/asks/{ask}/restore");
    assert_eq!(s.post(&ticket_restore, json!({}), None, None).await.status(), 403);
    assert_eq!(s.post(&ticket_restore, json!({}), Some(&s.csrf()), None).await.status(), 200);
    assert_eq!(s.post(&ask_restore, json!({}), Some(&s.csrf()), None).await.status(), 200);
    let st = snapshot(&s.h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#41")]);
    assert_eq!(st["asks"][0]["id"], ask.as_str());
    assert_eq!(st["counts"]["settled"], 0);
    assert_eq!(settle_calls(&s.h, "unsettle"), vec![json!({"threadId": TICKET, "action": "unsettle"})]);
    assert_eq!(s.post(&ticket_restore, json!({}), Some(&s.csrf()), None).await.status(), 400);
    assert_eq!(s.post(&ask_restore, json!({}), Some(&s.csrf()), None).await.status(), 400);
    let missing = s.post("/api/tickets/nope/settle", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(missing.status(), 404);
    assert_eq!(s.post("/api/asks/q99/settle", json!({}), Some(&s.csrf()), None).await.status(), 404);
    assert_eq!(s.post("/api/asks/bogus/settle", json!({}), Some(&s.csrf()), None).await.status(), 404);
}

#[tokio::test]
async fn open_tickets_and_open_asks_cannot_be_settled() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let a = s.h.app.wf.ask("Still working?").await.unwrap();
    let r = s.post(&format!("/api/tickets/{TICKET}/settle"), json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 400);
    let err: Value = r.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("only done tickets"), "{err}");
    let r = s.post(&format!("/api/asks/{}/settle", a["id"].as_str().unwrap()), json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 400);
    let err: Value = r.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("only closed asks"), "{err}");
    let st = snapshot(&s.h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#41")]);
    assert_eq!(st["counts"]["settled"], 0);
    assert!(s.h.fake.organized().is_empty());
}

#[tokio::test]
async fn a_t3_error_fails_settle_but_not_restore() {
    let s = start(H::new()).await;
    done_ticket(&s.h, TICKET, "widgets#41").await;
    s.h.fake.fail_tool("t3_thread_organize");
    let r = s.post(&format!("/api/tickets/{TICKET}/settle"), json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 502);
    let body = r.text().await.unwrap();
    assert!(body.contains("stays on the board") && body.contains("unreachable"), "{body}");
    assert_eq!(snapshot(&s.h)["counts"]["settled"], 0);
    s.h.fake.clear_faults();
    let r = s.post(&format!("/api/tickets/{TICKET}/settle"), json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(snapshot(&s.h)["counts"]["settled"], 1);
    s.h.fake.fail_tool("t3_thread_organize");
    let r = s.post(&format!("/api/tickets/{TICKET}/restore"), json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.json::<Value>().await.unwrap()["t3"]["ok"], false);
    assert_eq!(snapshot(&s.h)["counts"]["settled"], 0);
}

#[tokio::test]
async fn settle_done_settles_every_finished_item_and_returns_counts() {
    let s = start(H::new()).await;
    done_ticket(&s.h, TICKET, "widgets#41").await;
    join_board(&s.h, WORKER, "widgets#42").await;
    s.h.fake.put(thread("mcp:third", "idle", T0));
    done_ticket(&s.h, "mcp:third", "widgets#43").await;
    closed_ask(&s.h, "First?").await;
    s.h.app.wf.ask("Second?").await.unwrap();
    assert_eq!(s.post("/api/settle-done", json!({}), None, None).await.status(), 403);
    let r = s.post("/api/settle-done", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"tickets": 2, "asks": 1}));
    let st = snapshot(&s.h);
    assert_eq!(labels(&st["tree"]), [json!("widgets#42")]);
    assert_eq!(st["asks"].as_array().unwrap().len(), 1);
    assert_eq!(st["asks"][0]["status"], "running");
    assert_eq!(st["counts"]["settled"], 3);
    assert_eq!(settle_calls(&s.h, "settle").len(), 2);
    let again = s.post("/api/settle-done", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(again.json::<Value>().await.unwrap(), json!({"tickets": 0, "asks": 0}));
}

#[tokio::test]
async fn settled_items_are_newest_first_and_capped() {
    let h = H::new();
    for n in 0..205 {
        let id = format!("mcp:t{n}");
        h.fake.put(thread(&id, "idle", T0));
        done_ticket(&h, &id, &format!("widgets#{n}")).await;
        h.clock.advance_minutes(1);
        h.app.wf.settle_ticket(&id).await.unwrap();
    }
    for n in 0..205 {
        closed_ask(&h, &format!("Question {n}?")).await;
        h.clock.advance_minutes(1);
        h.app.wf.settle_ask(&format!("q{}", n + 1)).unwrap();
    }
    let st = snapshot(&h);
    assert_eq!(st["settled"]["tickets"].as_array().unwrap().len(), 200);
    assert_eq!(st["settled"]["asks"].as_array().unwrap().len(), 200);
    assert_eq!(st["settled"]["tickets"][0]["label"], "widgets#204");
    assert_eq!(st["settled"]["asks"][0]["id"], "q205");
    assert_eq!(st["counts"]["settled"], 410);
    assert_eq!(st["asks"], json!([]));
}

#[tokio::test]
async fn links_stored_before_settling_still_load() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#1").await;
    let ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    let mut raw = serde_json::to_value(&ln).unwrap();
    let keys = raw.as_object_mut().unwrap();
    assert!(keys.remove("settledAt").is_some() && keys.remove("restoredAt").is_some());
    let old: inspan::store::Link = serde_json::from_value(raw).unwrap();
    assert_eq!(old, ln);
    assert_eq!((old.settled_at, old.restored_at), (None, None));
}

#[tokio::test]
async fn links_stored_before_pausing_load_unpaused() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#1").await;
    let ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    let raw = serde_json::to_value(&ln).unwrap();
    assert!(raw.get("pausedAt").is_none(), "{raw}");
    let old: inspan::store::Link = serde_json::from_value(raw).unwrap();
    assert_eq!(old.paused_at, None);
}

#[tokio::test]
async fn pause_and_resume_through_the_routes_show_in_state() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    let pause = format!("/api/links/{TICKET}/pause");
    assert_eq!(s.post(&pause, json!({}), None, None).await.status(), 403);
    assert_eq!(snapshot(&s.h)["tree"][0]["status"], "idle");

    assert_eq!(s.post(&pause, json!({}), Some(&s.csrf()), None).await.status(), 200);
    let worker_pause = format!("/api/links/{WORKER}/pause");
    assert_eq!(s.post(&worker_pause, json!({}), Some(&s.csrf()), None).await.status(), 200);
    let st = snapshot(&s.h);
    let t = &st["tree"][0];
    assert_eq!((t["status"].clone(), t["paused"].clone()), (json!("paused"), json!(true)));
    assert!(t["pausedAt"].is_string());
    assert_eq!(t["workers"][0]["status"], "paused");
    assert!(s.h.tick(600).await.is_empty());
    s.h.fake.update(TICKET, json!({"status": "running"}));
    assert!(s.h.tick(601).await.is_empty());
    assert_eq!(snapshot(&s.h)["tree"][0]["status"], "running");
    assert_eq!(snapshot(&s.h)["tree"][0]["paused"], true);

    s.h.fake.update(TICKET, json!({"status": "idle"}));
    assert!(s.h.tick(602).await.is_empty());
    let resume = format!("/api/links/{TICKET}/resume");
    assert_eq!(s.post(&resume, json!({}), Some(&s.csrf()), None).await.status(), 200);
    let t = snapshot(&s.h)["tree"][0].clone();
    assert_eq!(
        (t["status"].clone(), t["paused"].clone(), t["pausedAt"].clone()),
        (json!("idle"), json!(false), Value::Null)
    );
    assert_eq!(s.post("/api/links/mcp:nobody/pause", json!({}), Some(&s.csrf()), None).await.status(), 404);
}

#[tokio::test]
async fn close_idle_open_ticket_through_route_then_settle() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    // Reproduce #213: ticket raised a gate, the gate card was dismissed, ticket sits idle.
    let gate =
        s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "e2e", "body": "**ACTION NEEDED:** reply \"close\""}))
            .await;
    s.h.app.wf.dismiss(gate["card"].as_str().unwrap()).await.unwrap();

    let close = format!("/api/tickets/{TICKET}/close");
    assert_eq!(s.post(&close, json!({}), None, None).await.status(), 403);
    assert_eq!(s.post(&close, json!({}), Some("nope"), None).await.status(), 403);
    assert_eq!(s.post("/api/tickets/mcp:nobody/close", json!({}), Some(&s.csrf()), None).await.status(), 404);
    assert_eq!(s.post(&format!("/api/tickets/{WORKER}/close"), json!({}), Some(&s.csrf()), None).await.status(), 404);
    assert_eq!(s.post(&close, json!({"bogus": true}), Some(&s.csrf()), None).await.status(), 400);
    assert_eq!(s.post(&format!("/api/tickets/{TICKET}/settle"), json!({}), Some(&s.csrf()), None).await.status(), 400);

    let r = s.post(&close, json!({}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body, json!({"thread": TICKET, "closed": true, "notified": false}));
    assert!(s.h.fake.sent().is_empty());

    let st = snapshot(&s.h);
    let t = &st["tree"][0];
    assert_eq!(
        (t["thread"].clone(), t["done"].clone(), t["status"].clone(), t["closedHow"].clone(), t["gate"].clone()),
        (json!(TICKET), json!(true), json!("done"), json!("closed-by-board"), Value::Null)
    );
    assert_eq!(st["counts"]["tickets"], 0);
    assert_eq!(s.post(&close, json!({}), Some(&s.csrf()), None).await.status(), 400);

    // Settle now accepts the closed ticket.
    let settled = s.post(&format!("/api/tickets/{TICKET}/settle"), json!({}), Some(&s.csrf()), None).await;
    assert_eq!(settled.status(), 200);
    let body: Value = settled.json().await.unwrap();
    assert_eq!((body["settled"].clone(), body["t3"]["ok"].clone()), (json!(true), json!(true)));
    let st = snapshot(&s.h);
    assert_eq!(st["tree"], json!([]));
    assert_eq!(st["settled"]["tickets"][0]["thread"], TICKET);

    // Closing a paused ticket with an open card resolves its card and clears paused.
    s.h.fake.put(thread("mcp:t2", "idle", T0));
    join_board(&s.h, "mcp:t2", "widgets#42").await;
    s.h.wf("mcp:t2", "send", json!({"kind": "report", "body": "stuck"})).await;
    assert_eq!(s.post("/api/links/mcp:t2/pause", json!({}), Some(&s.csrf()), None).await.status(), 200);
    assert_eq!(snapshot(&s.h)["cards"].as_array().unwrap().len(), 1);
    assert_eq!(s.post("/api/tickets/mcp:t2/close", json!({}), Some(&s.csrf()), None).await.status(), 200);
    let st = snapshot(&s.h);
    assert!(st["cards"].as_array().unwrap().is_empty());
    assert_eq!((st["tree"][0]["done"].clone(), st["tree"][0]["paused"].clone()), (json!(true), json!(false)));

    // A ticket that resumed running or waiting cannot be closed, leaving its link and cards intact.
    s.h.fake.put(thread("mcp:t3", "idle", T0));
    join_board(&s.h, "mcp:t3", "widgets#43").await;
    s.h.wf("mcp:t3", "send", json!({"kind": "report", "body": "check"})).await;
    s.h.fake.update("mcp:t3", json!({"status": "running"}));
    let running = s.post("/api/tickets/mcp:t3/close", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(running.status(), 400);
    let err: Value = running.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("running"), "{err}");
    s.h.fake.update("mcp:t3", json!({"status": "waiting"}));
    let waiting = s.post("/api/tickets/mcp:t3/close", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(waiting.status(), 400);
    let err: Value = waiting.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("waiting"), "{err}");
    let st = snapshot(&s.h);
    assert_eq!(st["cards"].as_array().unwrap().len(), 1);
    assert_eq!(st["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "mcp:t3").unwrap()["done"], false);

    // Transient T3 read error returns 503 and leaves link and cards untouched.
    s.h.fake.update("mcp:t3", json!({"status": "idle"}));
    s.h.fake.fail_tool("t3_thread_read");
    let unavailable = s.post("/api/tickets/mcp:t3/close", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(unavailable.status(), 503);
    s.h.fake.clear_faults_on("t3_thread_read");
    let st = snapshot(&s.h);
    assert_eq!(st["cards"].as_array().unwrap().len(), 1);
    assert_eq!(st["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "mcp:t3").unwrap()["done"], false);

    // A confirmed missing (gone) thread can still be closed from the board.
    s.h.fake.remove("mcp:t3");
    let gone = s.post("/api/tickets/mcp:t3/close", json!({}), Some(&s.csrf()), None).await;
    assert_eq!(gone.status(), 200);
    let st = snapshot(&s.h);
    assert!(st["cards"].as_array().unwrap().is_empty());
    assert_eq!(st["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "mcp:t3").unwrap()["done"], true);
}

#[tokio::test]
async fn close_ticket_optionally_notifies_the_thread() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let r = s.post(&format!("/api/tickets/{TICKET}/close"), json!({"notify": true}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    assert_eq!(
        (body["closed"].clone(), body["notified"].clone(), body["t3"]["ok"].clone()),
        (json!(true), json!(true), json!(true))
    );
    let handle = body["handle"].as_str().unwrap();
    let sent = s.h.fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["threadId"], TICKET);
    let msg = sent[0]["message"].as_str().unwrap();
    assert!(msg.starts_with(&format!("[inspan reply from=board msg={handle}]")), "{msg}");
    assert!(msg.contains("widgets#41 was closed from the board"), "{msg}");

    // A T3 send failure still closes the ticket and reports the error in t3.
    s.h.fake.put(thread("mcp:t2", "failed", T0));
    join_board(&s.h, "mcp:t2", "widgets#42").await;
    s.h.fake.fail_tool("t3_thread_send");
    let r = s.post("/api/tickets/mcp:t2/close", json!({"notify": true}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    assert_eq!(
        (body["closed"].clone(), body["notified"].clone(), body["t3"]["ok"].clone()),
        (json!(true), json!(false), json!(false))
    );
    assert!(body["t3"]["error"].as_str().is_some_and(|e| !e.is_empty()), "{body}");
    assert_eq!(
        snapshot(&s.h)["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "mcp:t2").unwrap()["done"],
        true
    );
}

#[tokio::test]
async fn the_service_view_sends_the_token_expiry_as_iso_beside_its_text() {
    use inspan::app::App;
    use inspan::clock::{FakeClock, local_datetime, parse_ts};
    use inspan::fake::{FakeDesktop, FakeGitHub, FakeRemotes, FakeT3, FakeTailscale};
    use inspan::store::Store;
    use inspan::t3::{BoxFut, T3Client, T3Error, T3Status};
    use std::sync::Arc;

    const EXPIRES: &str = "2026-11-19T17:00:00Z";

    struct ExpiringT3(FakeT3);

    impl T3Client for ExpiringT3 {
        fn call<'a>(&'a self, tool: &'a str, args: Value) -> BoxFut<'a, Result<Value, T3Error>> {
            self.0.call(tool, args)
        }

        fn list_tools(&self) -> BoxFut<'_, Result<Vec<Value>, T3Error>> {
            self.0.list_tools()
        }

        fn status(&self) -> T3Status {
            T3Status { connected: true, token_expires_at: Some(EXPIRES.into()), ..T3Status::default() }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let app = App::with_host_and_tailscale(
        Config::default(),
        Arc::new(Store::open(dir.path()).unwrap()),
        Arc::new(ExpiringT3(FakeT3::new())),
        Arc::new(FakeClock::at(T0)),
        Arc::new(FakeRemotes::default()),
        Arc::new(FakeGitHub::default()),
        Arc::new(FakeDesktop::default()),
        Arc::new(FakeTailscale::default()),
    );
    let v = app.wf.service_view();
    assert_eq!(v["tokenExpiresIso"], EXPIRES, "{v}");
    assert_eq!(v["tokenExpiresAt"], local_datetime(parse_ts(EXPIRES).unwrap()), "the server's text stays: {v}");
}

#[tokio::test]
async fn close_ticket_refuses_when_a_newer_running_observation_overtakes_a_stale_idle_read() {
    use inspan::app::App;
    use inspan::clock::FakeClock;
    use inspan::fake::{FakeDesktop, FakeGitHub, FakeRemotes, FakeT3, FakeTailscale};
    use inspan::store::Store;
    use inspan::t3::{BoxFut, T3Client, T3Error};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct BlockingPrListT3 {
        inner: Arc<FakeT3>,
        arm: AtomicBool,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    impl T3Client for BlockingPrListT3 {
        fn call<'a>(&'a self, tool: &'a str, args: Value) -> BoxFut<'a, Result<Value, T3Error>> {
            Box::pin(async move {
                if tool == "list_thread_pull_requests" && self.arm.swap(false, Ordering::AcqRel) {
                    self.entered.notify_one();
                    self.release.notified().await;
                }
                self.inner.call(tool, args).await
            })
        }

        fn list_tools(&self) -> BoxFut<'_, Result<Vec<Value>, T3Error>> {
            self.inner.list_tools()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeT3::new());
    fake.put(thread(TICKET, "idle", T0));
    fake.set_prs(
        TICKET,
        vec![json!({"number": 1, "url": "https://github.com/acme/widgets/pull/1", "state": "merged", "repository": "acme/widgets"})],
    );
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let t3 = Arc::new(BlockingPrListT3 {
        inner: fake.clone(),
        arm: AtomicBool::new(false),
        entered: entered.clone(),
        release: release.clone(),
    });
    let app = App::with_host_and_tailscale(
        Config::default(),
        Arc::new(Store::open(dir.path()).unwrap()),
        t3.clone(),
        Arc::new(FakeClock::at(T0)),
        Arc::new(FakeRemotes::default()),
        Arc::new(FakeGitHub::default()),
        Arc::new(FakeDesktop::default()),
        Arc::new(FakeTailscale::default()),
    );
    app.wf
        .dispatch("join", Some(TICKET), json!({"parent": "board", "label": "widgets#41", "role": "ticket"}))
        .await
        .unwrap();
    app.wf.dispatch("send", Some(TICKET), json!({"kind": "report", "body": "open report"})).await.unwrap();

    // Arm the pause on the close request's closed-PR lookup, after it has read "idle" from T3.
    fake.set_prs(
        TICKET,
        vec![
            json!({"number": 1, "url": "https://github.com/acme/widgets/pull/1", "state": "merged", "repository": "acme/widgets"}),
            json!({"number": 2, "url": "https://github.com/acme/widgets/pull/2", "state": "closed", "repository": "acme/widgets"}),
        ],
    );
    t3.arm.store(true, Ordering::Release);

    let wf_close = app.wf.clone();
    let close_task = tokio::spawn(async move { wf_close.close_ticket(TICKET, false).await });
    entered.notified().await;

    // A newer read observes the ticket running and publishes that status before the stale idle read finishes.
    fake.update(TICKET, json!({"status": "running"}));
    app.wf.board_view("board", false).await.unwrap();
    assert_eq!(app.wf.snapshot().unwrap()["tree"][0]["status"], "running");

    // Release the older read; it must not overwrite "running" or close the ticket.
    release.notify_one();
    let err = close_task.await.unwrap().expect_err("stale idle read must not close a running ticket");
    assert!(err.to_string().contains("running"), "{err:#}");

    let st = app.wf.snapshot().unwrap();
    assert_eq!((st["tree"][0]["done"].clone(), st["tree"][0]["status"].clone()), (json!(false), json!("running")));
    assert_eq!(st["cards"].as_array().unwrap().len(), 1);
}

const THREAD_LINK: &str = "https://app.t3.codes/threads/env-1/mcp%3Alaunch%3Aabc123";
const APP_LINK: &str = "t3code://threads/env-1/mcp%3Alaunch%3Aabc123";

#[test]
fn only_hosted_thread_links_map_to_the_desktop_scheme() {
    use inspan::desktop::app_link;
    assert_eq!(app_link(THREAD_LINK).as_deref(), Some(APP_LINK));
    for bad in [
        "https://github.com/o/widgets/pull/81",
        "http://app.t3.codes/threads/env-1/t1",
        "https://app.t3.codes/threads/env-1",
        "https://app.t3.codes/threads/env-1/t1/",
        "https://app.t3.codes/threads/env-1/t1/extra",
        "https://app.t3.codes/threads//t1",
        "https://app.t3.codes/threads/env-1/t1?x=1",
        "https://app.t3.codes/threads/env-1/t\"1",
        "https://app.t3.codes.evil/threads/env-1/t1",
    ] {
        assert_eq!(app_link(bad), None, "{bad}");
    }
}

#[tokio::test]
async fn a_thread_link_opens_in_the_running_desktop_app() {
    let s = start(H::new()).await;
    s.h.desktop.running.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = s.post("/api/open", json!({"link": THREAD_LINK}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"opened": true}));
    assert_eq!(*s.h.desktop.opened.lock().unwrap(), [APP_LINK]);
}

#[tokio::test]
async fn with_the_app_closed_the_page_is_told_to_open_a_tab() {
    let s = start(H::new()).await;
    let r = s.post("/api/open", json!({"link": THREAD_LINK}), Some(&s.csrf()), None).await;
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"opened": false}));
    assert!(s.h.desktop.opened.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_tab_setting_never_asks_the_desktop_app() {
    let config = Config::from_value(json!({"board": {"openLinks": "tab"}})).unwrap();
    let s = start(H::build(Vec::new(), config)).await;
    s.h.desktop.running.store(true, std::sync::atomic::Ordering::SeqCst);
    let st: Value = s.http.get(format!("{}/api/state", s.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["service"]["openLinks"], "tab");
    let r = s.post("/api/open", json!({"link": THREAD_LINK}), Some(&s.csrf()), None).await;
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"opened": false}));
    assert!(s.h.desktop.opened.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_open_route_refuses_other_links_and_missing_csrf() {
    let s = start(H::new()).await;
    s.h.desktop.running.store(true, std::sync::atomic::Ordering::SeqCst);
    let st: Value = s.http.get(format!("{}/api/state", s.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(st["service"]["openLinks"], "desktop");
    let pr = s.post("/api/open", json!({"link": "https://github.com/o/widgets/pull/81"}), Some(&s.csrf()), None).await;
    assert_eq!(pr.status(), 400);
    assert_eq!(s.post("/api/open", json!({"link": THREAD_LINK}), None, None).await.status(), 403);
    let foreign =
        s.post("/api/open", json!({"link": THREAD_LINK}), Some(&s.csrf()), Some("https://evil.example")).await;
    assert_eq!(foreign.status(), 403);
    assert!(s.h.desktop.opened.lock().unwrap().is_empty());
}

#[test]
fn open_links_accepts_only_desktop_or_tab() {
    assert!(Config::from_value(json!({"board": {"openLinks": "window"}})).is_err());
    assert_eq!(Config::default().board.open_links, inspan::config::OpenLinks::Desktop);
}

#[test]
fn undo_secs_defaults_to_three_and_stays_from_1_to_60() {
    assert_eq!(Config::default().board.undo_secs, 3);
    assert!(Config::from_value(json!({"board": {"undoSecs": 0}})).is_err());
    assert!(Config::from_value(json!({"board": {"undoSecs": 61}})).is_err());
    assert!(Config::from_value(json!({"board": {"undoSecs": 60}})).is_ok());
}

fn pending_launch(h: &H, label: &str, thread: Option<&str>, reported: bool) {
    let mut params = h.app.wf.config().link_params("overseer", "ticket").unwrap();
    params.down = 30;
    h.app
        .store
        .pending_put(&inspan::store::Pending {
            parent: BOARD.into(),
            label: label.into(),
            role: "ticket".into(),
            params,
            at: T0.into(),
            reported,
            thread: thread.map(String::from),
            link: None,
            project: None,
            identity: Default::default(),
            brief: None,
            nudged: None,
            unlinked: false,
            launch: Default::default(),
            launch_id: None,
            profile: None,
        })
        .unwrap();
}

fn launch_rows(h: &H) -> Vec<(String, Value, Value, Value)> {
    let mut rows: Vec<_> = h
        .app
        .wf
        .tree()
        .unwrap()
        .into_iter()
        .map(|t| {
            (t["label"].as_str().unwrap().to_string(), t["status"].clone(), t["launch"].clone(), t["hasThread"].clone())
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

#[tokio::test]
async fn a_pending_launch_reports_its_stage_and_whether_a_thread_exists() {
    let h = H::new();
    h.clock.set(T0);
    pending_launch(&h, "widgets#1", None, false);
    pending_launch(&h, "widgets#2", Some("mcp:joining"), false);
    pending_launch(&h, "widgets#3", Some("mcp:reported"), true);
    let preparing = launch_rows(&h);
    assert_eq!(preparing[0], ("widgets#1".into(), json!("launching"), json!("preparing"), json!(false)));
    assert_eq!((&preparing[1].2, &preparing[1].3), (&json!("joining"), &json!(true)));
    assert_ne!(preparing[1].1, json!("launching"));
    assert_eq!(preparing[2], ("widgets#3".into(), json!("stuck"), json!("stuck"), json!(true)));

    h.clock.set(&at(30));
    let late = launch_rows(&h);
    assert_eq!(late[0], ("widgets#1".into(), json!("stuck"), json!("stuck"), json!(false)));
    assert_eq!(late[1], ("widgets#2".into(), json!("stuck"), json!("stuck"), json!(true)));
}

#[tokio::test]
async fn state_carries_the_flow_cap_only_when_a_flow_is_configured() {
    assert_eq!(snapshot(&H::new())["flowMaxTickets"], Value::Null);
    let cfg = Config::from_value(
        json!({"flow": {"repos": ["acme/widgets"], "optIn": {"label": "flow"}, "maxTickets": 3, "launch": "off"}}),
    )
    .unwrap();
    assert_eq!(snapshot(&H::build(Vec::new(), cfg))["flowMaxTickets"], 3);
}

#[tokio::test]
async fn contexts_save_the_execution_statuses() {
    use reqwest::Method;
    let s = start(H::new()).await;
    let spec = json!({"statuses": ["external", "alert", "pr-review", "paused", "ready", "pr-green", "running"]});
    let (code, r) = s.context(Method::PUT, "c1", json!({"name": "Shipping", "spec": spec}), Some(&s.csrf())).await;
    assert_eq!(code, 201, "{r}");
    assert_eq!(
        r["context"]["spec"]["statuses"],
        json!(["running", "paused", "pr-green", "pr-review", "alert", "ready", "external"]),
        "{r}"
    );
}

fn worker_pr(h: &H) -> Value {
    let tree = h.app.wf.tree().unwrap();
    let t = tree.iter().find(|t| t["label"] == "widgets#41").unwrap();
    t["workers"][0]["pr"].clone()
}

fn pr_lists(h: &H) -> usize {
    h.fake.calls().iter().filter(|c| *c == "list_thread_pull_requests").count()
}

async fn ticket_with_worker(h: &H) {
    join_board(h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/2", "role": "worker"})).await;
}

#[tokio::test]
async fn api_state_reports_an_open_prs_readiness_from_the_last_reconcile() {
    use inspan::fake::{check_run, github_pr};
    let s = start(H::new()).await;
    ticket_with_worker(&s.h).await;
    s.h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "open")]);
    s.h.tick(1).await;
    let head = "1111111111111111111111111111111111111111";
    s.h.github.set_pr("acme/widgets", 81, github_pr(head, "CLEAN", false));
    s.h.github.update_pr("acme/widgets", 81, json!({"reviewDecision": "APPROVED"}));
    s.h.github.set_checks("acme/widgets", 81, json!([check_run("build", "SUCCESS")]));
    let worker = |st: &Value| {
        let t = st["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#41").unwrap();
        t["workers"][0]["pr"].clone()
    };
    assert!(worker(&s.get("/api/state").await).get("readiness").is_none());

    s.h.app.wf.reconcile().await.unwrap();

    let pr = worker(&s.get("/api/state").await);
    assert_eq!(pr["state"], "open");
    assert_eq!(
        pr["readiness"],
        json!({"isDraft": false, "mergeStateStatus": "CLEAN", "reviewDecision": "APPROVED", "checks": "passing"})
    );
    assert_eq!(s.h.github.operations(), ["reconcile"]);
}

#[tokio::test]
async fn api_state_lists_requested_changes_only_for_a_pr_with_changes_requested() {
    use inspan::fake::github_pr;
    let s = start(H::new()).await;
    ticket_with_worker(&s.h).await;
    s.h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "open"), pull_request("acme/widgets", 82, "open")]);
    s.h.tick(1).await;
    let head = "1111111111111111111111111111111111111111";
    let review = json!({"nodes": [{
        "id": "R1", "state": "CHANGES_REQUESTED", "body": "Please split this PR.",
        "url": "https://github.com/acme/widgets/pull/82#pullrequestreview-1", "author": {"__typename": "User", "login": "alice"}
    }]});
    for (n, decision) in [(81, "APPROVED"), (82, "CHANGES_REQUESTED")] {
        s.h.github.set_pr("acme/widgets", n, github_pr(head, "BLOCKED", false));
        s.h.github.update_pr(
            "acme/widgets",
            n,
            json!({"reviewDecision": decision, "latestOpinionatedReviews": review}),
        );
    }

    s.h.app.wf.reconcile().await.unwrap();

    let asked: Vec<Value> =
        s.h.github
            .calls()
            .into_iter()
            .filter(|c| c["operation"] == "requestedChanges")
            .map(|c| c["variables"]["number"].clone())
            .collect();
    assert_eq!(asked, [json!(82)], "only the pull request with changes requested is read again");
    assert!(s.h.app.store.pr_seen_get("acme/widgets", 81).unwrap().unwrap().requested_changes.is_none());
    let state = s.get("/api/state").await;
    let t = state["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#41").unwrap();
    let shown = &t["workers"][0]["pr"];
    assert_eq!(shown["url"], "https://github.com/acme/widgets/pull/82", "{shown}");
    assert_eq!(
        shown["readiness"]["requestedChanges"],
        json!({"items": [{
            "id": "R1", "summary": "Please split this PR.", "excerpt": "Please split this PR.", "path": null, "line": null,
            "url": "https://github.com/acme/widgets/pull/82#pullrequestreview-1", "author": "alice", "outdated": false
        }], "total": 1})
    );
    assert_eq!(shown["verdict"], "changes");
}

const COUNTS: [PrCounts; 3] = [PrCounts::Omitted, PrCounts::Null, PrCounts::Explicit];

fn counted(counts: PrCounts) -> H {
    let h = H::new();
    h.fake.set_pr_counts(counts);
    h
}

#[tokio::test]
async fn a_finished_workers_merged_pr_shows_on_the_board() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "open")]);
        h.tick(1).await;
        assert_eq!(worker_pr(&h)["state"], "open", "{counts:?}");
        assert_eq!(pr_lists(&h), 0, "{counts:?}");
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        let pr = worker_pr(&h);
        assert_eq!(
            (pr["number"].clone(), pr["state"].clone(), pr["url"].clone()),
            (json!(81), json!("merged"), json!("https://github.com/acme/widgets/pull/81")),
            "{counts:?}"
        );
        let tree = h.app.wf.tree().unwrap();
        assert_eq!(tree[0]["workers"][0]["done"], true);
        h.tick(2).await;
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(pr_lists(&h), 1, "{counts:?}");
    }
}

#[tokio::test]
async fn a_finished_workers_closed_pr_shows_after_a_restart() {
    for counts in COUNTS {
        let mut h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 82, "closed")]);
        h.wf(WORKER, "send", json!({"kind": "closed", "body": "abandoned"})).await;
        assert_eq!(worker_pr(&h)["state"], "closed", "{counts:?}");
        h.reopen();
        assert_eq!(worker_pr(&h), Value::Null);
        h.app.wf.board_tick().await.unwrap();
        let pr = worker_pr(&h);
        assert_eq!((pr["number"].clone(), pr["state"].clone()), (json!(82), json!("closed")), "{counts:?}");
    }
}

#[tokio::test]
async fn a_finished_workers_merged_pr_shows_after_a_restart() {
    for counts in COUNTS {
        let mut h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "open")]);
        h.tick(1).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        let t = &h.app.wf.tree().unwrap()[0];
        assert_eq!(t["workers"][0]["pr"]["state"], "merged", "{counts:?}: {t}");
        assert_eq!(t["progress"], Value::Null, "{counts:?}");
        assert_eq!(pr_lists(&h), 2, "{counts:?}");
    }
}

#[tokio::test]
async fn an_open_pr_the_summary_lists_in_full_needs_no_list_read() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake
            .set_prs(WORKER, vec![pull_request("acme/widgets", 81, "open"), pull_request("acme/widgets", 82, "open")]);
        h.tick(1).await;
        h.app.wf.board_tick().await.unwrap();
        let pr = worker_pr(&h);
        assert_eq!((pr["number"].clone(), pr["state"].clone()), (json!(82), json!("open")), "{counts:?}");
        assert_eq!(pr_lists(&h), 0, "{counts:?}");
    }
}

#[tokio::test]
async fn a_summary_that_cannot_account_for_every_pr_is_listed_in_full() {
    let gaps = [
        json!({"openPullRequestCount": 1}),
        json!({"openPullRequestCount": null, "pullRequests": [pull_request("acme/widgets", 81, "open")]}),
        json!({"openPullRequestCount": 2, "pullRequests": [pull_request("acme/widgets", 81, "open")]}),
    ];
    for gap in gaps {
        let h = H::new();
        h.fake.set_pr_counts(PrCounts::Explicit);
        ticket_with_worker(&h).await;
        let mut th = thread(WORKER, "idle", T0);
        th["pullRequestCount"] = json!(2);
        for (k, v) in gap.as_object().unwrap() {
            th[k] = v.clone();
        }
        h.fake.put(th);
        h.fake.set_prs_before_list(
            WORKER,
            vec![pull_request("acme/widgets", 81, "open"), pull_request("acme/widgets", 82, "merged")],
        );
        h.tick(1).await;
        let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
        assert_eq!((w["pr"]["number"].clone(), w["pr"]["state"].clone()), (json!(81), json!("open")), "{gap}: {w}");
        assert_eq!(w["otherPrs"][0]["number"], 82, "{gap}: {w}");
        assert_eq!(pr_lists(&h), 1, "{gap}");
    }
}

#[tokio::test]
async fn a_worker_with_several_prs_keeps_its_open_one_first_and_shows_the_last_merge() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(
            WORKER,
            vec![pull_request("acme/widgets", 81, "open"), pull_request("acme/widgets", 82, "merged")],
        );
        h.tick(1).await;
        let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
        assert_eq!((w["pr"]["number"].clone(), w["pr"]["state"].clone()), (json!(81), json!("open")), "{counts:?}");
        assert_eq!(w["otherPrs"][0]["number"], 82, "{counts:?}: {w}");
        h.fake.set_prs(
            WORKER,
            vec![pull_request("acme/widgets", 81, "merged"), pull_request("acme/widgets", 82, "merged")],
        );
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
        assert_eq!((w["pr"]["number"].clone(), w["pr"]["state"].clone()), (json!(82), json!("merged")), "{counts:?}");
        assert_eq!(w["otherPrs"][0]["number"], 81, "{counts:?}: {w}");
        assert_eq!(pr_lists(&h), 2, "{counts:?}");
    }
}

#[tokio::test]
async fn a_reopened_pr_is_listed_again_when_it_closes() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 83, "closed")]);
        h.tick(3).await;
        assert_eq!(worker_pr(&h)["state"], "closed", "{counts:?}");
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 83, "open")]);
        h.tick(4).await;
        assert_eq!(worker_pr(&h)["state"], "open", "{counts:?}");
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 83, "merged")]);
        h.tick(5).await;
        assert_eq!(worker_pr(&h)["state"], "merged", "{counts:?}");
        assert_eq!(pr_lists(&h), 2, "{counts:?}");
    }
}

#[tokio::test]
async fn a_failed_pr_lookup_is_retried_on_the_next_board_tick() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 84, "merged")]);
        h.fake.fail_tool("list_thread_pull_requests");
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        assert_eq!(worker_pr(&h), Value::Null);
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(worker_pr(&h), Value::Null);
        h.fake.clear_faults_on("list_thread_pull_requests");
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(worker_pr(&h)["state"], "merged", "{counts:?}");
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(pr_lists(&h), 3, "{counts:?}");
    }
}

#[tokio::test]
async fn a_failed_pr_lookup_keeps_the_last_pr_the_board_showed() {
    for counts in COUNTS {
        let mut h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "open")]);
        h.tick(1).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
        h.fake.fail_tool("list_thread_pull_requests");
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        let pr = worker_pr(&h);
        assert_eq!((pr["number"].clone(), pr["state"].clone()), (json!(81), json!("open")), "{counts:?}");
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(worker_pr(&h)["number"], 81, "{counts:?}");
        assert_eq!(pr_lists(&h), 2, "{counts:?}: the board tick tries the lookup again");
        h.reopen();
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(worker_pr(&h), Value::Null, "{counts:?}: nothing good is known after a restart");
        h.fake.clear_faults_on("list_thread_pull_requests");
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(worker_pr(&h)["state"], "merged", "{counts:?}");
    }
}

#[tokio::test]
async fn a_failed_pr_lookup_shows_the_prs_the_summary_still_lists() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
        h.tick(1).await;
        assert_eq!(worker_pr(&h)["number"], 81, "{counts:?}");
        h.fake.set_prs(
            WORKER,
            vec![pull_request("acme/widgets", 81, "merged"), pull_request("fork/widgets", 82, "open")],
        );
        h.fake.fail_tool("list_thread_pull_requests");
        h.tick(2).await;
        let pr = worker_pr(&h);
        assert_eq!(
            (pr["repository"].clone(), pr["number"].clone(), pr["state"].clone()),
            (json!("fork/widgets"), json!(82), json!("open")),
            "{counts:?}"
        );
    }
}

#[tokio::test]
async fn a_pr_list_shorter_than_the_summary_count_is_shown_and_read_again() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        let both = vec![pull_request("acme/widgets", 81, "merged"), pull_request("acme/widgets", 82, "merged")];
        h.fake.set_prs(WORKER, both.clone());
        h.fake.set_prs_before_list(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        assert_eq!(worker_pr(&h)["number"], 81, "{counts:?}");
        h.fake.set_prs(WORKER, both);
        h.app.wf.board_tick().await.unwrap();
        let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
        assert_eq!(
            (w["pr"]["number"].clone(), w["otherPrs"][0]["number"].clone()),
            (json!(82), json!(81)),
            "{counts:?}"
        );
        h.app.wf.board_tick().await.unwrap();
        assert_eq!(pr_lists(&h), 2, "{counts:?}: the complete list is kept");
    }
}

#[tokio::test]
async fn a_short_pr_list_keeps_the_prs_the_summary_lists() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(
            WORKER,
            vec![pull_request("acme/widgets", 81, "merged"), pull_request("fork/widgets", 82, "open")],
        );
        h.fake.set_prs_before_list(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
        h.tick(1).await;
        let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
        assert_eq!(
            (w["pr"]["repository"].clone(), w["pr"]["number"].clone(), w["otherPrs"][0]["number"].clone()),
            (json!("fork/widgets"), json!(82), json!(81)),
            "{counts:?}: {w}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_hung_read_of_a_closed_worker_does_not_hold_the_board_pass() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.put(thread(SECOND, "idle", T0));
    h.wf(SECOND, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;
    for w in [WORKER, SECOND] {
        h.wf(w, "send", json!({"kind": "handoff", "body": "done"})).await;
    }
    for (w, n) in [(WORKER, 81), (SECOND, 82)] {
        h.fake.set_prs(w, vec![pull_request("acme/widgets", n, "merged")]);
    }
    let gate = inspan::fake::Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(WORKER).gate(&gate));
    for _ in 0..2 {
        tokio::time::timeout(Duration::from_secs(120), h.app.wf.board_tick())
            .await
            .expect("the board pass ends while a read hangs")
            .unwrap();
    }
    let tree = h.app.wf.tree().unwrap();
    let second = tree[0]["workers"].as_array().unwrap().iter().find(|w| w["thread"] == SECOND).unwrap().clone();
    assert_eq!(second["pr"]["state"], "merged", "{second}");
}

#[tokio::test(start_paused = true)]
async fn a_closed_workers_read_that_outlasts_the_board_pass_still_lands() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
    let gate = inspan::fake::Gate::new();
    h.fake.fault(Rule::on("t3_thread_read").target(WORKER).gate(&gate));
    for _ in 0..2 {
        h.app.wf.board_tick().await.unwrap();
    }
    assert_eq!(gate.count(), 1, "a read still running is not started again");
    gate.release();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
    assert_eq!(w["pr"]["state"], "merged", "{w}");
}

#[tokio::test]
async fn a_short_pr_list_keeps_the_summarys_stack_order() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(
        WORKER,
        vec![
            pull_request("acme/widgets", 80, "merged"),
            pull_request("acme/widgets", 81, "open"),
            pull_request("acme/widgets", 82, "open"),
        ],
    );
    h.fake.set_prs_before_list(WORKER, vec![pull_request("acme/widgets", 82, "open")]);
    h.tick(1).await;
    let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
    assert_eq!((w["pr"]["number"].clone(), w["otherPrs"][0]["number"].clone()), (json!(82), json!(81)), "{w}");
}

#[tokio::test]
async fn a_short_pr_list_keeps_its_own_order() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(
        WORKER,
        vec![
            pull_request("acme/widgets", 80, "merged"),
            pull_request("acme/widgets", 81, "open"),
            pull_request("acme/widgets", 82, "merged"),
        ],
    );
    h.fake.set_prs_before_list(
        WORKER,
        vec![pull_request("acme/widgets", 81, "closed"), pull_request("acme/widgets", 82, "merged")],
    );
    h.tick(1).await;
    let w = &h.app.wf.tree().unwrap()[0]["workers"][0];
    assert_eq!((w["pr"]["number"].clone(), w["pr"]["state"].clone()), (json!(82), json!("merged")), "{w}");
}

#[tokio::test(start_paused = true)]
async fn slow_closed_worker_reads_take_turns_across_board_passes() {
    let h = H::new();
    h.fake.set_pr_counts(PrCounts::Explicit);
    ticket_with_worker(&h).await;
    h.fake.put(thread(SECOND, "idle", T0));
    h.wf(SECOND, "join", json!({"parent": TICKET, "label": "#41 PR 2/2", "role": "worker"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "closed")]);
    for w in [WORKER, SECOND] {
        h.wf(w, "send", json!({"kind": "handoff", "body": "done"})).await;
    }
    h.fake.set_prs(SECOND, vec![pull_request("acme/widgets", 82, "merged")]);
    h.fake.set_delay(Duration::from_secs(6));
    for _ in 0..2 {
        h.app.wf.board_tick().await.unwrap();
    }
    let tree = h.app.wf.tree().unwrap();
    let second = tree[0]["workers"].as_array().unwrap().iter().find(|w| w["thread"] == SECOND).unwrap().clone();
    assert_eq!(second["pr"]["state"], "merged", "{second}");
}

#[tokio::test(start_paused = true)]
async fn a_closed_worker_cut_short_is_read_first_as_more_come_due() {
    let h = H::new();
    h.fake.set_pr_counts(PrCounts::Explicit);
    ticket_with_worker(&h).await;
    h.fake.put(thread(SECOND, "idle", T0));
    h.wf(SECOND, "join", json!({"parent": TICKET, "label": "#41 PR 2/9", "role": "worker"})).await;
    h.app.wf.board_tick().await.unwrap();
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "done"})).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
    let closed = |w: &'static str, n: u64| {
        let h = &h;
        async move {
            h.fake.put(thread(w, "idle", T0));
            if w != SECOND {
                h.wf(w, "join", json!({"parent": TICKET, "label": format!("#41 PR {n}/9"), "role": "worker"})).await;
            }
            h.fake.set_prs(w, vec![pull_request("acme/widgets", 80 + n, "closed")]);
            h.wf(w, "send", json!({"kind": "handoff", "body": "abandoned"})).await;
        }
    };
    closed(SECOND, 2).await;
    h.fake.set_delay(Duration::from_secs(6));
    for (w, n) in [(None, 0), (Some("mcp:worker-3"), 3), (Some("mcp:worker-4"), 4)] {
        if let Some(w) = w {
            h.fake.set_delay(Duration::ZERO);
            closed(w, n).await;
            h.fake.set_delay(Duration::from_secs(6));
        }
        h.app.wf.board_tick().await.unwrap();
    }
    let tree = h.app.wf.tree().unwrap();
    let first = tree[0]["workers"].as_array().unwrap().iter().find(|w| w["thread"] == WORKER).unwrap().clone();
    assert_eq!(first["pr"]["state"], "merged", "{first}");
}

#[tokio::test(start_paused = true)]
async fn new_closed_workers_on_one_ticket_do_not_hold_back_another_tickets_worker() {
    const OTHER: &str = "mcp:ticket-2";
    const LATE: &str = "mcp:worker-b";
    let h = H::new();
    h.fake.set_pr_counts(PrCounts::Explicit);
    ticket_with_worker(&h).await;
    join_board(&h, OTHER, "widgets#42").await;
    let closed = |parent: &'static str, w: &'static str, n: u64| {
        let h = &h;
        async move {
            h.fake.put(thread(w, "idle", T0));
            if w != WORKER {
                h.wf(w, "join", json!({"parent": parent, "label": format!("#4x PR {n}/9"), "role": "worker"})).await;
            }
            if parent == TICKET {
                h.fake.set_prs(w, vec![pull_request("acme/widgets", 80 + n, "closed")]);
            }
            h.wf(w, "send", json!({"kind": "handoff", "body": "abandoned"})).await;
        }
    };
    closed(TICKET, WORKER, 1).await;
    closed(TICKET, SECOND, 2).await;
    closed(OTHER, LATE, 9).await;
    h.fake.set_prs(LATE, vec![pull_request("acme/widgets", 99, "merged")]);
    h.fake.set_delay(Duration::from_secs(6));
    for (w, n) in [(None, 0), (Some("mcp:worker-3"), 3), (Some("mcp:worker-4"), 4)] {
        if let Some(w) = w {
            h.fake.set_delay(Duration::ZERO);
            closed(TICKET, w, n).await;
            h.fake.set_delay(Duration::from_secs(6));
        }
        h.app.wf.board_tick().await.unwrap();
    }
    let tree = h.app.wf.tree().unwrap();
    let late = tree
        .iter()
        .flat_map(|t| t["workers"].as_array().unwrap().iter())
        .find(|w| w["thread"] == LATE)
        .unwrap()
        .clone();
    assert_eq!(late["pr"]["state"], "merged", "{late}");
}

#[tokio::test]
async fn a_finished_workers_closed_pr_that_reopens_behind_a_merged_one_shows_open() {
    for counts in COUNTS {
        let h = counted(counts);
        ticket_with_worker(&h).await;
        h.fake.set_prs(
            WORKER,
            vec![pull_request("acme/widgets", 81, "closed"), pull_request("acme/widgets", 82, "merged")],
        );
        h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
        assert_eq!(worker_pr(&h)["number"], 82, "{counts:?}");
        h.fake.set_prs(
            WORKER,
            vec![pull_request("acme/widgets", 81, "open"), pull_request("acme/widgets", 82, "merged")],
        );
        h.app.wf.board_tick().await.unwrap();
        let pr = worker_pr(&h);
        assert_eq!((pr["number"].clone(), pr["state"].clone()), (json!(81), json!("open")), "{counts:?}");
    }
}

#[tokio::test]
async fn a_closed_worker_with_no_pr_on_the_board_is_read_again() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
    h.fake.set_prs_before_list(WORKER, Vec::new());
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
    assert_eq!(worker_pr(&h), Value::Null);
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(worker_pr(&h)["state"], "merged");

    let h = H::new();
    ticket_with_worker(&h).await;
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
    assert_eq!(worker_pr(&h), Value::Null);
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 81, "merged")]);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(worker_pr(&h)["state"], "merged", "T3 reported the PR only after the handoff");
}

#[tokio::test]
async fn a_ticket_counts_four_merged_workers_and_shows_the_open_one_while_its_parent_stays_idle() {
    for counts in COUNTS {
        let mut h = counted(counts);
        h.wf(
            TICKET,
            "join",
            json!({"parent": BOARD, "label": "widgets#60", "role": "ticket", "issue": "acme/widgets#60"}),
        )
        .await;
        let workers: Vec<String> = (1..=5).map(|n| format!("mcp:worker-{n}")).collect();
        for (n, w) in (1u64..).zip(&workers) {
            h.fake.put(thread(w, "idle", T0));
            h.wf(
                w,
                "join",
                json!({"parent": TICKET, "label": format!("#60 PR {n}/5"), "role": "worker",
                       "issue": "acme/widgets#60", "part": format!("{n}/5")}),
            )
            .await;
            h.fake.set_prs(w, vec![pull_request("acme/widgets", 100 + n, "open")]);
            h.tick(n as i64).await;
            if n < 5 {
                h.fake.set_prs(w, vec![pull_request("acme/widgets", 100 + n, "merged")]);
                h.wf(w, "send", json!({"kind": "handoff", "body": format!("merged #{}", 100 + n)})).await;
            }
        }
        h.reopen();
        assert!(h.app.store.outbox_all().unwrap().is_empty(), "{counts:?}: every handoff was delivered");
        let parent = |h: &H| {
            let th = h.fake.thread(TICKET).unwrap();
            (sent_to(h, TICKET).len(), th["status"].clone(), th["latestRunId"].clone())
        };
        let before = parent(&h);
        h.tick(10).await;
        h.app.wf.board_tick().await.unwrap();

        let t = h.app.wf.tree().unwrap().into_iter().find(|t| t["label"] == "widgets#60").unwrap();
        assert_eq!(t["progress"], json!({"step": 5, "of": 5, "merged": 4}), "{counts:?}: {t}");
        let shown: Vec<(Value, Value)> = t["workers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["pr"]["number"].clone(), w["pr"]["state"].clone()))
            .collect();
        let want: Vec<(Value, Value)> =
            (101..=105).map(|n| (json!(n), json!(if n < 105 { "merged" } else { "open" }))).collect();
        assert_eq!(shown, want, "{counts:?}");
        assert_eq!(parent(&h), before, "{counts:?}: the parent gets no message and takes no turn");
    }
}

#[tokio::test]
async fn a_failed_read_at_handoff_is_retried_on_the_next_board_tick() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 85, "open")]);
    h.tick(1).await;
    assert_eq!(worker_pr(&h)["state"], "open");
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 85, "merged")]);
    h.fake.fail_tool("t3_thread_read");
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "merged at abc123"})).await;
    h.fake.clear_faults_on("t3_thread_read");
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(worker_pr(&h)["state"], "merged");
}

#[tokio::test]
async fn a_closed_pr_that_reopens_and_merges_between_reads_shows_merged() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 86, "closed")]);
    h.tick(1).await;
    assert_eq!(worker_pr(&h)["state"], "closed");
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 86, "merged")]);
    h.tick(2).await;
    assert_eq!(worker_pr(&h)["state"], "merged");
    h.tick(3).await;
    assert_eq!(pr_lists(&h), 2);
}

#[tokio::test]
async fn worker_prs_are_read_across_every_page() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_pr_page(2);
    h.fake.set_prs(
        WORKER,
        vec![
            pull_request("acme/widgets", 87, "merged"),
            pull_request("acme/widgets", 88, "merged"),
            pull_request("acme/widgets", 89, "merged"),
        ],
    );
    h.tick(1).await;
    assert_eq!((worker_pr(&h)["number"].clone(), worker_pr(&h)["state"].clone()), (json!(89), json!("merged")));
    assert_eq!(pr_lists(&h), 2);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_pr_lookup_gives_up_and_is_retried() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 90, "merged")]);
    h.fake.set_delay(Duration::from_secs(3600));
    h.tick(1).await;
    assert_eq!(worker_pr(&h), Value::Null);
    h.fake.set_delay(Duration::ZERO);
    h.tick(2).await;
    assert_eq!(worker_pr(&h)["state"], "merged");
}

#[tokio::test]
async fn a_pr_that_reopens_between_the_read_and_the_list_is_listed_again() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 91, "closed")]);
    h.fake.set_prs_before_list(WORKER, vec![pull_request("acme/widgets", 91, "open")]);
    h.tick(1).await;
    assert_eq!(worker_pr(&h)["state"], "open");
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 91, "merged")]);
    h.tick(2).await;
    assert_eq!(worker_pr(&h)["state"], "merged");
}

#[tokio::test]
async fn a_worker_that_finishes_with_an_open_pr_shows_its_merge() {
    let h = H::new();
    ticket_with_worker(&h).await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 92, "closed")]);
    h.fake.set_prs_before_list(WORKER, vec![pull_request("acme/widgets", 92, "open")]);
    h.wf(WORKER, "send", json!({"kind": "handoff", "body": "ready to merge"})).await;
    assert_eq!(worker_pr(&h)["state"], "open");
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 92, "merged")]);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(worker_pr(&h)["state"], "merged");
    let reads = |h: &H| h.fake.calls().iter().filter(|c| *c == "t3_thread_read").count();
    let before = reads(&h);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(reads(&h), before);
}

fn by_label<'a>(items: &'a Value, label: &str) -> &'a Value {
    items.as_array().unwrap().iter().find(|t| t["label"] == label).unwrap_or_else(|| panic!("no {label} in {items}"))
}

#[tokio::test]
async fn the_state_carries_each_tickets_repo_project_and_title() {
    let mut h = H::new();
    let mut gadgets = project("p-gadgets", "/src/gadgets");
    gadgets["title"] = json!("Gadgets");
    gadgets["repositoryIdentity"] = json!({
        "canonicalKey": "github.com/acme/gadgets", "owner": "acme", "name": "gadgets",
        "locator": {"source": "git-remote", "remoteName": "origin", "remoteUrl": "https://github.com/acme/gadgets.git"},
    });
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), gadgets]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.fake.update(TICKET, json!({"projectId": "p-widgets", "title": "widgets#41: Fix the grader"}));
    h.fake.update(WORKER, json!({"projectId": "p-gadgets"}));
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, WORKER, "gadgets#7").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    h.wf(WORKER, "send", json!({"kind": "event", "body": "PR opened"})).await;
    h.app.wf.board_tick().await.unwrap();
    let st = snapshot(&h);
    let w = by_label(&st["tree"], "widgets#41");
    assert_eq!(w["repo"], "acme/widgets", "{w}");
    assert_eq!(w["project"], json!({"id": "p-widgets", "title": "p-widgets"}));
    assert_eq!(w["title"], "widgets#41: Fix the grader");
    let g = by_label(&st["tree"], "gadgets#7");
    assert_eq!(g["repo"], "acme/gadgets", "{g}");
    assert_eq!(g["project"], json!({"id": "p-gadgets", "title": "Gadgets"}));
    assert_eq!(st["cards"][0]["ticket"], TICKET);
    assert_eq!(st["cards"][0]["repo"], "acme/widgets");
    assert_eq!(st["cards"][0]["project"]["id"], "p-widgets");
    let f = by_label(&st["feed"], "gadgets#7");
    assert_eq!((&f["ticket"], &f["repo"]), (&json!(WORKER), &json!("acme/gadgets")), "{f}");
    assert_eq!((&f["ticketLabel"], &f["ticketTitle"]), (&json!("gadgets#7"), &json!(WORKER)), "{f}");
    h.reopen();
    assert_eq!(by_label(&snapshot(&h)["tree"], "gadgets#7")["project"]["id"], "p-gadgets");
    h.app.wf.board_tick().await.unwrap();
    let again = snapshot(&h);
    assert_eq!(by_label(&again["tree"], "gadgets#7")["repo"], "acme/gadgets");
    assert_eq!(by_label(&again["tree"], "widgets#41")["repo"], "acme/widgets");
    assert_eq!(by_label(&again["tree"], "widgets#41")["title"], "widgets#41: Fix the grader");
}

#[tokio::test]
async fn cards_and_feed_filter_by_a_context_or_projects_as_the_page_does() {
    let h = H::new();
    let mut gadgets = project("p-gadgets", "/src/gadgets");
    gadgets["title"] = json!("Gadgets");
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), gadgets]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.remotes.set("/src/gadgets", "git@github.com:acme/gadgets.git");
    h.fake.update(TICKET, json!({"projectId": "p-widgets"}));
    h.fake.update(WORKER, json!({"projectId": "p-gadgets"}));
    h.fake.set_prs(BOSS, vec![pull_request("Acme/Widgets", 90, "open")]);
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, WORKER, "gadgets#7").await;
    join_board(&h, BOSS, "widgets#90").await;
    for who in [TICKET, WORKER, BOSS] {
        h.wf(who, "send", json!({"kind": "gate", "body": GATE})).await;
        h.wf(who, "send", json!({"kind": "note", "body": format!("{who} is green")})).await;
    }
    h.app.wf.board_tick().await.unwrap();
    for (id, name, projects) in [
        ("c-ids", "Widget work", json!(["p-widgets"])),
        ("c-repo", "Old repo", json!(["ACME/Gadgets"])),
        ("c-title", "Old title", json!(["gadgets"])),
        ("c-none", "Waiting", json!([])),
    ] {
        let body =
            serde_json::from_value(json!({"name": name, "spec": {"projects": projects, "statuses": ["waiting"]}}));
        h.app.wf.put_context(id, body.unwrap()).unwrap();
    }
    let r = result(
        &h.exec(
            r#"async () => {
const cards = async (x) => (await wf.cards(x)).map((c) => c.label + " " + (c.project && c.project.id));
const feed = async (x) => (await wf.feed(x)).map((f) => f.label);
const err = async (f) => { try { await f(); return null; } catch (e) { return String(e.message || e); } };
return {
  all: await cards(),
  ids: await cards({ context: "c-ids" }),
  byName: await cards({ context: "widget WORK" }),
  repo: await cards({ context: "c-repo" }),
  title: await feed({ context: "c-title" }),
  none: (await wf.cards({ context: "c-none" })).length,
  picked: await feed({ projects: [" p-gadgets ", "p-gizmos"] }),
  limited: await feed({ projects: ["p-widgets"], limit: 1 }),
  empty: (await wf.feed({ projects: [] })).length,
  missing: await err(() => wf.cards({ context: "c-gone" })),
  both: await err(() => wf.feed({ context: "c-ids", projects: ["p-widgets"] })),
};
}"#,
        )
        .await,
    );
    let widgets = json!(["widgets#41 p-widgets", "widgets#90 null"]);
    assert_eq!(r["all"], json!(["widgets#41 p-widgets", "gadgets#7 p-gadgets", "widgets#90 null"]), "{r}");
    assert_eq!(r["ids"], widgets, "{r}");
    assert_eq!(r["byName"], widgets, "{r}");
    assert_eq!(r["repo"], json!(["gadgets#7 p-gadgets"]), "{r}");
    assert_eq!(r["title"], json!(["gadgets#7"]), "{r}");
    assert_eq!(r["none"], 3, "{r}");
    assert_eq!(r["picked"], json!(["gadgets#7"]), "{r}");
    assert_eq!(r["limited"], json!(["widgets#90"]), "{r}");
    assert_eq!(r["empty"], 3, "{r}");
    assert_eq!(r["missing"], "no saved context with the id or name \"c-gone\"", "{r}");
    assert_eq!(r["both"], "give a context or projects, not both", "{r}");
}

#[tokio::test]
async fn the_filter_learns_a_projects_repo_from_the_items_the_page_sees_first() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.fake.update(TICKET, json!({"projectId": "p-widgets"}));
    h.fake.update(WORKER, json!({"projectId": "p-widgets"}));
    h.fake.set_prs(TICKET, vec![pull_request("acme/old-widgets", 1, "merged")]);
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 2, "open")]);
    h.fake.set_prs(BOSS, vec![pull_request("acme/widgets", 3, "open")]);
    join_board(&h, TICKET, "old-widgets#1").await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    join_board(&h, WORKER, "widgets#2").await;
    join_board(&h, BOSS, "widgets#3").await;
    h.wf(BOSS, "send", json!({"kind": "gate", "body": GATE})).await;
    h.app.wf.board_tick().await.unwrap();
    let r = result(&h.exec("async () => (await wf.cards({ projects: ['p-widgets'] })).map((c) => c.label)").await);
    assert_eq!(r, json!(["widgets#3"]));
}

#[tokio::test]
async fn a_ticket_joined_before_projects_were_stored_gets_its_project_back() {
    let mut h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().project, None);
    h.fake.update(TICKET, json!({"projectId": "p-widgets"}));
    h.reopen();
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().project.as_deref(), Some("p-widgets"));
    let st = snapshot(&h);
    let t = by_label(&st["tree"], "widgets#41");
    assert_eq!((&t["repo"], &t["project"]["id"]), (&json!("acme/widgets"), &json!("p-widgets")), "{t}");
}

#[tokio::test]
async fn a_project_whose_repo_was_unknown_is_looked_up_again_later() {
    let h = H::new();
    h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    h.fake.update(TICKET, json!({"projectId": "p-widgets"}));
    join_board(&h, TICKET, "widgets#41").await;
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(by_label(&snapshot(&h)["tree"], "widgets#41")["repo"], Value::Null);
    h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    h.clock.advance_minutes(10);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(by_label(&snapshot(&h)["tree"], "widgets#41")["repo"], Value::Null);
    h.clock.advance_minutes(25);
    h.app.wf.board_tick().await.unwrap();
    assert_eq!(by_label(&snapshot(&h)["tree"], "widgets#41")["repo"], "acme/widgets");
}

#[tokio::test]
async fn a_gate_with_options_shows_exactly_those_buttons() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let opts = json!(["merge", " hold for review ", "close it"]);
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE, "options": opts})).await;
    assert_eq!(r["delivery"], "board");
    assert_eq!(r["options"], json!(["merge", "hold for review", "close it"]));
    assert!(r.get("warning").is_none(), "{r}");
    assert_eq!(cards(&h)[0]["options"], r["options"]);
}

#[tokio::test]
async fn a_board_send_reports_the_parsed_buttons() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    assert_eq!(r["options"], json!(["merge", "merge and deploy"]));
    assert!(r.get("warning").is_none(), "{r}");
    let r = h.wf(TICKET, "send", json!({"kind": "blocker", "ask": "Need an AWS SSO login"})).await;
    assert_eq!(r["options"], json!([]));
    assert!(r.get("warning").is_none(), "a blocker needs no buttons: {r}");
}

#[tokio::test]
async fn a_gate_with_no_buttons_comes_back_with_a_warning() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let body = "**ACTION NEEDED:** merge 'feat/x' or hold it, here: https://github.com/o/widgets/pull/81";
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": body})).await;
    assert_eq!(r["options"], json!([]));
    let w = r["warning"].as_str().unwrap();
    assert!(w.contains("options") && w.contains("reply"), "{w}");
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE, "options": []})).await;
    assert_eq!(r["options"], json!([]));
    assert!(r["warning"].is_string(), "{r}");
    assert_eq!(cards(&h)[0]["options"], json!([]));
}

#[tokio::test]
async fn a_long_option_is_sent_with_a_warning_naming_it() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let long = "make the task files an input instead";
    let r =
        h.wf(TICKET, "send", json!({"kind": "gate", "gate": "plan", "body": GATE, "options": ["approve", long]})).await;
    assert_eq!(r["delivery"], "board", "{r}");
    assert_eq!(r["options"], json!(["approve", long]));
    assert_eq!(cards(&h)[0]["options"], r["options"]);
    let w = r["warning"].as_str().unwrap();
    assert!(w.contains(&format!("\"{long}\"")) && w.contains("24") && w.contains("<consequence>"), "{w}");
    assert!(!w.contains("\"approve\""), "{w}");

    let body = "**ACTION NEEDED:** reply \"ok\" or \"rebuild the whole index from scratch first\", here: https://github.com/o/widgets/pull/81";
    let r = h.wf(TICKET, "send", json!({"kind": "blocker", "body": body})).await;
    let w = r["warning"].as_str().unwrap();
    assert!(w.contains("\"rebuild the whole index from scratch first\"") && !w.contains("\"ok\""), "{w}");

    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE, "options": ["approve", "x".repeat(24)]})).await;
    assert!(r.get("warning").is_none(), "24 characters is short enough: {r}");
}

#[tokio::test]
async fn delivery_answers_carry_no_long_option_warning() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let chain = json!(["merge, deploy, verify and publish", "merge and deploy", "merge"]);
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE, "options": chain})).await;
    assert_eq!(r["options"], chain);
    assert!(r.get("warning").is_none(), "{r}");
    let later = json!(["deploy, verify and publish", "skip verify-production-build"]);
    let r =
        h.wf(TICKET, "send", json!({"kind": "gate", "gate": "delivery:deploy", "body": GATE, "options": later})).await;
    assert!(r.get("warning").is_none(), "{r}");
    let free = "hold until the downstream checks pass";
    let r = h
        .wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE, "options": [chain[0].clone(), free]}))
        .await;
    let w = r["warning"].as_str().unwrap();
    assert!(w.contains(&format!("\"{free}\"")) && !w.contains("publish"), "a free-form merge answer still warns: {w}");
    let chained = "skip deploy and notify-operations";
    let r = h
        .wf(TICKET, "send", json!({"kind": "gate", "gate": "delivery:deploy", "body": GATE, "options": [chained]}))
        .await;
    assert!(r["warning"].as_str().unwrap().contains(chained), "skip takes one stage id: {r}");
}

#[tokio::test]
async fn bad_options_are_rejected_and_nothing_is_sent() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let long = "x".repeat(61);
    let e = h
        .wf_err(
            TICKET,
            "send",
            json!({"kind": "gate", "body": GATE, "options": ["merge", "", long, "two\nlines", "MERGE"]}),
        )
        .await;
    for want in ["options[1]", "empty", "options[2]", "60", "options[3]", "line", "options[4]", "repeats"] {
        assert!(e.contains(want), "{want:?} missing from {e}");
    }
    assert!(!e.contains("options[0]"), "{e}");
    let nine: Vec<String> = (1..=9).map(|n| format!("option {n}")).collect();
    let e = h.wf_err(TICKET, "send", json!({"kind": "gate", "body": GATE, "options": nine})).await;
    assert!(e.contains("at most 8"), "{e}");
    let e = h
        .wf_err(TICKET, "send", json!({"kind": "gate", "body": GATE, "options": ["\u{c9}t\u{e9}", "\u{e9}T\u{c9}"]}))
        .await;
    assert!(e.contains("options[1]") && e.contains("repeats"), "{e}");
    let e = h.wf_err(TICKET, "send", json!({"kind": "note", "body": "hi", "options": ["ok"]})).await;
    assert!(e.contains("gate, blocker, report"), "{e}");
    assert!(cards(&h).is_empty());
    assert!(h.wf(TICKET, "feed", json!({})).await.as_array().unwrap().is_empty());
}

fn context_names(v: &Value) -> Vec<Value> {
    v["contexts"].as_array().unwrap().iter().map(|c| c["name"].clone()).collect()
}

#[tokio::test]
async fn contexts_are_created_renamed_edited_and_deleted_and_survive_a_restart() {
    use reqwest::Method;
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let spec = json!({"projects": ["p-widgets", " p-gadgets ", "P-Widgets", "p-widgets"], "statuses": ["done", "waiting"], "kinds": [], "q": "  grader "});
    let (code, made) = s.context(Method::PUT, "c1", json!({"name": " Widgets ", "spec": spec}), Some(&csrf)).await;
    assert_eq!(code, 201, "{made}");
    let made = &made["context"];
    assert_eq!((&made["id"], &made["name"]), (&json!("c1"), &json!("Widgets")));
    assert_eq!(
        made["spec"],
        json!({"projects": ["P-Widgets", "p-gadgets", "p-widgets"], "statuses": ["waiting", "done"], "kinds": [], "q": "grader"})
    );
    assert_eq!((&made["createdAt"], &made["updatedAt"]), (&json!(T0), &json!(T0)));
    s.h.clock.advance_minutes(5);
    let (code, renamed) = s.context(Method::PUT, "c1", json!({"name": "Widget work"}), Some(&csrf)).await;
    assert_eq!(code, 200, "{renamed}");
    assert_eq!(renamed["context"]["name"], "Widget work");
    assert_eq!(renamed["context"]["spec"], made["spec"]);
    assert_eq!((&renamed["context"]["createdAt"], &renamed["context"]["updatedAt"]), (&json!(T0), &json!(at(5))));
    let (code, edited) = s.context(Method::PUT, "c1", json!({"spec": {"kinds": ["gate"]}}), Some(&csrf)).await;
    assert_eq!(code, 200, "{edited}");
    assert_eq!(edited["context"]["name"], "Widget work");
    assert_eq!(edited["context"]["spec"], json!({"projects": [], "statuses": [], "kinds": ["gate"]}));
    assert_eq!(s.context(Method::PUT, "c2", json!({"name": "AI research", "spec": {}}), Some(&csrf)).await.0, 201);
    assert_eq!(context_names(&s.get("/api/contexts").await), [json!("AI research"), json!("Widget work")]);

    let s = s.restart().await;
    let listed = s.get("/api/contexts").await;
    assert_eq!(context_names(&listed), [json!("AI research"), json!("Widget work")]);
    assert_eq!(listed["contexts"][1], edited["context"]);
    assert_eq!(context_names(&s.get("/api/state").await), [json!("AI research"), json!("Widget work")]);
    let csrf = s.csrf();
    let (code, gone) = s.context(Method::DELETE, "c1", json!({}), Some(&csrf)).await;
    assert_eq!((code, &gone["deleted"]), (200, &json!("c1")), "{gone}");
    assert!(gone["rev"].is_u64(), "{gone}");
    let (code, again) = s.context(Method::DELETE, "c1", json!({}), Some(&csrf)).await;
    assert_eq!((code, &again["error"]), (404, &json!("no context \"c1\"")));

    let s = s.restart().await;
    assert_eq!(context_names(&s.get("/api/contexts").await), [json!("AI research")]);
}

#[tokio::test]
async fn context_routes_check_the_token_the_origin_and_the_input() {
    use reqwest::Method;
    let s = start(H::new()).await;
    let csrf = s.csrf();
    let ok = json!({"name": "Widgets", "spec": {}});
    assert_eq!(s.context(Method::PUT, "c1", ok.clone(), None).await.0, 403);
    assert_eq!(s.context(Method::PUT, "c1", ok.clone(), Some("nope")).await.0, 403);
    let foreign = s
        .http
        .put(format!("{}/api/contexts/c1", s.base))
        .json(&ok)
        .header("X-Inspan-CSRF", &csrf)
        .header("Origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);
    let r =
        s.http.get(format!("{}/api/contexts", s.base)).header("Origin", "https://evil.example").send().await.unwrap();
    assert_eq!(r.status(), 403);
    let long = "x".repeat(61);
    let bad = [
        ("c 1", ok.clone(), "context ids are 1 to 64"),
        ("c1", json!({"name": "  ", "spec": {}}), "a context needs a name"),
        ("c1", json!({"name": "All", "spec": {}}), "\"All\" is the built-in context"),
        ("c1", json!({"name": long, "spec": {}}), "at most 60 characters"),
        ("c1", json!({"name": "W", "spec": {"statuses": ["stuck"]}}), "unknown status \"stuck\""),
        ("c1", json!({"name": "W", "spec": {"kinds": ["note"]}}), "unknown card kind \"note\""),
        ("c1", json!({"name": "W", "spec": {"projects": [""]}}), "each project is one line"),
        ("c1", json!({"name": "W", "spec": {"project": ["a/b"]}}), "unknown field `project`"),
    ];
    for (id, body, want) in bad {
        let (code, r) = s.context(Method::PUT, id, body.clone(), Some(&csrf)).await;
        assert_eq!(code, 400, "{body}: {r}");
        assert!(r["error"].as_str().unwrap().contains(want), "{body}: {r}");
    }
    let gone = json!("no context \"c1\"; give a name and a spec to create one");
    let (code, r) = s.context(Method::PUT, "c1", json!({"name": "W"}), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (404, &gone));
    let (code, r) = s.context(Method::PUT, "c1", json!({"spec": {}}), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (404, &gone));
    let (code, r) = s.context(Method::PUT, "c1", json!({}), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("give a name, a spec or both")));
    assert_eq!(s.context(Method::PUT, "c1", ok.clone(), Some(&csrf)).await.0, 201);
    let (code, r) = s.context(Method::PUT, "c2", json!({"name": "WIDGETS", "spec": {}}), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (409, &json!("a context named \"Widgets\" exists")));
    assert_eq!(s.context(Method::DELETE, "c1", json!({}), None).await.0, 403);
    assert_eq!(s.context(Method::DELETE, "c9", json!({}), Some(&csrf)).await.0, 404);
    assert_eq!(context_names(&s.get("/api/contexts").await), [json!("Widgets")]);
    for n in 2..=inspan::contexts::MAX_CONTEXTS {
        let body = serde_json::from_value(json!({"name": format!("n{n}"), "spec": {}})).unwrap();
        s.h.app.wf.put_context(&format!("c{n}"), body).unwrap();
    }
    let (code, r) = s.context(Method::PUT, "c999", json!({"name": "One more", "spec": {}}), Some(&csrf)).await;
    assert_eq!((code, &r["error"]), (400, &json!("the board keeps at most 100 contexts")));
    assert_eq!(s.context(Method::PUT, "c1", json!({"name": "Renamed", "spec": {}}), Some(&csrf)).await.0, 200);
}

#[tokio::test]
async fn context_names_that_match_under_full_case_folding_are_taken() {
    use reqwest::Method;
    let s = start(H::new()).await;
    let csrf = s.csrf();
    for (id, name) in [("c1", "Σ"), ("c2", "Straße")] {
        assert_eq!(s.context(Method::PUT, id, json!({"name": name, "spec": {}}), Some(&csrf)).await.0, 201);
    }
    for (id, name, taken) in
        [("c3", "ς", "Σ"), ("c3", "σ", "Σ"), ("c3", "STRASSE", "Straße"), ("c1", "strasse", "Straße")]
    {
        let (code, r) = s.context(Method::PUT, id, json!({"name": name, "spec": {}}), Some(&csrf)).await;
        assert_eq!((code, &r["error"]), (409, &json!(format!("a context named {taken:?} exists"))), "{name}");
    }
    assert_eq!(s.context(Method::PUT, "c1", json!({"name": "ς"}), Some(&csrf)).await.0, 200);
    assert_eq!(context_names(&s.get("/api/contexts").await), [json!("Straße"), json!("ς")]);
}

pub(crate) async fn next_state(r: &mut reqwest::Response, buf: &mut Vec<u8>) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        while let Some(end) = buf.windows(2).position(|w| w == b"\n\n") {
            let raw: Vec<u8> = buf.drain(..end + 2).collect();
            let event = String::from_utf8(raw).unwrap();
            if event.lines().any(|l| l == "event: state") {
                let data: String = event.lines().filter_map(|l| l.strip_prefix("data: ")).collect();
                return serde_json::from_str(&data).unwrap();
            }
        }
        let chunk =
            tokio::time::timeout_at(deadline, r.chunk()).await.expect("a state event in time").unwrap().unwrap();
        buf.extend_from_slice(&chunk);
    }
}

#[tokio::test]
async fn a_saved_context_reaches_every_open_board() {
    let s = start(H::new()).await;
    let mut r = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    assert_eq!(next_state(&mut r, &mut buf).await["contexts"], json!([]));
    let body = json!({"name": "Widgets", "spec": {"projects": ["p-widgets"]}});
    assert_eq!(s.context(reqwest::Method::PUT, "c1", body, Some(&s.csrf())).await.0, 201);
    let st = next_state(&mut r, &mut buf).await;
    assert_eq!(context_names(&st), [json!("Widgets")], "{st}");
    assert_eq!(st["contexts"][0]["spec"]["projects"], json!(["p-widgets"]), "{st}");
}

#[tokio::test]
async fn every_state_carries_a_revision_that_each_context_write_reaches() {
    let s = start(H::new()).await;
    let mut r = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    let first = next_state(&mut r, &mut buf).await["rev"].as_u64().unwrap();
    let body = json!({"name": "Widgets", "spec": {"projects": ["p-widgets"]}});
    let (_, made) = s.context(reqwest::Method::PUT, "c1", body, Some(&s.csrf())).await;
    let wrote = made["rev"].as_u64().unwrap();
    assert!(wrote > first, "{made}");
    let pushed = next_state(&mut r, &mut buf).await;
    assert!(pushed["rev"].as_u64().unwrap() >= wrote, "{pushed}");
    assert_eq!(context_names(&pushed), [json!("Widgets")], "{pushed}");
    let (_, gone) = s.context(reqwest::Method::DELETE, "c1", json!({}), Some(&s.csrf())).await;
    let deleted = gone["rev"].as_u64().unwrap();
    assert!(deleted > wrote, "{gone}");
    let st = s.get("/api/state").await;
    assert!(st["rev"].as_u64().unwrap() >= deleted, "{st}");
    assert_eq!(st["contexts"], json!([]), "{st}");
    drop(r);
    s.h.clock.advance_minutes(1);
    let s = s.restart().await;
    let after = s.get("/api/state").await["rev"].as_u64().unwrap();
    assert!(after > deleted, "a restarted service keeps counting up: {after} after {deleted}");
}

#[tokio::test]
async fn the_state_carries_iso_times_for_relative_ages() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "note", "body": "tests green"})).await;
    let st = snapshot(&h);
    let t = by_label(&st["tree"], "widgets#41");
    assert!(t["upAt"].as_str().is_some_and(|s| s.ends_with('Z') && s.contains('T')), "{t}");
}

#[tokio::test]
async fn a_dismissed_gate_is_marked_on_the_ticket_last_message() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    let last = |h: &H| by_label(&snapshot(h)["tree"], "widgets#41")["last"].clone();
    assert!(last(&h).get("dismissed").is_none(), "{}", last(&h));
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.dismiss(&id).await.unwrap();
    assert_eq!(last(&h)["dismissed"], true, "{}", last(&h));
}

#[tokio::test]
async fn the_event_stream_pushes_an_issue_as_soon_as_a_thread_reports_it() {
    let s = start(H::new()).await;
    let mut r = s.http.get(format!("{}/api/events", s.base)).send().await.unwrap();
    let mut buf = Vec::new();
    assert_eq!(next_state(&mut r, &mut buf).await["newIssues"], json!([]));
    result(&s.h.exec_as(WORKER, "async () => wf.issue({ url: 'Acme/widgets#43', title: 'Fix the grader' })").await);
    let st = next_state(&mut r, &mut buf).await;
    assert_eq!(st["newIssues"][0]["label"], "widgets#43", "{st}");
    assert_eq!(st["counts"]["newIssues"], 1, "{st}");
}

pub(crate) fn install_skills(home: &std::path::Path, release: &str) {
    use inspan::skills::{self, Bundle, Mode, Options, Paths};
    let emb = Bundle::embedded();
    let files: Vec<(String, Vec<u8>)> =
        emb.expected().keys().map(|p| (p.clone(), emb.raw(p).unwrap().to_vec())).collect();
    let opts = Options { mode: Mode::Install, force: false, take_over: false };
    skills::sync(&Paths::under(home, None), &Bundle::new(release, files), opts).unwrap();
}

pub(crate) fn setup_done(home: &std::path::Path) {
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    let cfg = inspan::platform::config_dir_under(home, None).join("workflow.json");
    let steps: Vec<String> = inspan::steps::catalog(&inspan::skills::Bundle::embedded())
        .unwrap()
        .into_iter()
        .filter(|s| s.kind == inspan::steps::Kind::Interview)
        .map(|s| s.id)
        .collect();
    std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    std::fs::write(cfg, json!({"version": 1, "passes": ["pr"], "steps": steps}).to_string()).unwrap();
}

#[test]
fn doctor_names_the_restart_when_the_service_is_older_than_the_skills() {
    use inspan::{doctor, drift::Home, skills::Bundle};
    let restart = inspan::platform::SERVICE.restart;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    install_skills(home, env!("CARGO_PKG_VERSION"));
    setup_done(home);
    inspan::steps::apply(&inspan::steps::Env::under(home, None), &Bundle::embedded()).unwrap();
    let f = doctor::skills(&Home::under(home), &Bundle::embedded(), Some("0.0.1"));
    let want = format!(
        "service: runs inspan 0.0.1, but the workflow skills are at {v}; restart the service to load {v}: {restart}",
        v = env!("CARGO_PKG_VERSION")
    );
    assert_eq!(f.problems, [want], "{:?}", f.problems);
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    let f = doctor::skills(&Home::under(home), &Bundle::embedded(), Some(env!("CARGO_PKG_VERSION")));
    assert!(f.problems.is_empty() && f.warnings.is_empty(), "{:?} {:?}", f.problems, f.warnings);
    let emb = Bundle::embedded();
    let old = Bundle::new("0.0.1", emb.expected().keys().map(|p| (p.clone(), emb.raw(p).unwrap().to_vec())));
    let f = doctor::skills(&Home::under(home), &old, Some("0.0.1"));
    assert_eq!(f.problems.len(), 1, "one finding, not a second skills line: {:?}", f.problems);
    assert!(f.problems[0].ends_with(restart) && !f.problems[0].contains("skills update"), "{:?}", f.problems);
    let f = doctor::skills(&Home::under(home), &old, Some(env!("CARGO_PKG_VERSION")));
    assert!(f.problems.is_empty(), "an older CLI does not blame a current service: {:?}", f.problems);
    assert_eq!(f.warnings.len(), 1, "{:?}", f.warnings);
    assert!(
        f.warnings[0].contains("newer than this inspan 0.0.1") && !f.warnings[0].contains(restart),
        "{:?}",
        f.warnings
    );
}

pub(crate) fn write_workflow_config(h: &H, cfg: Value) {
    let p = inspan::platform::config_dir_under(&h.dir.path().join("home"), None).join("workflow.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, cfg.to_string()).unwrap();
}

fn codex_provider(id: &str, models: &[&str]) -> Value {
    let mut p = inspan::fake::provider(id, "codex", models);
    for m in p["models"].as_array_mut().unwrap() {
        m["options"] = json!([{"id": "reasoningEffort", "values": ["low", "medium", "high", "xhigh"]}]);
    }
    p
}

#[tokio::test]
async fn board_launch_resolves_user_config_repo_agents_md_and_precedence() {
    use inspan::fake::provider;

    let s = start(H::new()).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5", "claude-catalog-only"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5", "claude-catalog-only"]),
        codex_provider("codex", &["gpt-6.2-sol"]),
    ]);

    // 1. User config sets instance, model and effort (even though claudeAgent is listed first).
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "medium"}}}),
    );
    let r = s.post("/api/launch", json!({"issues": ["acme/widgets#1"]}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    let res = &body["results"][0];
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["instanceId"], "claude-2");
    assert_eq!(res["model"], "claude-opus-5-5");
    assert_eq!(res["effort"], "medium");
    assert_eq!(res["modelSource"], "user");
    assert_eq!(
        s.h.fake.launched()[0]["modelSelection"],
        json!({"instanceId": "claude-2", "model": "claude-opus-5-5", "options": [{"id": "effort", "value": "medium"}]})
    );

    // 2. Repo AGENTS.md overrides effort while keeping user's provider for the same model.
    std::fs::write(repo.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: claude-opus-5-5, low effort\n")
        .unwrap();
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2' })").await);
    assert_eq!(res["instanceId"], "claude-2");
    assert_eq!(res["model"], "claude-opus-5-5");
    assert_eq!(res["effort"], "low");
    assert_eq!(res["modelSource"], "AGENTS.md");
    assert_eq!(
        s.h.fake.launched()[1]["modelSelection"],
        json!({"instanceId": "claude-2", "model": "claude-opus-5-5", "options": [{"id": "effort", "value": "low"}]})
    );

    // 3. Repo AGENTS.md switches to a Codex model (no restart needed).
    std::fs::write(repo.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: gpt-6.2-sol, xhigh effort\n").unwrap();
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3' })").await);
    assert_eq!(res["instanceId"], "codex");
    assert_eq!(res["model"], "gpt-6.2-sol");
    assert_eq!(res["effort"], "xhigh");
    assert_eq!(res["modelSource"], "AGENTS.md");
    assert_eq!(
        s.h.fake.launched()[2]["modelSelection"],
        json!({"instanceId": "codex", "model": "gpt-6.2-sol", "options": [{"id": "reasoningEffort", "value": "xhigh"}]})
    );

    // 4. Repo .t3-workflow.json overrides AGENTS.md.
    std::fs::write(
        repo.join(".t3-workflow.json"),
        json!({"models": {"ticket": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"}}})
            .to_string(),
    )
    .unwrap();
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#4' })").await);
    assert_eq!(res["instanceId"], "claude-2");
    assert_eq!(res["model"], "claude-opus-5-5");
    assert_eq!(res["effort"], "high");
    assert_eq!(res["modelSource"], ".t3-workflow.json");

    // 5. Launch arg overrides .t3-workflow.json (both model+effort and effort-only).
    let res = result(
        &s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#5', model: 'gpt-6.2-sol', effort: 'medium' })")
            .await,
    );
    assert_eq!(res["instanceId"], "codex");
    assert_eq!(res["model"], "gpt-6.2-sol");
    assert_eq!(res["effort"], "medium");
    assert_eq!(res["modelSource"], "argument");

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#6', effort: 'low' })").await);
    assert_eq!(res["instanceId"], "claude-2");
    assert_eq!(res["model"], "claude-opus-5-5");
    assert_eq!(res["effort"], "low");
    assert_eq!(res["modelSource"], "argument");

    // 6. Catalog-only model beyond T3's short list resolves via orchestrator_capabilities search.
    s.h.fake.set_short_list(1);
    std::fs::write(
        repo.join(".t3-workflow.json"),
        json!({"models": {"ticket": {"provider": "claude-2", "model": "claude-catalog-only", "effort": "high"}}})
            .to_string(),
    )
    .unwrap();
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#7' })").await);
    assert_eq!(res["instanceId"], "claude-2");
    assert_eq!(res["model"], "claude-catalog-only");
    assert_eq!(res["effort"], "high");
    assert_eq!(res["modelSource"], ".t3-workflow.json");
}

pub(crate) fn git_origin(repo: &std::path::Path, url: &str) -> bool {
    let git = |args: &[&str]| {
        inspan::platform::git().arg("-C").arg(repo).args(args).output().is_ok_and(|o| o.status.success())
    };
    std::fs::create_dir_all(repo).unwrap();
    git(&["init", "-q"]) && git(&["remote", "add", "origin", url])
}

async fn launch_in(h: &H, issue: &str, project: &str, extra: &str) -> inspan::app::ToolOutput {
    h.exec(&format!("async () => wf.launchTicket({{ issue: '{issue}', project: '{project}'{extra} }})")).await
}

#[tokio::test]
async fn board_launch_takes_a_project_ticket_override_over_the_repo_and_keeps_it_across_restart() {
    use inspan::fake::provider;

    let mut h = H::new();
    let widgets = h.dir.path().join("widgets");
    let second = h.dir.path().join("widgets-second");
    let loose = h.dir.path().join("loose");
    std::fs::create_dir_all(&loose).unwrap();
    let url = "git@github.com:acme/widgets.git";
    if !git_origin(&widgets, url) || !git_origin(&second, url) {
        return;
    }
    for root in [&widgets, &second] {
        h.remotes.set(&root.to_string_lossy(), url);
    }
    h.fake.set_projects(vec![
        project("p-widgets", &widgets.to_string_lossy()),
        project("p-second", &second.to_string_lossy()),
        project("p-loose", &loose.to_string_lossy()),
        {
            let mut p = project("p-rootless", "");
            p["workspaceRoot"] = Value::Null;
            p
        },
    ]);
    h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
    ]);
    std::fs::write(
        widgets.join(".inspan.json"),
        json!({"models": {"ticket": {"provider": "claudeAgent", "model": "claude-opus-5-5"}}}).to_string(),
    )
    .unwrap();
    write_workflow_config(
        &h,
        json!({
            "repos": {"acme/widgets": {"models": {"ticket": {"provider": "claude-2", "model": "claude-opus-5-5"}}}},
            "projects": {
                "p-second": {"models": {"ticket": {"provider": "claudeAgent", "model": "claude-haiku-5-5"}}},
                "p-loose": {"models": {"ticket": {"provider": "claude-2", "model": "claude-haiku-5-5"}}},
                "p-rootless": {"models": {"ticket": {"provider": "claudeAgent", "model": "claude-haiku-5-5"}}}
            }
        }),
    );

    let res = result(&launch_in(&h, "acme/widgets#1", "p-widgets", "").await);
    assert_eq!(
        (res["instanceId"].as_str(), res["model"].as_str(), res["modelSource"].as_str()),
        (Some("claude-2"), Some("claude-opus-5-5"), Some("user repo override")),
        "the project with no entry of its own keeps the repo override: {res}"
    );
    let res = result(&launch_in(&h, "acme/widgets#2", "p-second", "").await);
    assert_eq!(
        (res["instanceId"].as_str(), res["model"].as_str(), res["modelSource"].as_str()),
        (Some("claudeAgent"), Some("claude-haiku-5-5"), Some("user project override")),
        "a project sharing the origin takes its own entry: {res}"
    );
    let res = result(&launch_in(&h, "acme/loose#1", "p-loose", "").await);
    assert_eq!(
        (res["instanceId"].as_str(), res["model"].as_str(), res["modelSource"].as_str()),
        (Some("claude-2"), Some("claude-haiku-5-5"), Some("user project override")),
        "a project with no origin still takes its entry: {res}"
    );
    let res = result(&launch_in(&h, "acme/rootless#1", "p-rootless", "").await);
    assert_eq!(
        (res["instanceId"].as_str(), res["model"].as_str(), res["modelSource"].as_str()),
        (Some("claudeAgent"), Some("claude-haiku-5-5"), Some("user project override")),
        "a project with no workspace root still takes its entry: {res}"
    );
    let res = result(&launch_in(&h, "acme/widgets#3", "p-second", ", model: 'claude-opus-5-5'").await);
    assert_eq!((res["model"].as_str(), res["modelSource"].as_str()), (Some("claude-opus-5-5"), Some("argument")));

    h.reopen();
    let res = result(&launch_in(&h, "acme/widgets#4", "p-second", "").await);
    assert_eq!(
        (res["model"].as_str(), res["modelSource"].as_str()),
        (Some("claude-haiku-5-5"), Some("user project override")),
        "the override is read from the user config after a restart: {res}"
    );

    write_workflow_config(
        &h,
        json!({
            "repos": {"acme/widgets": {"models": {"ticket": {"provider": "claude-2", "model": "claude-opus-5-5"}}}},
            "projects": {"p-second": {"models": {"ticket": {"provider": "claude-2", "model": "claude-missing"}}}}
        }),
    );
    let out = launch_in(&h, "acme/widgets#5", "p-second", "").await;
    assert!(err_text(&out).contains("claude-missing"), "{}", out.text);
    let res = result(&launch_in(&h, "acme/widgets#6", "p-widgets", "").await);
    assert_eq!(res["modelSource"], "user repo override", "another project's bad model changes nothing here: {res}");
}

#[tokio::test]
async fn legacy_board_ticket_keys_sit_below_user_slot_and_above_default() {
    use inspan::fake::provider;

    let cfg = Config::from_value(json!({
        "board": {"instanceId": "claude-2", "ticketModel": "claude-haiku-5-5", "ticketEffort": "low"}
    }))
    .unwrap();
    let h = H::build(Vec::new(), cfg);
    let repo = h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
    ]);

    // With no slot set, legacy board.* keys apply.
    let res = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await);
    assert_eq!(res["instanceId"], "claude-2");
    assert_eq!(res["model"], "claude-haiku-5-5");
    assert_eq!(res["effort"], "low");
    assert_eq!(res["modelSource"], "board");

    // Once user config sets models.ticket, it outranks legacy board.* keys.
    write_workflow_config(
        &h,
        json!({"models": {"ticket": {"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}}}),
    );
    let res = result(&h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2' })").await);
    assert_eq!(res["instanceId"], "claudeAgent");
    assert_eq!(res["model"], "claude-opus-5-5");
    assert_eq!(res["effort"], "high");
    assert_eq!(res["modelSource"], "user");
}

#[tokio::test]
async fn board_launch_picks_through_slot_pool_from_user_config_and_agents_md() {
    use inspan::fake::provider;

    let cfg = Config::from_value(json!({
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "claude-a"}, {"instanceId": "claude-b"}]
            },
            "frontier": {
                "mixed": true,
                "strategy": "priority",
                "members": [{"instanceId": "codex-a", "model": "gpt-6.2-sol", "effort": "xhigh"}]
            }
        }
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        provider("claude-a", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-b", "claudeAgent", &["claude-opus-5-5"]),
        codex_provider("codex-a", &["gpt-6.2-sol"]),
    ]);

    // User config pool picks via wf.pick and records the pick on the feed.
    write_workflow_config(&s.h, json!({"models": {"ticket": {"pool": "opus"}}}));
    let r = s.post("/api/launch", json!({"issues": ["acme/widgets#1", "acme/widgets#2"]}), Some(&s.csrf()), None).await;
    let body: Value = r.json().await.unwrap();
    let r1 = &body["results"][0];
    let r2 = &body["results"][1];
    assert_eq!(r1["ok"], true, "{r1}");
    assert_eq!(r1["pool"], "opus");
    assert_eq!(r1["model"], "claude-opus-5-5");
    assert_eq!(r1["effort"], "high");
    assert_eq!(r1["modelSource"], "user");
    assert!(r1["reason"].as_str().is_some_and(|s| s.contains("claude-opus-5-5")), "{r1}");
    assert_ne!(r1["instanceId"], r2["instanceId"], "weighted 1:1 alternates pool members");
    assert!(s.h.app.wf.feed(10).unwrap().iter().any(|f| f["instanceId"] == r1["instanceId"]));

    // Matching effort arg over a non-mixed pool still picks through the pool.
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#4', effort: 'high' })").await);
    assert_eq!(res["pool"], "opus");
    assert_eq!(res["modelSource"], "argument");
    assert!(res["reason"].is_string(), "{res}");

    // Repo AGENTS.md pool overrides user config pool (and an invalid Worker model line does not block tickets).
    std::fs::write(repo.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: pool `frontier`\n- Worker model: \n")
        .unwrap();
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3' })").await);
    assert_eq!(res["instanceId"], "codex-a");
    assert_eq!(res["model"], "gpt-6.2-sol");
    assert_eq!(res["effort"], "xhigh");
    assert_eq!(res["pool"], "frontier");
    assert_eq!(res["modelSource"], "AGENTS.md");
    assert_eq!(
        s.h.fake.launched()[3]["modelSelection"],
        json!({"instanceId": "codex-a", "model": "gpt-6.2-sol", "options": [{"id": "reasoningEffort", "value": "xhigh"}]})
    );
}

#[tokio::test]
async fn board_launch_fails_with_error_card_on_invalid_slot_choices_never_falling_back() {
    use inspan::fake::{disabled_provider, provider};

    let s = start(H::new()).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        disabled_provider("claude-off", "claudeAgent"),
    ]);

    let expect_error_card = |res: &Value, needle: &str| {
        assert_eq!(res["ok"], false, "{res}");
        assert!(res["card"].is_string(), "{res}");
        assert!(res["error"].as_str().is_some_and(|e| e.contains(needle)), "expected {needle:?} in {res}");
    };

    // 1. Instance gone.
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": {"provider": "claude-gone", "model": "claude-opus-5-5", "effort": "high"}}}),
    );
    let body: Value =
        s.post("/api/launch", json!({"issues": ["acme/widgets#1"]}), Some(&s.csrf()), None).await.json().await.unwrap();
    expect_error_card(&body["results"][0], "claude-gone");

    // 2. Instance disabled.
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": {"provider": "claude-off", "model": "claude-opus-5-5", "effort": "high"}}}),
    );
    let body: Value =
        s.post("/api/launch", json!({"issues": ["acme/widgets#2"]}), Some(&s.csrf()), None).await.json().await.unwrap();
    expect_error_card(&body["results"][0], "claude-off");

    // 3. Model not listed (via AGENTS.md).
    std::fs::write(repo.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: claude-missing, high effort\n")
        .unwrap();
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3' })").await;
    assert!(err_text(&out).contains("claude-missing"), "{}", out.text);

    // 4. Effort not offered.
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": {"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}}}),
    );
    std::fs::write(repo.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: claude-opus-5-5, max effort\n")
        .unwrap();
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#4' })").await;
    assert!(err_text(&out).contains("effort max is not offered"), "{}", out.text);

    // 5. Unknown pool.
    std::fs::write(repo.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: pool `ghost`\n").unwrap();
    let body: Value =
        s.post("/api/launch", json!({"issues": ["acme/widgets#5"]}), Some(&s.csrf()), None).await.json().await.unwrap();
    expect_error_card(&body["results"][0], "no pool \"ghost\"");

    // 6. Broken user workflow config never falls back silently to default.
    std::fs::remove_file(repo.join("AGENTS.md")).unwrap();
    std::fs::write(
        inspan::platform::config_dir_under(&s.h.dir.path().join("home"), None).join("workflow.json"),
        "{broken json",
    )
    .unwrap();
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#6' })").await;
    assert!(err_text(&out).contains("workflow config problem"), "{}", out.text);

    // 7. No config and T3 offers no Claude -> fails with error card instead of sending claudeAgent.
    std::fs::remove_file(inspan::platform::config_dir_under(&s.h.dir.path().join("home"), None).join("workflow.json"))
        .unwrap();
    s.h.fake.set_providers(vec![codex_provider("codex", &["gpt-6.2-sol"])]);
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#7' })").await;
    assert!(err_text(&out).contains("no enabled Claude provider"), "{}", out.text);

    // 8. T3 capabilities unreachable -> fails with error card.
    s.h.fake.fail_tool("orchestrator_capabilities");
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#8' })").await;
    assert!(err_text(&out).contains("T3 capabilities unreachable"), "{}", out.text);

    // Nothing launched and no pending links left; every failure left an error card on the board.
    assert!(s.h.fake.launched().is_empty(), "no thread should launch on invalid choices");
    assert!(s.h.app.store.pending_all().unwrap().is_empty());
    let board_cards = cards(&s.h);
    assert_eq!(board_cards.len(), 8);
    assert!(board_cards.iter().all(|c| c["kind"] == "error"), "{board_cards:?}");

    // 9. Legacy board.instanceId disabled does not silently switch to another instance of the same driver.
    let cfg = Config::from_value(json!({"board": {"instanceId": "claudeAgent"}})).unwrap();
    let h2 = H::build(Vec::new(), cfg);
    h2.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    h2.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    h2.fake.set_providers(vec![
        disabled_provider("claudeAgent", "claudeAgent"),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    let out = h2.exec("async () => wf.launchTicket({ issue: 'acme/widgets#9' })").await;
    assert!(err_text(&out).contains("claudeAgent"), "{}", out.text);
    assert!(h2.fake.launched().is_empty());
    assert_eq!(cards(&h2).len(), 1);
    assert_eq!(cards(&h2)[0]["kind"], "error");
}

#[tokio::test]
async fn board_models_route_shows_effective_models_sources_providers_pools_and_repo_overrides() {
    use inspan::fake::{disabled_provider, provider};

    let cfg = Config::from_value(json!({
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "claudeAgent"}, {"instanceId": "claude-2"}]
            }
        }
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let widgets = s.h.dir.path().join("widgets");
    let lms = s.h.dir.path().join("lms");
    std::fs::create_dir_all(&widgets).unwrap();
    std::fs::create_dir_all(&lms).unwrap();
    std::fs::write(lms.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: claude-opus-5-5, medium effort\n")
        .unwrap();
    s.h.fake
        .set_projects(vec![project("p-widgets", &widgets.to_string_lossy()), project("p-lms", &lms.to_string_lossy())]);
    s.h.remotes.set(&widgets.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.remotes.set(&lms.to_string_lossy(), "git@github.com:acme/lms.git");
    let mut haiku_only = provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]);
    haiku_only["models"][1]["options"] = json!([]);
    s.h.fake.set_providers(vec![
        haiku_only,
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        disabled_provider("claude-off", "claudeAgent"),
        codex_provider("codex", &["gpt-6.2-sol"]),
    ]);

    let body = s.get("/api/models").await;
    assert_eq!(body["ticket"]["mode"], "model");
    assert_eq!(body["ticket"]["source"], "default");
    assert_eq!(body["ticket"]["model"], "claude-opus-5-5");
    assert_eq!(body["ticket"]["effort"], "high");
    assert_eq!(body["ticket"]["error"], Value::Null);
    assert_eq!(body["ask"]["mode"], "model");
    assert_eq!(body["ask"]["source"], "default");
    assert_eq!(body["ask"]["model"], "claude-haiku-5-5");
    assert_eq!(body["ask"]["error"], Value::Null);

    let provider_ids: Vec<&str> =
        body["providers"].as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
    assert_eq!(provider_ids, vec!["claudeAgent", "claude-2", "codex"]);
    let haiku =
        body["providers"][0]["models"].as_array().unwrap().iter().find(|m| m["id"] == "claude-haiku-5-5").unwrap();
    assert_eq!(haiku["efforts"], json!([]));
    assert_eq!(body["pools"].as_array().unwrap().len(), 1);
    assert_eq!(body["pools"][0]["name"], "opus");

    let overrides = body["repoOverrides"].as_array().unwrap();
    assert_eq!(overrides.len(), 1, "{body}");
    assert_eq!(overrides[0]["projectId"], "p-lms");
    assert_eq!(overrides[0]["repo"], "acme/lms");
    assert_eq!(overrides[0]["source"], "AGENTS.md");
    assert_eq!(overrides[0]["model"], "claude-opus-5-5");
    assert_eq!(overrides[0]["effort"], "medium");
    assert_eq!(overrides[0]["error"], Value::Null);
}

#[tokio::test]
async fn board_ticket_model_picker_persists_both_modes_and_launches_follow_without_restart() {
    use inspan::fake::{disabled_provider, provider};

    let cfg = Config::from_value(json!({
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "strategy": "weighted",
                "members": [
                    {"instanceId": "claudeAgent", "weight": 1},
                    {"instanceId": "claude-2", "weight": 1}
                ]
            }
        }
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let widgets = s.h.dir.path().join("widgets");
    let lms = s.h.dir.path().join("lms");
    std::fs::create_dir_all(&widgets).unwrap();
    std::fs::create_dir_all(&lms).unwrap();
    std::fs::write(lms.join("AGENTS.md"), "## Agent workflow\n\n- Ticket model: claude-opus-5-5, low effort\n")
        .unwrap();
    s.h.fake
        .set_projects(vec![project("p-widgets", &widgets.to_string_lossy()), project("p-lms", &lms.to_string_lossy())]);
    s.h.remotes.set(&widgets.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.remotes.set(&lms.to_string_lossy(), "git@github.com:acme/lms.git");
    let mut claude_a = provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]);
    claude_a["models"][1]["options"] = json!([]);
    s.h.fake.set_providers(vec![
        claude_a,
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        disabled_provider("claude-off", "claudeAgent"),
        codex_provider("codex", &["gpt-6.2-sol"]),
    ]);

    // Pre-existing workflow user config keys must be preserved when the board updates models.ticket.
    write_workflow_config(
        &s.h,
        json!({
            "version": 1,
            "review": "cbrip:sol-loop",
            "passes": ["unslop", "pr"],
            "models": {"worker": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"}},
            "steps": ["slot:review", "slot:models"]
        }),
    );

    // CSRF required on PUT.
    let r = s
        .put(
            "/api/models/ticket",
            json!({"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"}),
            Some("wrong"),
        )
        .await;
    assert_eq!(r.status(), 403);

    // Invalid choices are rejected with 400 and do not clobber config.
    for bad in [
        json!({"mode": "t3-default"}),
        json!({"mode": "model", "provider": "claude-off", "model": "claude-opus-5-5", "effort": "high"}),
        json!({"mode": "model", "provider": "claudeAgent", "model": "claude-haiku-5-5", "effort": "high"}),
        json!({"mode": "pool", "pool": "ghost"}),
        json!({"mode": "pool", "pool": "opus", "model": "claude-opus-5-5"}),
    ] {
        let r = s.put("/api/models/ticket", bad.clone(), Some(&s.csrf())).await;
        assert_eq!(r.status(), 400, "expected 400 for {bad}");
    }

    // 1. Switch to Specific model mode through the board route.
    let r = s
        .put(
            "/api/models/ticket",
            json!({"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["ticket"]["mode"], "model");
    assert_eq!(models["ticket"]["source"], "user");
    assert_eq!(models["ticket"]["instanceId"], "codex");
    assert_eq!(models["ticket"]["model"], "gpt-6.2-sol");
    assert_eq!(models["ticket"]["effort"], "xhigh");
    assert_eq!(models["modelsRev"], 1);

    // Persisted to workflow user config while preserving unrelated slots and worker model.
    let wf_path = inspan::platform::config_dir_under(&s.h.dir.path().join("home"), None).join("workflow.json");
    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&wf_path).unwrap()).unwrap();
    assert_eq!(on_disk["review"], "cbrip:sol-loop");
    assert_eq!(on_disk["passes"], json!(["unslop", "pr"]));
    assert_eq!(on_disk["models"]["worker"]["provider"], "claude-2");
    assert_eq!(on_disk["models"]["ticket"], json!({"provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"}));

    // Next board launch follows the new setting without a restart.
    let launch_res: Value =
        s.post("/api/launch", json!({"issues": ["acme/widgets#1"]}), Some(&s.csrf()), None).await.json().await.unwrap();
    let r1 = &launch_res["results"][0];
    assert_eq!(r1["ok"], true, "{r1}");
    assert_eq!(r1["instanceId"], "codex");
    assert_eq!(r1["model"], "gpt-6.2-sol");
    assert_eq!(r1["effort"], "xhigh");
    assert_eq!(r1["modelSource"], "user");

    // Repo override still takes precedence over user config on launch.
    let lms_res: Value =
        s.post("/api/launch", json!({"issues": ["acme/lms#2"]}), Some(&s.csrf()), None).await.json().await.unwrap();
    let r2 = &lms_res["results"][0];
    assert_eq!(r2["ok"], true, "{r2}");
    assert_eq!(r2["model"], "claude-opus-5-5");
    assert_eq!(r2["effort"], "low");
    assert_eq!(r2["modelSource"], "AGENTS.md");

    // 2. Switch to Pool mode through the board route; next launch uses the pool without restart.
    let r = s.put("/api/models/ticket", json!({"mode": "pool", "pool": "opus"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["ticket"]["mode"], "pool");
    assert_eq!(models["ticket"]["pool"], "opus");
    assert_eq!(models["ticket"]["source"], "user");
    assert_eq!(models["modelsRev"], 2);

    let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(&wf_path).unwrap()).unwrap();
    assert_eq!(on_disk["models"]["ticket"], json!({"pool": "opus"}));

    let pool_res: Value =
        s.post("/api/launch", json!({"issues": ["acme/widgets#3"]}), Some(&s.csrf()), None).await.json().await.unwrap();
    let r3 = &pool_res["results"][0];
    assert_eq!(r3["ok"], true, "{r3}");
    assert_eq!(r3["pool"], "opus");
    assert_eq!(r3["model"], "claude-opus-5-5");
    assert_eq!(r3["effort"], "high");
    assert_eq!(r3["modelSource"], "user");

    // Explicit model arg still works even if models.ticket only holds effort (advisory note from PR 1).
    write_workflow_config(&s.h, json!({"version": 1, "models": {"ticket": {"effort": "high"}}}));
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#4', model: 'gpt-6.2-sol' })").await;
    let r4 = result(&out);
    assert_eq!(r4["instanceId"], "codex");
    assert_eq!(r4["model"], "gpt-6.2-sol");
    assert_eq!(r4["modelSource"], "argument");
}

#[tokio::test]
async fn board_ask_model_picker_persists_both_modes_and_ignores_legacy_board_instance_and_pool() {
    use inspan::fake::{disabled_provider, provider};

    let raw_cfg = json!({
        "deny": ["t3_project_delete"],
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "claude-2"}]
            },
            "cheap": {
                "driver": "claudeAgent",
                "model": "claude-haiku-5-5",
                "members": [{"instanceId": "claudeAgent"}, {"instanceId": "claude-2"}]
            }
        },
        "board": {
            "instanceId": "claude-2",
            "pool": "opus",
            "settleAfterHours": 48
        }
    });
    let cfg = Config::from_value(raw_cfg.clone()).unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let cfg_path = s.h.dir.path().join("inspan-config.json");
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&raw_cfg).unwrap()).unwrap();

    let mut claude_a = provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]);
    claude_a["models"][1]["options"] = json!([]);
    let mut claude_2 = provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]);
    claude_2["models"][1]["options"] = json!([]);
    s.h.fake.set_providers(vec![
        claude_a,
        claude_2,
        disabled_provider("claude-off", "claudeAgent"),
        codex_provider("codex", &["gpt-6-mini"]),
    ]);

    // Legacy board.instanceId and board.pool do NOT drive the ask box anymore.
    let models = s.get("/api/models").await;
    assert_eq!(models["ask"]["mode"], "model");
    assert_eq!(models["ask"]["source"], "default");
    assert_eq!(models["ask"]["instanceId"], "claudeAgent");
    assert_eq!(models["ask"]["model"], "claude-haiku-5-5");
    assert_eq!(models["ask"]["pool"], Value::Null);

    let r = s.post("/api/ask", json!({"question": "Default ask?"}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let a1: Value = r.json().await.unwrap();
    assert_eq!(a1["instanceId"], "claudeAgent");
    assert_eq!(a1["model"], "claude-haiku-5-5");
    assert_eq!(a1["modelSource"], "default");
    assert!(a1.get("pool").is_none(), "{a1}");

    // Reject invalid ask settings without changing config or runtime state.
    for bad in [
        json!({"mode": "t3-default"}),
        json!({"mode": "model", "provider": "claude-off", "model": "claude-haiku-5-5"}),
        json!({"mode": "model", "provider": "claudeAgent", "model": "claude-haiku-5-5", "effort": "high"}),
        json!({"mode": "pool", "pool": "missing"}),
    ] {
        let r = s.put("/api/models/ask", bad.clone(), Some(&s.csrf())).await;
        assert_eq!(r.status(), 400, "expected 400 for {bad}");
    }

    // 1. Switch ask box to Specific model mode on codex.
    let r = s
        .put(
            "/api/models/ask",
            json!({"mode": "model", "provider": "codex", "model": "gpt-6-mini", "effort": "low"}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["ask"]["mode"], "model");
    assert_eq!(models["ask"]["source"], "board");
    assert_eq!(models["ask"]["instanceId"], "codex");
    assert_eq!(models["ask"]["model"], "gpt-6-mini");
    assert_eq!(models["ask"]["effort"], "low");

    // Persisted cleanly in inspan-config.json (preserving other keys) and valid for Config::load.
    let reloaded = Config::load(&cfg_path).unwrap();
    assert_eq!(reloaded.deny, vec!["t3_project_delete"]);
    assert_eq!(reloaded.board.settle_after_hours, 48);
    assert_eq!(reloaded.board.ask_instance_id.as_deref(), Some("codex"));
    assert_eq!(reloaded.board.ask_model, "gpt-6-mini");
    assert_eq!(reloaded.board.ask_effort.as_deref(), Some("low"));
    assert_eq!(reloaded.board.ask_pool, None);

    // Next /api/ask uses the new setting with no restart.
    let a2: Value =
        s.post("/api/ask", json!({"question": "Codex ask?"}), Some(&s.csrf()), None).await.json().await.unwrap();
    assert_eq!(a2["instanceId"], "codex");
    assert_eq!(a2["model"], "gpt-6-mini");
    assert_eq!(a2["effort"], "low");
    assert_eq!(a2["modelSource"], "board");
    assert_eq!(
        s.h.fake.launched()[1]["modelSelection"],
        json!({"instanceId": "codex", "model": "gpt-6-mini", "options": [{"id": "reasoningEffort", "value": "low"}]})
    );

    // 2. Switch ask box to Pool mode.
    let r = s.put("/api/models/ask", json!({"mode": "pool", "pool": "cheap"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["ask"]["mode"], "pool");
    assert_eq!(models["ask"]["pool"], "cheap");
    assert_eq!(models["ask"]["source"], "board");

    let reloaded = Config::load(&cfg_path).unwrap();
    assert_eq!(reloaded.board.ask_pool.as_deref(), Some("cheap"));
    assert_eq!(reloaded.board.ask_instance_id, None);

    let a3: Value =
        s.post("/api/ask", json!({"question": "Pooled ask?"}), Some(&s.csrf()), None).await.json().await.unwrap();
    assert_eq!(a3["pool"], "cheap");
    assert_eq!(a3["model"], "claude-haiku-5-5");
    assert_eq!(a3["modelSource"], "board");
    assert!(a3["reason"].is_string(), "{a3}");

    // If the configured ask instance later disappears, ask fails with an error card and never falls back.
    s.put(
        "/api/models/ask",
        json!({"mode": "model", "provider": "claude-2", "model": "claude-haiku-5-5"}),
        Some(&s.csrf()),
    )
    .await;
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-haiku-5-5"]),
        disabled_provider("claude-2", "claudeAgent"),
    ]);
    let r = s.post("/api/ask", json!({"question": "Should fail?"}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 400);
    assert_eq!(s.h.fake.launched().len(), 3, "no fallback launch");
    assert_eq!(cards(&s.h).len(), 1);
    assert_eq!(cards(&s.h)[0]["kind"], "error");
}

async fn worker_model_server() -> Srv {
    use inspan::fake::{disabled_provider, provider};

    let cfg = Config::from_value(json!({
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "claudeAgent"}, {"instanceId": "claude-2"}]
            }
        }
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let widgets = s.h.dir.path().join("widgets");
    let lms = s.h.dir.path().join("lms");
    let docs = s.h.dir.path().join("docs");
    for d in [&widgets, &lms, &docs] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(lms.join("AGENTS.md"), "## Agent workflow\n\n- Worker model: claude-opus-5-5, low effort\n")
        .unwrap();
    std::fs::write(widgets.join(".t3-workflow.json"), r#"{"version": 1, "models": {"worker": {"pool": "opus"}}}"#)
        .unwrap();
    s.h.fake.set_projects(vec![
        project("p-widgets", &widgets.to_string_lossy()),
        project("p-lms", &lms.to_string_lossy()),
        project("p-docs", &docs.to_string_lossy()),
    ]);
    s.h.remotes.set(&widgets.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.remotes.set(&lms.to_string_lossy(), "git@github.com:acme/lms.git");
    s.h.remotes.set(&docs.to_string_lossy(), "git@github.com:acme/docs.git");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
        disabled_provider("claude-off", "claudeAgent"),
        codex_provider("codex", &["gpt-6.2-sol"]),
    ]);
    s
}

fn workflow_config_path(h: &H) -> std::path::PathBuf {
    inspan::platform::config_dir_under(&h.dir.path().join("home"), None).join("workflow.json")
}

pub(crate) fn read_workflow_config(h: &H) -> Value {
    serde_json::from_str(&std::fs::read_to_string(workflow_config_path(h)).unwrap()).unwrap()
}

#[tokio::test]
async fn board_worker_model_route_sets_clears_and_keeps_unrelated_keys() {
    let s = worker_model_server().await;
    write_workflow_config(
        &s.h,
        json!({
            "version": 1,
            "writtenBy": "0.19.0",
            "review": "cbrip:sol-loop",
            "passes": ["unslop", "pr"],
            "delivery": {"mode": "merge"},
            "models": {"ticket": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"}},
            "steps": ["slot:review", "slot:models"]
        }),
    );
    let kept = |on_disk: &Value| {
        assert_eq!(on_disk["version"], 1);
        assert_eq!(on_disk["writtenBy"], "0.19.0");
        assert_eq!(on_disk["review"], "cbrip:sol-loop");
        assert_eq!(on_disk["passes"], json!(["unslop", "pr"]));
        assert_eq!(on_disk["delivery"], json!({"mode": "merge"}));
        assert_eq!(on_disk["steps"], json!(["slot:review", "slot:models"]));
        assert_eq!(
            on_disk["models"]["ticket"],
            json!({"provider": "claude-2", "model": "claude-opus-5-5", "effort": "high"})
        );
    };

    let body = s.get("/api/models").await;
    assert_eq!(body["worker"]["mode"], "model", "{body}");
    assert_eq!(body["worker"]["source"], "default");
    assert_eq!(body["worker"]["instanceId"], "claudeAgent");
    assert_eq!(body["worker"]["model"], "claude-opus-5-5");
    assert_eq!(body["worker"]["effort"], "high");
    assert_eq!(body["worker"]["error"], Value::Null);
    let overrides = body["workerRepoOverrides"].as_array().unwrap();
    assert_eq!(overrides.len(), 2, "{body}");
    assert_eq!(overrides[0]["projectId"], "p-lms");
    assert_eq!(overrides[0]["repo"], "acme/lms");
    assert_eq!(overrides[0]["source"], "AGENTS.md");
    assert_eq!(overrides[0]["model"], "claude-opus-5-5");
    assert_eq!(overrides[0]["effort"], "low");
    assert_eq!(overrides[1]["projectId"], "p-widgets");
    assert_eq!(overrides[1]["source"], ".t3-workflow.json");
    assert_eq!(overrides[1]["mode"], "pool");
    assert_eq!(overrides[1]["pool"], "opus");
    assert_eq!(body["repoOverrides"], json!([]), "worker overrides stay out of the ticket list");

    let set = json!({"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"});
    assert_eq!(s.put("/api/models/worker", set.clone(), Some("wrong")).await.status(), 403);
    assert_eq!(s.delete("/api/models/worker", Some("wrong")).await.status(), 403);

    let r = s.put("/api/models/worker", set, Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["worker"]["mode"], "model");
    assert_eq!(models["worker"]["source"], "user");
    assert_eq!(models["worker"]["instanceId"], "codex");
    assert_eq!(models["worker"]["model"], "gpt-6.2-sol");
    assert_eq!(models["worker"]["effort"], "xhigh");
    assert_eq!(models["ticket"]["source"], "user");
    assert_eq!(models["ticket"]["instanceId"], "claude-2");
    assert_eq!(models["modelsRev"], 1);
    let on_disk = read_workflow_config(&s.h);
    kept(&on_disk);
    assert_eq!(on_disk["models"]["worker"], json!({"provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"}));

    let docs = s.h.dir.path().join("docs");
    let slot = s.h.exec(&format!("async () => (await wf.slot('models', {{ repo: {:?} }})).worker", docs)).await;
    let slot: Value = serde_json::from_str(&slot.text).unwrap();
    assert_eq!(slot["result"]["source"], "user");
    assert_eq!(slot["result"]["modelSelection"]["instanceId"], "codex");
    assert_eq!(slot["result"]["modelSelection"]["model"], "gpt-6.2-sol");

    let r = s.put("/api/models/worker", json!({"mode": "pool", "pool": "opus"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["worker"]["mode"], "pool");
    assert_eq!(models["worker"]["pool"], "opus");
    assert_eq!(models["worker"]["source"], "user");
    let on_disk = read_workflow_config(&s.h);
    kept(&on_disk);
    assert_eq!(on_disk["models"]["worker"], json!({"pool": "opus"}));

    let r = s.delete("/api/models/worker", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let models: Value = r.json().await.unwrap();
    assert_eq!(models["worker"]["source"], "default");
    assert_eq!(models["modelsRev"], 3);
    let slot = s.h.exec(&format!("async () => (await wf.slot('models', {{ repo: {:?} }})).worker", docs)).await;
    let slot: Value = serde_json::from_str(&slot.text).unwrap();
    assert_eq!(slot["result"]["source"], "default");
    assert_eq!(models["worker"]["instanceId"], slot["result"]["modelSelection"]["instanceId"], "{slot}");
    assert_eq!(models["worker"]["model"], slot["result"]["modelSelection"]["model"], "{slot}");
    assert_eq!(models["worker"]["effort"], slot["result"]["spec"]["effort"], "{slot}");
    let on_disk = read_workflow_config(&s.h);
    kept(&on_disk);
    assert!(on_disk["models"].get("worker").is_none(), "{on_disk}");

    let r = s.delete("/api/models/worker", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200, "clearing an unset slot succeeds");
    kept(&read_workflow_config(&s.h));
}

#[tokio::test]
async fn board_worker_model_clear_drops_an_emptied_models_block() {
    let s = worker_model_server().await;
    write_workflow_config(&s.h, json!({"version": 1, "models": {"worker": {"pool": "opus"}}, "review": null}));
    let body = s.get("/api/models").await;
    assert_eq!(body["worker"]["source"], "user");
    assert_eq!(body["worker"]["pool"], "opus");

    let r = s.delete("/api/models/worker", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1, "review": null}));
}

#[tokio::test]
async fn board_worker_model_default_is_the_provider_default_without_claude() {
    let s = worker_model_server().await;
    s.h.fake.set_providers(vec![codex_provider("codex", &["gpt-6.2-sol"])]);
    let body = s.get("/api/models").await;
    assert_eq!(body["worker"]["mode"], "default", "{body}");
    assert_eq!(body["worker"]["source"], "default");
    assert_eq!(body["worker"]["model"], Value::Null);
    assert_eq!(body["worker"]["error"], Value::Null);

    let mut no_high = inspan::fake::provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]);
    no_high["models"][0]["options"] = json!([{"id": "effort", "values": ["low", "medium"], "default": "medium"}]);
    s.h.fake.set_providers(vec![no_high]);
    let body = s.get("/api/models").await;
    assert_eq!(body["worker"]["mode"], "default", "{body}");
    assert!(body["worker"]["error"].as_str().unwrap().ends_with("; workers launch on the provider default"), "{body}");
    let docs = s.h.dir.path().join("docs");
    let slot = s.h.exec(&format!("async () => (await wf.slot('models', {{ repo: {:?} }})).worker", docs)).await;
    let slot: Value = serde_json::from_str(&slot.text).unwrap();
    assert_eq!(slot["result"]["modelSelection"], Value::Null, "{slot}");
    assert!(slot["result"]["problem"].is_string(), "{slot}");
}

#[tokio::test]
async fn board_worker_model_rejects_invalid_input_and_leaves_the_file_as_it_was() {
    let s = worker_model_server().await;
    write_workflow_config(
        &s.h,
        json!({"version": 1, "passes": ["pr"], "models": {"worker": {"provider": "claude-2", "model": "claude-opus-5-5"}}}),
    );
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();

    for bad in [
        json!({"mode": "t3-default"}),
        json!({"mode": "model", "provider": "claude-off", "model": "claude-opus-5-5"}),
        json!({"mode": "model", "provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "max"}),
        json!({"mode": "pool", "pool": "ghost"}),
        json!({"mode": "pool", "pool": "opus", "model": "claude-opus-5-5"}),
        json!({"mode": "model", "provider": "claudeAgent", "model": "claude-opus-5-5", "extra": 1}),
    ] {
        let r = s.put("/api/models/worker", bad.clone(), Some(&s.csrf())).await;
        assert_eq!(r.status(), 400, "expected 400 for {bad}");
        assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before, "{bad} changed the file");
    }

    write_workflow_config(
        &s.h,
        json!({"version": 1, "credentials": [{"match": "(", "skill": "renew"}], "models": {"worker": {"pool": "opus"}}}),
    );
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let r = s.put("/api/models/worker", json!({"mode": "pool", "pool": "opus"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 400);
    let err: Value = r.json().await.unwrap();
    let msg = err["error"].as_str().unwrap();
    assert!(
        msg.starts_with("workflow config invalid: workflow.json.credentials[0].match: not a regular expression"),
        "{msg}"
    );
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);
    let r = s.delete("/api/models/worker", Some(&s.csrf())).await;
    assert_eq!(r.status(), 400);
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);

    write_workflow_config(&s.h, json!({"version": 2, "models": {"worker": {"pool": "opus"}}}));
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let r = s.delete("/api/models/worker", Some(&s.csrf())).await;
    assert_eq!(r.status(), 400);
    let err: Value = r.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("expected version 1"), "{err}");
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);
}

#[tokio::test]
async fn board_models_picker_preserves_catalog_only_models_exact_instance_and_validates_pools() {
    use inspan::fake::{disabled_provider, provider};

    let raw_cfg = json!({
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "claudeAgent"}, {"instanceId": "claude-2"}]
            },
            "stale": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "claude-gone"}]
            },
            "wrong-driver": {
                "driver": "claudeAgent",
                "model": "claude-opus-5-5",
                "effort": "high",
                "members": [{"instanceId": "codex"}]
            }
        }
    });
    let cfg = Config::from_value(raw_cfg.clone()).unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let cfg_path = s.h.dir.path().join("inspan-config.json");
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&raw_cfg).unwrap()).unwrap();
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-catalog-only"]),
        codex_provider("codex", &["gpt-6.2-sol"]),
    ]);
    s.h.fake.set_short_list(1);

    // 1. Catalog-only saved model stays selectable in GET /api/models providers with its effort options.
    write_workflow_config(
        &s.h,
        json!({"version": 1, "models": {"ticket": {"provider": "claude-2", "model": "claude-catalog-only", "effort": "high"}}}),
    );
    let body = s.get("/api/models").await;
    assert_eq!(body["ticket"]["instanceId"], "claude-2");
    assert_eq!(body["ticket"]["model"], "claude-catalog-only");
    assert_eq!(body["ticket"]["effort"], "high");
    assert_eq!(body["ticket"]["error"], Value::Null);
    let claude2 = body["providers"].as_array().unwrap().iter().find(|p| p["id"] == "claude-2").unwrap();
    let cat = claude2["models"].as_array().unwrap().iter().find(|m| m["id"] == "claude-catalog-only").unwrap();
    assert!(cat["efforts"].as_array().unwrap().iter().any(|e| e == "medium"), "{cat}");

    // User can keep the catalog-only model and change only effort.
    let r = s
        .put(
            "/api/models/ticket",
            json!({"mode": "model", "provider": "claude-2", "model": "claude-catalog-only", "effort": "medium"}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200);
    let updated: Value = r.json().await.unwrap();
    assert_eq!(updated["ticket"]["model"], "claude-catalog-only");
    assert_eq!(updated["ticket"]["effort"], "medium");

    // 2. Pools with missing members or wrong driver are rejected before replacing a working choice.
    for bad_pool in ["stale", "wrong-driver"] {
        let rt = s.put("/api/models/ticket", json!({"mode": "pool", "pool": bad_pool}), Some(&s.csrf())).await;
        assert_eq!(rt.status(), 400, "ticket should reject {bad_pool}");
        let ra = s.put("/api/models/ask", json!({"mode": "pool", "pool": bad_pool}), Some(&s.csrf())).await;
        assert_eq!(ra.status(), 400, "ask should reject {bad_pool}");
    }
    let after_bad = s.get("/api/models").await;
    assert_eq!(after_bad["ticket"]["model"], "claude-catalog-only");

    // Temporary usage limits do not block saving an otherwise valid pool.
    s.h.exec("async () => wf.limit({ instance: 'claudeAgent', until: '2026-04-16T02:00:00Z' })").await;
    s.h.exec("async () => wf.limit({ instance: 'claude-2', until: '2026-04-16T02:00:00Z' })").await;
    let r = s.put("/api/models/ticket", json!({"mode": "pool", "pool": "opus"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);

    // 3. Removing a pool from disk prevents PUT /api/models/ask from writing an invalid config.
    std::fs::write(&cfg_path, serde_json::to_string_pretty(&json!({"pools": {}})).unwrap()).unwrap();
    let r = s.put("/api/models/ask", json!({"mode": "pool", "pool": "opus"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 400);
    let err: Value = r.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("no longer defined"), "{err}");
    assert!(Config::load(&cfg_path).is_ok(), "disk config must remain valid");
    let still_default = s.get("/api/models").await;
    assert_eq!(still_default["ask"]["mode"], "model");

    // 4. Saved ticket instance never falls back silently to a sibling instance with the same driverKind.
    s.h.fake.set_short_list(10);
    let r = s
        .put(
            "/api/models/ticket",
            json!({"mode": "model", "provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200);
    s.h.fake.set_providers(vec![
        disabled_provider("claudeAgent", "claudeAgent"),
        provider("claude-2", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    let view = s.get("/api/models").await;
    assert!(view["ticket"]["error"].as_str().unwrap().contains("claudeAgent"), "{view}");
    assert_eq!(view["ticket"]["instanceId"], Value::Null);
    let launch: Value = s
        .post("/api/launch", json!({"issues": ["acme/widgets#42"]}), Some(&s.csrf()), None)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(launch["results"][0]["ok"], false, "{launch}");
    assert!(launch["results"][0]["error"].as_str().unwrap().contains("claudeAgent"), "{launch}");
    assert!(s.h.fake.launched().is_empty(), "must not fall back to claude-2");
}

#[test]
fn board_remote_config_defaults_off_and_validates() {
    use inspan::config::{RemoteMode, RemoteOrigin};

    let def = Config::default();
    assert!(def.board.remote.is_none());
    assert!(def.board.active_remote().is_none());

    for off in [
        json!({"board": {"remote": null}}),
        json!({"board": {"remote": {}}}),
        json!({"board": {"remote": {"mode": "off"}}}),
        json!({"board": {"remote": {"mode": "off", "origin": "https://board.acme.example:47732"}}}),
    ] {
        let cfg = Config::from_value(off.clone()).unwrap_or_else(|e| panic!("{off}: {e:#}"));
        assert!(cfg.board.active_remote().is_none(), "{off}");
    }

    let pairing = Config::from_value(json!({
        "board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example:47732"}}
    }))
    .unwrap();
    let (mode, origin) = pairing.board.active_remote().unwrap();
    assert_eq!(mode, RemoteMode::Pairing);
    assert_eq!(origin, RemoteOrigin { host: "board.acme.example".into(), port: 47732 });
    assert_eq!(origin.canonical(), "https://board.acme.example:47732");

    let ts = Config::from_value(json!({
        "board": {"remote": {"mode": "tailscale", "origin": "https://BOX.ACME.TS.NET"}}
    }))
    .unwrap();
    let (mode, origin) = ts.board.active_remote().unwrap();
    assert_eq!(mode, RemoteMode::Tailscale);
    assert_eq!(origin, RemoteOrigin { host: "box.acme.ts.net".into(), port: 443 });
    assert_eq!(origin.canonical(), "https://box.acme.ts.net");
    assert!(origin.matches_host("box.acme.ts.net"));
    assert!(origin.matches_host("BOX.ACME.TS.NET:443"));
    assert!(!origin.matches_host("box.acme.ts.net:80"));
    assert!(origin.matches_origin("https://box.acme.ts.net"));
    assert!(origin.matches_origin("https://box.acme.ts.net:443"));
    assert!(!origin.matches_origin("http://box.acme.ts.net"));

    let v6 = Config::from_value(json!({
        "board": {"remote": {"mode": "pairing", "origin": "https://[2001:0db8::1]:47732"}}
    }))
    .unwrap();
    let (_, origin) = v6.board.active_remote().unwrap();
    assert_eq!(origin.host, "[2001:db8::1]");
    assert_eq!(origin.port, 47732);
    assert!(origin.matches_host("[2001:db8::1]:47732"));

    let v4mapped = Config::from_value(json!({
        "board": {"remote": {"mode": "pairing", "origin": "https://[::ffff:192.0.2.1]:47732"}}
    }))
    .unwrap();
    let (_, origin) = v4mapped.board.active_remote().unwrap();
    assert!(origin.matches_host("[::ffff:192.0.2.1]:47732"));
    assert!(origin.matches_origin("https://[::ffff:192.0.2.1]:47732"));

    for bad in [
        json!({"board": {"remote": {"mode": "pairing"}}}),
        json!({"board": {"remote": {"mode": "tailscale"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "http://board.acme.example:47732"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example/"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example/board"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example?x=1"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example#frag"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://user:pass@board.acme.example"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example:0"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example:"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://board.acme.example:0443"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://192.0.513:47732"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": "https://0177.0.0.1:47732"}}}),
        json!({"board": {"remote": {"mode": "pairing", "origin": " https://board.acme.example "}}}),
        json!({"board": {"remote": {"mode": "off", "origin": "http://board.acme.example"}}}),
        json!({"board": {"remote": {"mode": "bogus", "origin": "https://board.acme.example"}}}),
        json!({"board": {"remote": {"mode": "off", "unknown": true}}}),
    ] {
        assert!(Config::from_value(bad.clone()).is_err(), "expected invalid config: {bad}");
    }
}

#[test]
fn request_classifier_marks_only_direct_loopback_as_local() {
    use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
    use inspan::server::{RequestKind, classify_request};

    let make = |pairs: &[(&str, &str)]| {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        h
    };

    for host in ["127.0.0.1:47731", "localhost:47731", "LOCALHOST:47731", "[::1]:47731"] {
        assert_eq!(classify_request(&make(&[("host", host)]), 47731), RequestKind::Local, "Host={host}");
    }

    for host in [
        "127.0.0.1:47732",
        "localhost",
        "board.acme.example:47732",
        "127.0.0.1:0",
        "[::1]junk",
        "127.0.0.1@evil.example:47731",
    ] {
        assert_eq!(classify_request(&make(&[("host", host)]), 47731), RequestKind::Remote, "Host={host}");
    }

    // Missing Host or duplicate Host headers are always remote.
    assert_eq!(classify_request(&HeaderMap::new(), 47731), RequestKind::Remote);
    let mut dup = HeaderMap::new();
    dup.append(header::HOST, HeaderValue::from_static("127.0.0.1:47731"));
    dup.append(header::HOST, HeaderValue::from_static("127.0.0.1:47731"));
    assert_eq!(classify_request(&dup, 47731), RequestKind::Remote);

    // Any proxy header classifies an otherwise-loopback request as remote.
    for (k, v) in [
        ("tailscale-user-login", "alice@acme.example"),
        ("tailscale-user-login", ""),
        ("x-forwarded-host", "board.acme.example:47732"),
        ("x-forwarded-for", "100.64.0.1"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-port", "47732"),
        ("forwarded", "for=100.64.0.1;proto=https"),
    ] {
        let h = make(&[("host", "127.0.0.1:47731"), (k, v)]);
        assert_eq!(classify_request(&h, 47731), RequestKind::Remote, "{k}={v:?}");
    }
}

#[tokio::test]
async fn board_refuses_remote_and_proxied_requests_when_remote_is_off() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let sent = s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    let handle = sent["handle"].as_str().unwrap().to_string();
    let port = s.base.rsplit(':').next().unwrap().to_string();
    let csrf = s.csrf();

    let read_routes = vec![
        "/".to_string(),
        "/api/state".to_string(),
        "/api/events".to_string(),
        format!("/api/msg/{handle}"),
        "/api/models".to_string(),
        "/api/contexts".to_string(),
        "/api/board/layouts".to_string(),
        "/api/new-issues".to_string(),
    ];

    // Direct loopback on 127.0.0.1, localhost, and [::1] works as today.
    for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")] {
        let origin = format!("http://{host}");
        for route in &read_routes {
            if route == "/api/events" {
                let r = s
                    .http
                    .get(format!("{}{route}", s.base))
                    .header("Host", &host)
                    .header("Origin", &origin)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(r.status(), served(route), "local {route} Host={host}");
                drop(r);
            } else {
                let r = s
                    .http
                    .get(format!("{}{route}", s.base))
                    .header("Host", &host)
                    .header("Origin", &origin)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(r.status(), served(route), "local {route} Host={host}");
            }
        }
    }

    // With board.remote off, every read route refuses non-loopback hosts and every proxy header with 403 JSON.
    let remote_cases: Vec<(&str, Vec<(&str, &str)>)> = vec![
        ("non-loopback host", vec![("Host", "board.acme.example:47732")]),
        ("wrong loopback port", vec![("Host", "127.0.0.1:1")]),
        ("Tailscale-User-Login", vec![("Tailscale-User-Login", "alice@acme.example")]),
        ("X-Forwarded-Host", vec![("X-Forwarded-Host", "board.acme.example:47732")]),
        ("X-Forwarded-For", vec![("X-Forwarded-For", "100.64.0.1")]),
        ("X-Forwarded-Proto", vec![("X-Forwarded-Proto", "https")]),
        ("X-Forwarded-Port", vec![("X-Forwarded-Port", "47732")]),
        ("Forwarded", vec![("Forwarded", "for=100.64.0.1;proto=https")]),
    ];

    for (label, hdrs) in &remote_cases {
        for route in &read_routes {
            let mut req = s.http.get(format!("{}{route}", s.base));
            for (k, v) in hdrs {
                req = req.header(*k, *v);
            }
            let r = req.send().await.unwrap();
            assert_eq!(r.status(), 403, "{label} GET {route}");
            let body: Value = r.json().await.unwrap();
            assert!(body["error"].is_string(), "{label} GET {route}: {body}");
        }
        // Mutating routes are refused even when carrying a valid X-Inspan-CSRF token.
        let mut req = s
            .http
            .post(format!("{}/api/cards/a1/answer", s.base))
            .header("X-Inspan-CSRF", &csrf)
            .json(&json!({"text": "merge"}));
        for (k, v) in hdrs {
            req = req.header(*k, *v);
        }
        let r = req.send().await.unwrap();
        assert_eq!(r.status(), 403, "{label} POST /api/cards/a1/answer");

        let mut req = s
            .http
            .put(format!("{}/api/contexts/c1", s.base))
            .header("X-Inspan-CSRF", &csrf)
            .json(&json!({"name": "Work", "spec": {"projects": [], "statuses": [], "kinds": []}}));
        for (k, v) in hdrs {
            req = req.header(*k, *v);
        }
        let r = req.send().await.unwrap();
        assert_eq!(r.status(), 403, "{label} PUT /api/contexts/c1");
    }

    // Nothing was mutated.
    assert!(s.h.sent().is_empty());
    assert_eq!(cards(&s.h).len(), 1);
    assert!(s.h.app.wf.contexts().unwrap().is_empty());
}

#[tokio::test]
async fn board_validates_configured_remote_origin_and_refuses_without_auth() {
    for mode in ["pairing", "tailscale"] {
        let cfg = Config::from_value(json!({
            "board": {
                "remote": {
                    "mode": mode,
                    "origin": "https://board.acme.example:47732"
                }
            }
        }))
        .unwrap();
        let s = start(H::build(Vec::new(), cfg)).await;
        join_board(&s.h, TICKET, "widgets#41").await;
        let sent = s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
        let handle = sent["handle"].as_str().unwrap().to_string();
        let port = s.base.rsplit(':').next().unwrap().to_string();
        let csrf = s.csrf();
        let read_routes = vec![
            "/".to_string(),
            "/api/state".to_string(),
            "/api/events".to_string(),
            format!("/api/msg/{handle}"),
            "/api/contexts".to_string(),
            "/api/new-issues".to_string(),
        ];

        // 1. Mismatched Host, X-Forwarded-Host, X-Forwarded-Proto, or Origin gets 403.
        let bad_cases: Vec<(&str, Vec<(&str, &str)>)> = vec![
            ("wrong host", vec![("Host", "evil.example:47732")]),
            ("wrong port on host", vec![("Host", "board.acme.example:443")]),
            ("wrong X-Forwarded-Host", vec![("X-Forwarded-Host", "evil.example:47732")]),
            (
                "host good but X-Forwarded-Host evil",
                vec![("Host", "board.acme.example:47732"), ("X-Forwarded-Host", "evil.example:47732")],
            ),
            (
                "host evil but X-Forwarded-Host good",
                vec![("Host", "evil.example:47732"), ("X-Forwarded-Host", "board.acme.example:47732")],
            ),
            ("loopback host + X-Forwarded-For without X-Forwarded-Host", vec![("X-Forwarded-For", "100.64.0.1")]),
            (
                "loopback host + Tailscale-User-Login without X-Forwarded-Host",
                vec![("Tailscale-User-Login", "alice@acme.example")],
            ),
            ("X-Forwarded-Proto http", vec![("Host", "board.acme.example:47732"), ("X-Forwarded-Proto", "http")]),
            (
                "wrong Origin on remote host",
                vec![("Host", "board.acme.example:47732"), ("Origin", "https://evil.example")],
            ),
            (
                "plain http Origin on remote host",
                vec![("Host", "board.acme.example:47732"), ("Origin", "http://board.acme.example:47732")],
            ),
            ("null Origin on remote host", vec![("Host", "board.acme.example:47732"), ("Origin", "null")]),
            ("remote Origin on direct loopback host", vec![("Origin", "https://board.acme.example:47732")]),
        ];
        for (label, hdrs) in &bad_cases {
            let mut req = s.http.get(format!("{}/api/state", s.base));
            for (k, v) in hdrs {
                req = req.header(*k, *v);
            }
            let r = req.send().await.unwrap();
            assert_eq!(r.status(), 403, "mode={mode} {label}");
            let body: Value = r.json().await.unwrap();
            assert!(body["error"].is_string(), "mode={mode} {label}: {body}");
        }

        // 2. Valid remote Host + Origin (preserved Host or loopback Host + X-Forwarded-Host) reaches
        //    the auth check and is refused with 401 JSON on every board read and write route.
        let good_remote_forms: Vec<(&str, Vec<(&str, &str)>)> = vec![
            (
                "preserved Host",
                vec![
                    ("Host", "board.acme.example:47732"),
                    ("Origin", "https://board.acme.example:47732"),
                    ("X-Forwarded-Proto", "https"),
                    ("Tailscale-User-Login", "alice@acme.example"),
                ],
            ),
            (
                "rewritten loopback Host + X-Forwarded-Host",
                vec![
                    ("X-Forwarded-Host", "board.acme.example:47732"),
                    ("Origin", "https://board.acme.example:47732"),
                    ("X-Forwarded-Proto", "https"),
                    ("X-Forwarded-For", "100.64.0.1"),
                    ("Tailscale-User-Login", "alice@acme.example"),
                ],
            ),
        ];
        for (form, hdrs) in &good_remote_forms {
            for route in &read_routes {
                let mut req = s.http.get(format!("{}{route}", s.base));
                for (k, v) in hdrs {
                    req = req.header(*k, *v);
                }
                let r = req.send().await.unwrap();
                assert_eq!(r.status(), 401, "mode={mode} {form} GET {route}");
                let body: Value = r.json().await.unwrap();
                assert!(body["error"].is_string(), "mode={mode} {form} GET {route}: {body}");
            }
            let mut req = s
                .http
                .post(format!("{}/api/cards/a1/answer", s.base))
                .header("X-Inspan-CSRF", &csrf)
                .json(&json!({"text": "merge"}));
            for (k, v) in hdrs {
                req = req.header(*k, *v);
            }
            let r = req.send().await.unwrap();
            assert_eq!(r.status(), 401, "mode={mode} {form} POST /api/cards/a1/answer");

            let mut req = s
                .http
                .put(format!("{}/api/contexts/c1", s.base))
                .header("X-Inspan-CSRF", &csrf)
                .json(&json!({"name": "Work", "spec": {"projects": [], "statuses": [], "kinds": []}}));
            for (k, v) in hdrs {
                req = req.header(*k, *v);
            }
            let r = req.send().await.unwrap();
            assert_eq!(r.status(), 401, "mode={mode} {form} PUT /api/contexts/c1");
        }

        // 3. Direct loopback still works with board.remote enabled, and CSRF is still required.
        let r = s.http.get(format!("{}/api/state", s.base)).send().await.unwrap();
        assert_eq!(r.status(), 200, "mode={mode} direct loopback GET /api/state");
        let r = s
            .http
            .get(format!("{}/api/state", s.base))
            .header("Host", format!("[::1]:{port}"))
            .header("Origin", format!("http://[::1]:{port}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "mode={mode} ipv6 loopback GET /api/state");
        assert_eq!(
            s.post("/api/cards/a1/answer", json!({"text": "merge"}), None, None).await.status(),
            403,
            "mode={mode} local POST without CSRF"
        );
        assert_eq!(
            s.post("/api/cards/a1/answer", json!({"text": "merge"}), Some(&csrf), Some(&s.base)).await.status(),
            200,
            "mode={mode} local POST with CSRF"
        );
    }
}

pub(crate) fn served(route: &str) -> u16 {
    if route == "/" && !inspan::web::WEB_EMBEDDED { 503 } else { 200 }
}

pub(crate) fn pairing_config() -> Config {
    Config::from_value(json!({
        "board": {
            "remote": {
                "mode": "pairing",
                "origin": "https://board.acme.example:47732"
            }
        }
    }))
    .unwrap()
}

fn cookie_pair_from_set_cookie(header_val: &str) -> String {
    header_val.split(';').next().unwrap().trim().to_string()
}

#[test]
fn pairing_tokens_and_sessions_are_stored_hashed_and_enforce_ttls() {
    use inspan::clock::{Clock, FakeClock, iso};
    use inspan::config::RemoteOrigin;
    use inspan::pairing;
    use inspan::store::Store;

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let clock = FakeClock::at(T0);
    let origin = RemoteOrigin::parse("https://board.acme.example:47732").unwrap();

    // Mint a pairing token with a label; verify URL uses fragment and only the SHA-256 digest is stored.
    let minted = pairing::mint_pairing_token(&store, &origin, Some("Phone"), clock.now()).unwrap();
    assert_eq!(minted.url, format!("https://board.acme.example:47732/pair#{}", minted.token));
    assert_eq!(minted.label.as_deref(), Some("Phone"));
    assert_eq!(minted.ttl_seconds, 300);
    let conn = rusqlite::Connection::open(store.path()).unwrap();
    let stored_tok: String = conn.query_row("SELECT token_hash FROM pairing_tokens", [], |r| r.get(0)).unwrap();
    assert_eq!(stored_tok, pairing::hash_token(&minted.token));
    assert_ne!(stored_tok, minted.token);

    // Redeem once succeeds and produces a 30-day session storing only the SHA-256 digest.
    let (raw_session, session) =
        pairing::redeem_pairing_token(&store, &minted.token, Some("Ignored"), clock.now()).unwrap().unwrap();
    assert_eq!(session.id, "s1");
    assert_eq!(session.label.as_deref(), Some("Phone"));
    let stored_sess: String = conn.query_row("SELECT token_hash FROM board_sessions", [], |r| r.get(0)).unwrap();
    assert_eq!(stored_sess, pairing::hash_token(&raw_session));
    assert_ne!(stored_sess, raw_session);

    // Redeeming the same pairing token a second time fails.
    assert!(pairing::redeem_pairing_token(&store, &minted.token, None, clock.now()).unwrap().is_none());

    // Expired pairing token (at exact 5-minute TTL) fails.
    let exp_tok = pairing::mint_pairing_token(&store, &origin, None, clock.now()).unwrap();
    clock.advance_minutes(5);
    assert!(pairing::redeem_pairing_token(&store, &exp_tok.token, None, clock.now()).unwrap().is_none());

    // Session verifies and updates last_seen_at before 30 days, then expires at exact 30-day boundary.
    let sess_hash = pairing::hash_token(&raw_session);
    let verified = store.board_session_verify(&sess_hash, &iso(clock.now())).unwrap().unwrap();
    assert_eq!(verified.id, "s1");
    assert_eq!(verified.last_seen_at, iso(clock.now()));
    assert_eq!(store.board_sessions_active(&iso(clock.now())).unwrap().len(), 1);

    clock.set("2026-12-17T11:59:59Z");
    assert!(store.board_session_verify(&sess_hash, &iso(clock.now())).unwrap().is_some());
    clock.set("2026-12-17T12:00:00Z");
    assert!(store.board_session_verify(&sess_hash, &iso(clock.now())).unwrap().is_none());
    assert!(store.board_sessions_active(&iso(clock.now())).unwrap().is_empty());

    // QR rendering produces a non-empty Unicode matrix.
    let qr = pairing::render_qr(&minted.url).unwrap();
    assert!(qr.lines().count() > 10 && qr.contains('\u{2588}') || qr.contains('\u{2580}') || qr.contains('\u{2584}'));
}

#[tokio::test]
async fn pairing_flow_sets_secure_cookie_and_authenticates_remote_board() {
    use inspan::clock::Clock;
    use inspan::config::RemoteOrigin;
    use inspan::pairing;

    // 1. When board.remote is off, /pair and /api/pair are refused with 403.
    let off = start(H::new()).await;
    let r = off.http.get(format!("{}/pair", off.base)).header("Host", "board.acme.example:47732").send().await.unwrap();
    assert_eq!(r.status(), 403);
    let r = off
        .http
        .post(format!("{}/api/pair", off.base))
        .header("Host", "board.acme.example:47732")
        .json(&json!({"token": "anything"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let r = off.http.get(format!("{}/pair", off.base)).send().await.unwrap();
    assert_eq!(r.status(), 403);

    // 2. In pairing mode, /pair and /api/pair still enforce Host, X-Forwarded-Proto, and Origin.
    let s = start(H::build(Vec::new(), pairing_config())).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let sent = s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    let handle = sent["handle"].as_str().unwrap().to_string();
    let csrf = s.csrf();
    let origin = RemoteOrigin::parse("https://board.acme.example:47732").unwrap();

    for (label, hdrs) in [
        ("wrong host on /pair", vec![("Host", "evil.example:47732"), ("X-Forwarded-Proto", "https")]),
        ("http proto on /pair", vec![("Host", "board.acme.example:47732"), ("X-Forwarded-Proto", "http")]),
        (
            "wrong origin on /pair",
            vec![
                ("Host", "board.acme.example:47732"),
                ("X-Forwarded-Proto", "https"),
                ("Origin", "https://evil.example"),
            ],
        ),
    ] {
        let mut req = s.http.get(format!("{}/pair", s.base));
        for (k, v) in &hdrs {
            req = req.header(*k, *v);
        }
        assert_eq!(req.send().await.unwrap().status(), 403, "{label}");
    }

    // 3. Valid remote Host + https proto can load GET /pair without a session cookie, and /pair never leaks CSRF.
    let r = s
        .http
        .get(format!("{}/pair", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers().get("cache-control").and_then(|v| v.to_str().ok()), Some("no-store"));
    assert_eq!(r.headers().get("referrer-policy").and_then(|v| v.to_str().ok()), Some("no-referrer"));
    assert!(r.headers().contains_key("content-security-policy"));
    let pair_html = r.text().await.unwrap();
    assert!(pair_html.contains("/api/pair"));
    assert!(pair_html.contains("history.replaceState"));
    assert!(!pair_html.contains(&csrf), "/pair must never leak the board CSRF token");

    // 4. POST /api/pair rejects non-JSON Content-Type and bogus tokens.
    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Content-Type", "text/plain")
        .body(r#"{"token":"bogus"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 415);

    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .json(&json!({"token": "not-a-real-token"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers().get("set-cookie").is_none());

    // 5. Mint a pairing token and redeem it via POST /api/pair.
    let minted = pairing::mint_pairing_token(&s.h.app.store, &origin, Some("Phone"), s.h.clock.now()).unwrap();
    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .json(&json!({"token": minted.token}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers().get("cache-control").and_then(|v| v.to_str().ok()), Some("no-store"));
    let set_cookie = r.headers().get("set-cookie").expect("Set-Cookie header").to_str().unwrap().to_string();
    assert!(set_cookie.starts_with(&format!("{}=", pairing::SESSION_COOKIE)), "{set_cookie}");
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    assert!(set_cookie.contains("Secure"), "{set_cookie}");
    assert!(set_cookie.contains("SameSite=Strict"), "{set_cookie}");
    assert!(set_cookie.contains("Path=/"), "{set_cookie}");
    assert!(set_cookie.contains("Max-Age=2592000"), "{set_cookie}");
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert_eq!(body["session"]["id"], "s1");
    assert_eq!(body["session"]["label"], "Phone");
    let cookie = cookie_pair_from_set_cookie(&set_cookie);

    // 6. The same pairing token cannot be redeemed a second time.
    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .json(&json!({"token": minted.token}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers().get("set-cookie").is_none());

    // 7. A pairing token past its 5-minute TTL cannot be redeemed.
    let expired = pairing::mint_pairing_token(&s.h.app.store, &origin, None, s.h.clock.now()).unwrap();
    s.h.clock.advance_minutes(5);
    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .json(&json!({"token": expired.token}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // 8. With the session cookie, every remote board read route succeeds, and /mcp + /healthz stay 403.
    for route in ["/", "/api/state", &format!("/api/msg/{handle}"), "/api/contexts", "/api/new-issues", "/api/flow"] {
        let r = s
            .http
            .get(format!("{}{route}", s.base))
            .header("Host", "board.acme.example:47732")
            .header("X-Forwarded-Proto", "https")
            .header("Cookie", &cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), served(route), "paired GET {route}");
    }
    let r = s
        .http
        .get(format!("{}/api/cards/a1/context", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "a card's thread context stays loopback-only even with a valid pairing cookie");
    let r = s
        .http
        .post(format!("{}/mcp", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "/mcp stays strictly loopback-only even with a valid pairing cookie");
    let r = s
        .http
        .get(format!("{}/healthz", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "/healthz stays strictly loopback-only even with a valid pairing cookie");

    // 9. Duplicate session cookies fail closed with 401.
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", format!("{cookie}; {}=bogus", pairing::SESSION_COOKIE))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // 10. Mutating routes still require X-Inspan-CSRF even with a valid session cookie.
    let r = s
        .http
        .post(format!("{}/api/cards/a1/answer", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .json(&json!({"text": "merge"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let r = s
        .http
        .post(format!("{}/api/cards/a1/answer", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .header("X-Inspan-CSRF", &csrf)
        .json(&json!({"text": "merge"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(s.h.sent().len(), 1);

    // 11. After 30 days the session expires and remote requests return 401.
    s.h.clock.advance_minutes(30 * 24 * 60);
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn revoking_or_expiring_a_session_closes_its_open_sse_stream_and_cuts_off_api() {
    use inspan::clock::{Clock, iso};
    use inspan::config::RemoteOrigin;
    use inspan::pairing;

    let s = start(H::build(Vec::new(), pairing_config())).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let origin = RemoteOrigin::parse("https://board.acme.example:47732").unwrap();

    let pair = |label: &'static str| {
        let minted = pairing::mint_pairing_token(&s.h.app.store, &origin, Some(label), s.h.clock.now()).unwrap();
        let (raw_session, sess) =
            pairing::redeem_pairing_token(&s.h.app.store, &minted.token, None, s.h.clock.now()).unwrap().unwrap();
        (sess, format!("{}={raw_session}", pairing::SESSION_COOKIE))
    };
    let (sess1, cookie1) = pair("Phone");
    let (sess2, cookie2) = pair("Laptop");

    let mut sse1 = s
        .http
        .get(format!("{}/api/events", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie1)
        .send()
        .await
        .unwrap();
    assert_eq!(sse1.status(), 200);
    let first1 = tokio::time::timeout(Duration::from_secs(5), sse1.chunk()).await.unwrap().unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first1).contains("event: state"));

    let mut sse2 = s
        .http
        .get(format!("{}/api/events", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie2)
        .send()
        .await
        .unwrap();
    assert_eq!(sse2.status(), 200);
    let first2 = tokio::time::timeout(Duration::from_secs(5), sse2.chunk()).await.unwrap().unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first2).contains("event: state"));

    // Revoke session 1 directly in store.db (as `inspan board revoke` does from another process).
    assert!(s.h.app.store.board_session_revoke(sess1.seq, &iso(s.h.clock.now())).unwrap());

    // Session 1's API access fails immediately with 401.
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie1)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // Session 1's open SSE stream closes cleanly without sending new state.
    let closed1 = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = sse1.chunk().await.unwrap() {
            let text = String::from_utf8_lossy(&chunk);
            assert!(!text.contains("event: state"), "revoked stream received state: {text}");
        }
    })
    .await;
    assert!(closed1.is_ok(), "revoked SSE stream stayed open");

    // Session 2 is unaffected and receives new state events.
    s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    let next2 = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let chunk = sse2.chunk().await.unwrap().expect("active stream closed early");
            let text = String::from_utf8_lossy(&chunk);
            if text.contains("event: state") {
                break text.into_owned();
            }
        }
    })
    .await;
    assert!(next2.is_ok(), "active session 2 did not receive state event");

    // Expiring session 2 closes its open SSE stream and cuts off API access.
    assert_eq!(sess2.id, "s2");
    s.h.clock.advance_minutes(30 * 24 * 60 + 1);
    let closed2 = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = sse2.chunk().await.unwrap() {
            let text = String::from_utf8_lossy(&chunk);
            assert!(!text.contains("event: state"), "expired stream received state: {text}");
        }
    })
    .await;
    assert!(closed2.is_ok(), "expired SSE stream stayed open");
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie2)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}

pub(crate) fn tailscale_config(allow_users: Option<Vec<&str>>, require_pairing: bool) -> Config {
    let mut remote = serde_json::Map::new();
    remote.insert("mode".into(), json!("tailscale"));
    remote.insert("origin".into(), json!("https://box.acme.ts.net:47732"));
    if let Some(users) = allow_users {
        remote.insert("allowUsers".into(), json!(users));
    }
    if require_pairing {
        remote.insert("requirePairing".into(), json!(true));
    }
    Config::from_value(json!({"board": {"remote": Value::Object(remote)}})).unwrap()
}

#[test]
fn board_remote_config_validates_tailscale_allow_users_and_require_pairing() {
    let cfg = tailscale_config(Some(vec!["alice@acme.example", "bob@acme.example"]), true);
    let (remote, origin) = cfg.board.active_remote_config().unwrap();
    assert_eq!(remote.allow_users, vec!["alice@acme.example", "bob@acme.example"]);
    assert!(remote.require_pairing);
    assert!(remote.pairing_enabled());
    assert_eq!(origin.canonical(), "https://box.acme.ts.net:47732");

    let no_pair = tailscale_config(None, false);
    let (remote, _) = no_pair.board.active_remote_config().unwrap();
    assert!(remote.allow_users.is_empty());
    assert!(!remote.require_pairing);
    assert!(!remote.pairing_enabled());

    for bad in [
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732", "allowUsers": [""]}}}),
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732", "allowUsers": [" alice@acme.example"]}}}),
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732", "allowUsers": ["alice bob"]}}}),
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732", "allowUsers": ["alice\n@acme.example"]}}}),
    ] {
        assert!(Config::from_value(bad.clone()).is_err(), "expected invalid config: {bad}");
    }
}

#[tokio::test]
async fn tailscale_mode_authenticates_host_login_and_allow_users() {
    // 1. Default allowUsers: admits the host's own Tailscale login (case-insensitive), refuses others.
    let h = H::build(Vec::new(), tailscale_config(None, false));
    h.tailscale.set_host_login("alice@acme.example");
    let s = start(h).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    let sent = s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    let handle = sent["handle"].as_str().unwrap().to_string();
    let csrf = s.csrf();

    // Host login gets into every board read route and mutating route (with CSRF).
    for route in ["/", "/api/state", &format!("/api/msg/{handle}"), "/api/contexts", "/api/new-issues", "/api/flow"] {
        let r = s
            .http
            .get(format!("{}{route}", s.base))
            .header("Host", "box.acme.ts.net:47732")
            .header("X-Forwarded-Proto", "https")
            .header("Tailscale-User-Login", "ALICE@ACME.EXAMPLE")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), served(route), "host login GET {route}");
    }
    let mut sse = s
        .http
        .get(format!("{}/api/events", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), 200);
    let first = tokio::time::timeout(Duration::from_secs(5), sse.chunk()).await.unwrap().unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).contains("event: state"));
    drop(sse);

    // Mutating route still requires CSRF even for an allowed Tailscale user.
    let r = s
        .http
        .post(format!("{}/api/cards/a1/answer", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .json(&json!({"text": "merge"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let r = s
        .http
        .post(format!("{}/api/cards/a1/answer", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .header("X-Inspan-CSRF", &csrf)
        .json(&json!({"text": "merge"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // Another Tailscale login is refused with 403; missing/empty/duplicate login is refused with 401.
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "bob@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .header("Tailscale-User-Login", "bob@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // /pair is disabled when requirePairing is false, and /mcp + /healthz remain loopback-only.
    let r = s
        .http
        .get(format!("{}/pair", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let r = s
        .http
        .post(format!("{}/mcp", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let r = s
        .http
        .get(format!("{}/healthz", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // 2. Explicit allowUsers overrides host login.
    let h2 = H::build(Vec::new(), tailscale_config(Some(vec!["bob@acme.example"]), false));
    h2.tailscale.set_host_login("alice@acme.example");
    let s2 = start(h2).await;

    let r = s2
        .http
        .get(format!("{}/api/state", s2.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "bob@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    let r = s2
        .http
        .get(format!("{}/api/state", s2.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
}

#[tokio::test]
async fn tailscale_header_grants_nothing_when_tailscale_mode_is_off() {
    // 1. Mode "off": Tailscale-User-Login is refused with 403 even when matching host login.
    let h_off = H::new();
    h_off.tailscale.set_host_login("alice@acme.example");
    let s_off = start(h_off).await;
    let r = s_off
        .http
        .get(format!("{}/api/state", s_off.base))
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // 2. Mode "pairing": Tailscale-User-Login does not bypass pairing cookie auth (returns 401).
    let h_pair = H::build(Vec::new(), pairing_config());
    h_pair.tailscale.set_host_login("alice@acme.example");
    let s_pair = start(h_pair).await;
    let r = s_pair
        .http
        .get(format!("{}/api/state", s_pair.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn tailscale_mode_with_require_pairing_layers_cookie_auth() {
    use inspan::clock::{Clock, iso};
    use inspan::config::RemoteOrigin;
    use inspan::pairing;

    let h = H::build(Vec::new(), tailscale_config(None, true));
    h.tailscale.set_host_login("alice@acme.example");
    let s = start(h).await;
    let origin = RemoteOrigin::parse("https://box.acme.ts.net:47732").unwrap();

    // 1. Allowed Tailscale user without pairing cookie gets 401 on board routes.
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // 2. Disallowed Tailscale user is refused on GET /pair and POST /api/pair before consuming tokens.
    let minted = pairing::mint_pairing_token(&s.h.app.store, &origin, Some("Phone"), s.h.clock.now()).unwrap();
    let r = s
        .http
        .get(format!("{}/pair", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "bob@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "bob@acme.example")
        .json(&json!({"token": minted.token}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // Direct loopback also cannot consume the pairing token.
    let r = s.http.post(format!("{}/api/pair", s.base)).json(&json!({"token": minted.token})).send().await.unwrap();
    assert_eq!(r.status(), 403);

    // 3. Allowed Tailscale user can load /pair and redeem the untouched token for a session cookie.
    let r = s
        .http
        .get(format!("{}/pair", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    let r = s
        .http
        .post(format!("{}/api/pair", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .json(&json!({"token": minted.token}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let set_cookie = r.headers().get("set-cookie").unwrap().to_str().unwrap().to_string();
    let cookie = cookie_pair_from_set_cookie(&set_cookie);

    // 4. Both allowed Tailscale login and valid cookie -> 200; wrong login even with valid cookie -> 403.
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "bob@acme.example")
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // 5. Revoking the session cuts off access (401) even with valid Tailscale-User-Login.
    assert!(s.h.app.store.board_session_revoke(1, &iso(s.h.clock.now())).unwrap());
    let r = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn healthz_reports_remote_board_state_and_stays_loopback_only() {
    use inspan::clock::Clock;
    use inspan::config::RemoteOrigin;
    use inspan::pairing;

    // 1. Default off mode.
    let s_off = start(H::new()).await;
    let v: Value = s_off.http.get(format!("{}/healthz", s_off.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["remote"]["mode"], "off");
    assert_eq!(v["remote"]["enabled"], false);
    assert_eq!(v["remote"]["origin"], Value::Null);
    assert_eq!(v["remote"]["activeSessions"], 0);

    // 2. Tailscale mode with host login and an active pairing session.
    let h = H::build(Vec::new(), tailscale_config(None, true));
    h.tailscale.set_host_login("alice@acme.example");
    let origin = RemoteOrigin::parse("https://box.acme.ts.net:47732").unwrap();
    let minted = pairing::mint_pairing_token(&h.app.store, &origin, Some("Phone"), h.clock.now()).unwrap();
    assert!(pairing::redeem_pairing_token(&h.app.store, &minted.token, None, h.clock.now()).unwrap().is_some());
    let s = start(h).await;

    let v: Value = s.http.get(format!("{}/healthz", s.base)).send().await.unwrap().json().await.unwrap();
    assert_eq!(v["remote"]["mode"], "tailscale");
    assert_eq!(v["remote"]["enabled"], true);
    assert_eq!(v["remote"]["origin"], "https://box.acme.ts.net:47732");
    assert_eq!(v["remote"]["requirePairing"], true);
    assert_eq!(v["remote"]["allowUsers"], json!(["alice@acme.example"]));
    assert_eq!(v["remote"]["allowUsersSource"], "tailscale");
    assert_eq!(v["remote"]["hostLogin"], "alice@acme.example");
    assert_eq!(v["remote"]["tailscaleError"], Value::Null);
    assert_eq!(v["remote"]["activeSessions"], 1);

    // Loopback isolation still holds on /healthz.
    let r = s
        .http
        .get(format!("{}/healthz", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
}

#[test]
fn doctor_reports_tailscale_serve_cert_origin_and_config_drift() {
    use inspan::doctor;
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::{ServeStatus, TailscaleStatus, parse_serve_status_json};

    let clean_serve = || -> ServeStatus {
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": {
                        "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } }
                    }
                }
            })
            .to_string(),
        )
        .unwrap()
    };

    let cfg = tailscale_config(None, false);
    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(clean_serve());

    let matching_health = json!({
        "remote": {
            "mode": "tailscale",
            "origin": "https://box.acme.ts.net:47732",
            "requirePairing": false,
            "allowUsers": ["alice@acme.example"],
            "allowUsersSource": "tailscale"
        }
    });

    // 1. Clean state: zero problems, zero warnings.
    let f = doctor::remote_board(Some(&cfg), 47731, Some(&matching_health), &ts);
    assert!(f.problems.is_empty(), "{:?}", f.problems);
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);

    // 2. Service vs config drift (running service still off, or older binary without `remote`).
    let stale_health = json!({"remote": {"mode": "off", "origin": null, "requirePairing": false}});
    let f = doctor::remote_board(Some(&cfg), 47731, Some(&stale_health), &ts);
    assert!(f.problems.iter().any(|p| p.contains("restart inspan")), "{:?}", f.problems);

    let legacy_health = json!({"version": "0.6.0", "t3": {"connected": true}});
    let f = doctor::remote_board(Some(&cfg), 47731, Some(&legacy_health), &ts);
    assert!(
        f.problems.iter().any(|p| p.contains("does not report remote status") && p.contains("restart inspan")),
        "{:?}",
        f.problems
    );

    // 3. Missing CLI.
    ts.set_missing();
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(f.problems.iter().any(|p| p.contains("tailscale CLI was not found")), "{:?}", f.problems);

    // 4. Tailscale stopped, wrong DNSName, missing cert domain, missing host login.
    ts.set_status(TailscaleStatus {
        backend_state: Some("Stopped".into()),
        dns_name: Some("other.acme.ts.net".into()),
        cert_domains: vec![],
        host_login: None,
        ipv4: None,
    });
    ts.set_serve_status(ServeStatus::default());
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(f.problems.iter().any(|p| p.contains("not running")), "{:?}", f.problems);
    assert!(f.problems.iter().any(|p| p.contains("does not match")), "{:?}", f.problems);
    assert!(f.problems.iter().any(|p| p.contains("HTTPS certificates are not enabled")), "{:?}", f.problems);
    assert!(f.problems.iter().any(|p| p.contains("allowUsers is empty")), "{:?}", f.problems);
    assert!(f.problems.iter().any(|p| p.contains("not serving https://box.acme.ts.net:47732")), "{:?}", f.problems);

    // 5. Wrong backend proxy port + Funnel enabled.
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": {
                        "Handlers": { "/": { "Proxy": "http://127.0.0.1:9999" } }
                    }
                },
                "AllowFunnel": { "box.acme.ts.net:47732": true }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(f.problems.iter().any(|p| p.contains("http://127.0.0.1:9999")), "{:?}", f.problems);
    assert!(f.problems.iter().any(|p| p.contains("Tailscale Funnel is enabled")), "{:?}", f.problems);

    // 6. Config off while Tailscale Serve still exposes local port -> drift problem.
    let off_cfg = Config::default();
    ts.set_serve_status(clean_serve());
    let f = doctor::remote_board(Some(&off_cfg), 47731, None, &ts);
    assert!(f.problems.iter().any(|p| p.contains("board.remote is off")), "{:?}", f.problems);

    // 7. Config off and no Serve routes -> clean even when Tailscale is installed.
    ts.set_serve_status(ServeStatus::default());
    let f = doctor::remote_board(Some(&off_cfg), 47731, None, &ts);
    assert!(f.problems.is_empty(), "{:?}", f.problems);
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);

    // 8. Mount overriding a board route (e.g. /api/state) is flagged while unrelated mount (/files) is allowed.
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": {
                        "Handlers": {
                            "/": { "Proxy": "http://127.0.0.1:47731" },
                            "/files": { "Path": "/srv/files" }
                        }
                    }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(f.problems.is_empty(), "unrelated /files mount should be allowed: {:?}", f.problems);

    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": {
                        "Handlers": {
                            "/": { "Proxy": "http://127.0.0.1:47731" },
                            "/api/state": { "Text": "override" }
                        }
                    }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(
        f.problems.iter().any(|p| p.contains("/api/state") && p.contains("intercepts board routes")),
        "{:?}",
        f.problems
    );

    // 9. Foreground-only raw TCP forwarder in `serve status --json` is detected by doctor.
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "Foreground": {
                    "sess-1": {
                        "TCP": { "9000": { "TCPForward": "127.0.0.1:47731" } }
                    }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let f = doctor::remote_board(Some(&off_cfg), 47731, None, &ts);
    assert!(f.problems.iter().any(|p| p.contains("raw TCP port 9000")), "{:?}", f.problems);

    // 10. Funnel on an additional board listener (8443) is flagged as a problem while a tailnet-only
    //     alternate listener stays a warning.
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true }, "8443": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } },
                    "box.acme.ts.net:8443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } }
                },
                "AllowFunnel": { "box.acme.ts.net:8443": true }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(
        f.problems.iter().any(|p| p.contains("Tailscale Funnel is enabled for box.acme.ts.net:8443")),
        "{:?}",
        f.problems
    );

    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true }, "8443": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } },
                    "box.acme.ts.net:8443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(f.problems.is_empty(), "{:?}", f.problems);
    assert!(f.warnings.iter().any(|w| w.contains("box.acme.ts.net:8443")), "{:?}", f.warnings);
}

#[tokio::test]
async fn tailscale_sse_stream_closes_when_host_login_is_no_longer_authorized() {
    let h = H::build(Vec::new(), tailscale_config(None, false));
    h.tailscale.set_host_login("alice@acme.example");
    let s = start(h).await;
    join_board(&s.h, TICKET, "widgets#41").await;

    let mut sse = s
        .http
        .get(format!("{}/api/events", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), 200);
    let first = tokio::time::timeout(Duration::from_secs(5), sse.chunk()).await.unwrap().unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).contains("event: state"));

    // Host login changes to another user: open SSE stream closes cleanly without delivering new state.
    s.h.tailscale.set_host_login("bob@acme.example");
    s.h.wf(TICKET, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = sse.chunk().await.unwrap() {
            let text = String::from_utf8_lossy(&chunk);
            assert!(!text.contains("event: state"), "unauthorized tailscale stream received state: {text}");
        }
    })
    .await;
    assert!(closed.is_ok(), "tailscale SSE stream stayed open after host login changed");
}

#[test]
fn expose_and_unexpose_drive_tailscale_serve_and_config() {
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::{
        DEFAULT_HTTPS_PORT, ExposeOptions, expose_tailscale, parse_serve_status_json, unexpose_board,
    };

    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    std::fs::write(&cfg_path, json!({"board": {"settleAfterHours": 48}}).to_string()).unwrap();

    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");

    // 1. Refuse to overwrite a port already serving a different target (e.g. T3 Code on :443).
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "443": { "HTTPS": true } },
                "Web": { "box.acme.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:3773" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let err = expose_tailscale(
        &ts,
        &cfg_path,
        &ExposeOptions { https_port: 443, local_port: 47731, allow_users: vec![], require_pairing: false },
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("already in use"), "{err:#}");

    // 2. Expose on default 47732 preserves existing config keys and calls `tailscale serve`.
    let report = expose_tailscale(
        &ts,
        &cfg_path,
        &ExposeOptions {
            https_port: DEFAULT_HTTPS_PORT,
            local_port: 47731,
            allow_users: vec!["bob@acme.example".into()],
            require_pairing: true,
        },
    )
    .unwrap();
    assert_eq!(report.origin, "https://box.acme.ts.net:47732");
    assert_eq!(report.host_login.as_deref(), Some("alice@acme.example"));
    assert_eq!(report.allow_users, vec!["bob@acme.example"]);
    assert!(report.require_pairing);
    assert!(ts.calls().iter().any(|c| c == "serve --bg --https=47732 http://127.0.0.1:47731"));

    let loaded = Config::load(&cfg_path).unwrap();
    assert_eq!(loaded.board.settle_after_hours, 48);
    let (remote, origin) = loaded.board.active_remote_config().unwrap();
    assert_eq!(remote.mode, inspan::config::RemoteMode::Tailscale);
    assert_eq!(origin.canonical(), "https://box.acme.ts.net:47732");
    assert_eq!(remote.allow_users, vec!["bob@acme.example"]);
    assert!(remote.require_pairing);

    // 3. Unexpose only removes mounts targeting the board using exact --set-path, preserving unrelated mounts.
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:47732": {
                        "Handlers": {
                            "/": { "Proxy": "http://127.0.0.1:47731" },
                            "/other": { "Proxy": "http://127.0.0.1:9000" }
                        }
                    }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let un = unexpose_board(&ts, &cfg_path, None, 47731).unwrap();
    assert_eq!(un.previous_mode, "tailscale");
    assert_eq!(un.disabled_tailscale_ports, vec![47732]);
    assert!(un.config_updated);
    assert!(ts.calls().iter().any(|c| c == "serve --https=47732 --set-path=/ off"));
    assert!(!ts.calls().iter().any(|c| c.contains("/other")));

    let loaded_after = Config::load(&cfg_path).unwrap();
    assert_eq!(loaded_after.board.settle_after_hours, 48);
    assert!(loaded_after.board.active_remote().is_none());

    // 4. Unexpose succeeds and turns off config even when the Serve handler was already removed
    //    (without calling `off` on an absent route).
    std::fs::write(
        &cfg_path,
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732"}}}).to_string(),
    )
    .unwrap();
    ts.set_serve_status(inspan::tailscale::ServeStatus::default());
    ts.set_disable_error(Some("error: handler does not exist"));
    let un_absent = unexpose_board(&ts, &cfg_path, None, 47731).unwrap();
    assert_eq!(un_absent.previous_mode, "tailscale");
    assert!(un_absent.disabled_tailscale_ports.is_empty());
    assert!(un_absent.config_updated);
    assert!(Config::load(&cfg_path).unwrap().board.active_remote().is_none());

    // 5. Explicit --https-port refuses to remove a port serving an unrelated target.
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "443": { "HTTPS": true } },
                "Web": { "box.acme.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:3773" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let err = unexpose_board(&ts, &cfg_path, Some(443), 47731).unwrap_err();
    assert!(format!("{err:#}").contains("unrelated handler"), "{err:#}");

    // 6. Renamed-node protection: a stale route under an old hostname never triggers `off`
    //    against an unrelated route at the same port/path on the current hostname.
    std::fs::write(
        &cfg_path,
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732"}}}).to_string(),
    )
    .unwrap();
    ts.set_disable_error(None);
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": {
                    "old-box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } },
                    "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:9000" } } }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let calls_before_rename = ts.calls().len();
    let un_renamed = unexpose_board(&ts, &cfg_path, None, 47731).unwrap();
    assert!(un_renamed.disabled_tailscale_ports.is_empty());
    assert!(!ts.calls()[calls_before_rename..].iter().any(|c| c.ends_with(" off")));

    // 7. In Tailscale mode, a missing CLI or a --https-port override that leaves the configured route live
    //    returns an error and preserves board.remote in config.json.
    std::fs::write(
        &cfg_path,
        json!({"board": {"remote": {"mode": "tailscale", "origin": "https://box.acme.ts.net:47732"}}}).to_string(),
    )
    .unwrap();
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": { "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let err = unexpose_board(&ts, &cfg_path, Some(48000), 47731).unwrap_err();
    assert!(format!("{err:#}").contains("port 47732"), "{err:#}");
    assert!(Config::load(&cfg_path).unwrap().board.active_remote().is_some(), "config must stay intact on error");

    ts.set_missing();
    let err = unexpose_board(&ts, &cfg_path, None, 47731).unwrap_err();
    assert!(format!("{err:#}").contains("not found"), "{err:#}");
    assert!(
        Config::load(&cfg_path).unwrap().board.active_remote().is_some(),
        "config must stay intact when CLI missing"
    );

    // 8. If the configured port drifted to HTTP-only while still proxying to the board, unexpose fails
    //    and preserves config.json both with default arguments and with a different --https-port.
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTP": true } },
                "Web": { "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let err = unexpose_board(&ts, &cfg_path, None, 47731).unwrap_err();
    assert!(format!("{err:#}").contains("plain HTTP"), "{err:#}");
    assert!(format!("{err:#}").contains("tailscale serve --http=47732 --set-path=/ off"), "{err:#}");
    assert!(Config::load(&cfg_path).unwrap().board.active_remote().is_some());
    let err = unexpose_board(&ts, &cfg_path, Some(48000), 47731).unwrap_err();
    assert!(format!("{err:#}").contains("plain HTTP"), "{err:#}");
    assert!(format!("{err:#}").contains("tailscale serve --http=47732 --set-path=/ off"), "{err:#}");
    assert!(Config::load(&cfg_path).unwrap().board.active_remote().is_some());

    // A mount path containing spaces is shell-quoted in the suggested removal command.
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTP": true } },
                "Web": { "box.acme.ts.net:47732": { "Handlers": { "/team board": { "Proxy": "http://127.0.0.1:47731" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let err = unexpose_board(&ts, &cfg_path, None, 47731).unwrap_err();
    assert!(format!("{err:#}").contains("tailscale serve --http=47732 --set-path='/team board' off"), "{err:#}");
    assert!(Config::load(&cfg_path).unwrap().board.active_remote().is_some());

    // 9. Re-exposing over an existing working board route does not roll back that route if config write fails.
    let bad_cfg_dir = dir.path().join("bad-cfg-dir");
    std::fs::create_dir_all(&bad_cfg_dir).unwrap();
    ts.set_host_login("alice@acme.example");
    ts.set_disable_error(None);
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "47732": { "HTTPS": true } },
                "Web": { "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let calls_before = ts.calls().len();
    assert!(
        expose_tailscale(
            &ts,
            &bad_cfg_dir,
            &ExposeOptions {
                https_port: DEFAULT_HTTPS_PORT,
                local_port: 47731,
                allow_users: vec![],
                require_pairing: false
            },
        )
        .is_err()
    );
    let calls_after = ts.calls();
    assert!(
        !calls_after[calls_before..].iter().any(|c| c.ends_with(" off")),
        "must not disable pre-existing working route: {:?}",
        &calls_after[calls_before..]
    );
}

#[test]
fn expose_reuses_an_existing_board_root_route_without_a_serve_write() {
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::{DEFAULT_HTTPS_PORT, ExposeOptions, expose_tailscale, parse_serve_status_json};

    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    std::fs::write(&cfg_path, json!({"board": {"settleAfterHours": 48}}).to_string()).unwrap();

    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "8443": { "HTTPS": true }, "47732": { "HTTPS": true } },
                "Web": {
                    "box.acme.ts.net:8443": { "Handlers": { "/": { "Path": "/srv/widgets" } } },
                    "box.acme.ts.net:47732": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    ts.set_enable_error(Some(
        "`tailscale serve --bg --https=47732 http://127.0.0.1:47731` failed: 401 Unauthorized: must be root, \
         or be an operator and able to run 'sudo tailscale' to serve a path or Unix socket",
    ));

    let report = expose_tailscale(
        &ts,
        &cfg_path,
        &ExposeOptions {
            https_port: DEFAULT_HTTPS_PORT,
            local_port: 47731,
            allow_users: vec![],
            require_pairing: false,
        },
    )
    .unwrap();
    assert_eq!(report.origin, "https://box.acme.ts.net:47732");
    assert!(!ts.calls().iter().any(|c| c.starts_with("serve --")), "no serve write expected: {:?}", ts.calls());

    let loaded = Config::load(&cfg_path).unwrap();
    assert_eq!(loaded.board.settle_after_hours, 48);
    let (remote, origin) = loaded.board.active_remote_config().unwrap();
    assert_eq!(remote.mode, inspan::config::RemoteMode::Tailscale);
    assert_eq!(origin.canonical(), "https://box.acme.ts.net:47732");
}

fn plain_http_squatter() -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut conn in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let _ = conn.read(&mut buf);
            let _ = conn.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    port
}

#[test]
fn expose_fails_when_a_plain_http_listener_holds_the_serve_https_port() {
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::{ExposeOptions, ListenerOwner, expose_tailscale};

    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    std::fs::write(&cfg_path, json!({"board": {"settleAfterHours": 48}}).to_string()).unwrap();
    let port = plain_http_squatter();

    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");
    ts.set_ipv4(Some(std::net::Ipv4Addr::LOCALHOST));
    let opts = ExposeOptions { https_port: port, local_port: 47731, allow_users: vec![], require_pairing: false };

    let err = format!("{:#}", expose_tailscale(&ts, &cfg_path, &opts).unwrap_err());
    assert!(err.contains(&format!("127.0.0.1:{port} answers")), "{err}");
    assert!(err.contains("something other than TLS"), "{err}");
    assert!(err.contains("stop the other process"), "{err}");
    assert!(err.contains("rerun `inspan board expose --tailscale`"), "{err}");
    assert_eq!(
        ts.calls().iter().filter(|c| c.starts_with("serve --")).collect::<Vec<_>>(),
        vec![
            &format!("serve --bg --https={port} http://127.0.0.1:47731"),
            &format!("serve --https={port} --set-path=/ off")
        ]
    );
    assert!(Config::load(&cfg_path).unwrap().board.active_remote_config().is_none());

    ts.set_listener_owner(Some(ListenerOwner { pid: 4242, name: "widget-proxy".into() }));
    let err = format!("{:#}", expose_tailscale(&ts, &cfg_path, &opts).unwrap_err());
    assert!(err.contains("belongs to widget-proxy (pid 4242), not tailscaled"), "{err}");
    assert!(err.contains("rerun `inspan board expose --tailscale`"), "{err}");
}

#[test]
fn expose_reapplies_an_existing_board_route_when_its_ipv4_listener_is_not_tailscaled() {
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::{ExposeOptions, expose_tailscale, parse_serve_status_json};

    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    std::fs::write(&cfg_path, json!({"board": {"settleAfterHours": 48}}).to_string()).unwrap();
    let port = plain_http_squatter();

    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");
    ts.set_ipv4(Some(std::net::Ipv4Addr::LOCALHOST));
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { port.to_string(): { "HTTPS": true } },
                "Web": {
                    format!("box.acme.ts.net:{port}"): { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );
    let opts = ExposeOptions { https_port: port, local_port: 47731, allow_users: vec![], require_pairing: false };

    let err = format!("{:#}", expose_tailscale(&ts, &cfg_path, &opts).unwrap_err());
    assert!(err.contains("something other than TLS"), "{err}");
    assert_eq!(
        ts.calls().iter().filter(|c| c.starts_with("serve --")).collect::<Vec<_>>(),
        vec![&format!("serve --bg --https={port} http://127.0.0.1:47731")],
        "the existing route is re-applied and never removed"
    );
    assert!(Config::load(&cfg_path).unwrap().board.active_remote_config().is_none());
}

#[test]
fn doctor_reports_a_plain_http_listener_on_the_serve_https_port() {
    use inspan::doctor;
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::parse_serve_status_json;

    let port = plain_http_squatter();
    let cfg = Config::from_value(json!({
        "board": {"remote": {"mode": "tailscale", "origin": format!("https://box.acme.ts.net:{port}")}}
    }))
    .unwrap();
    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { port.to_string(): { "HTTPS": true } },
                "Web": {
                    format!("box.acme.ts.net:{port}"): { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47731" } } }
                }
            })
            .to_string(),
        )
        .unwrap(),
    );

    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(f.problems.is_empty(), "no IPv4 address, no probe: {:?}", f.problems);

    ts.set_ipv4(Some(std::net::Ipv4Addr::LOCALHOST));
    let f = doctor::remote_board(Some(&cfg), 47731, None, &ts);
    assert!(
        f.problems.iter().any(|p| p.starts_with("remote: ")
            && p.contains("something other than TLS")
            && p.contains("rerun `inspan board expose --tailscale`")),
        "{:?}",
        f.problems
    );
}

#[test]
fn expose_explains_a_root_only_serve_handler_when_the_write_is_refused() {
    use inspan::fake::FakeTailscale;
    use inspan::tailscale::{DEFAULT_HTTPS_PORT, ExposeOptions, expose_tailscale, parse_serve_status_json};

    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    std::fs::write(&cfg_path, json!({"board": {"settleAfterHours": 48}}).to_string()).unwrap();

    let ts = FakeTailscale::default();
    ts.set_host_login("alice@acme.example");
    ts.set_serve_status(
        parse_serve_status_json(
            &json!({
                "TCP": { "8443": { "HTTPS": true } },
                "Web": { "box.acme.ts.net:8443": { "Handlers": { "/": { "Path": "/srv/widgets" } } } }
            })
            .to_string(),
        )
        .unwrap(),
    );
    ts.set_enable_error(Some(
        "`tailscale serve --bg --https=47732 http://127.0.0.1:47731` failed: 401 Unauthorized: must be root, \
         or be an operator and able to run 'sudo tailscale' to serve a path or Unix socket",
    ));

    let err = expose_tailscale(
        &ts,
        &cfg_path,
        &ExposeOptions {
            https_port: DEFAULT_HTTPS_PORT,
            local_port: 47731,
            allow_users: vec![],
            require_pairing: false,
        },
    )
    .unwrap_err();
    let msg = format!("{err:#}");
    assert!(ts.calls().iter().any(|c| c == "serve --bg --https=47732 http://127.0.0.1:47731"));
    assert!(msg.contains("box.acme.ts.net:8443/ -> path /srv/widgets"), "{msg}");
    assert!(msg.contains("sudo tailscale serve --bg --https=47732 http://127.0.0.1:47731"), "{msg}");
    assert!(msg.contains("rerun the same `inspan board expose --tailscale` command"), "{msg}");
    assert!(!msg.contains("set --operator"), "{msg}");
    assert!(Config::load(&cfg_path).unwrap().board.active_remote().is_none());
}

#[tokio::test]
async fn remote_open_endpoint_is_refused_server_side_in_both_pairing_and_tailscale_modes() {
    use inspan::clock::Clock;
    use inspan::config::RemoteOrigin;
    use inspan::pairing;

    // 1. Pairing mode: authenticated remote POST /api/open is refused with 403, while direct loopback works.
    let s = start(H::build(Vec::new(), pairing_config())).await;
    s.h.desktop.running.store(true, std::sync::atomic::Ordering::SeqCst);
    let origin = RemoteOrigin::parse("https://board.acme.example:47732").unwrap();
    let minted = pairing::mint_pairing_token(&s.h.app.store, &origin, Some("Phone"), s.h.clock.now()).unwrap();
    let (raw_session, _) =
        pairing::redeem_pairing_token(&s.h.app.store, &minted.token, None, s.h.clock.now()).unwrap().unwrap();
    let cookie = format!("{}={raw_session}", pairing::SESSION_COOKIE);
    let csrf = s.csrf();

    let r = s
        .http
        .post(format!("{}/api/open", s.base))
        .header("Host", "board.acme.example:47732")
        .header("Origin", "https://board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Cookie", &cookie)
        .header("X-Inspan-CSRF", &csrf)
        .json(&json!({"link": THREAD_LINK}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(s.h.desktop.opened.lock().unwrap().is_empty(), "remote /api/open must never open desktop app");

    // Direct loopback still opens the desktop app.
    let local = s.post("/api/open", json!({"link": THREAD_LINK}), Some(&csrf), Some(&s.base)).await;
    assert_eq!(local.status(), 200);
    assert_eq!(local.json::<Value>().await.unwrap(), json!({"opened": true}));
    assert_eq!(*s.h.desktop.opened.lock().unwrap(), [APP_LINK]);

    // 2. Tailscale mode: authenticated remote POST /api/open is refused with 403.
    let h = H::build(Vec::new(), tailscale_config(None, false));
    h.tailscale.set_host_login("alice@acme.example");
    h.desktop.running.store(true, std::sync::atomic::Ordering::SeqCst);
    let ts = start(h).await;
    let ts_csrf = ts.csrf();

    let r = ts
        .http
        .post(format!("{}/api/open", ts.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("Origin", "https://box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .header("X-Inspan-CSRF", &ts_csrf)
        .json(&json!({"link": THREAD_LINK}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(ts.h.desktop.opened.lock().unwrap().is_empty());
}

#[tokio::test]
async fn remote_html_navigation_without_auth_returns_signin_or_denied_screen() {
    // 1. Pairing mode: browser Accept: text/html gets 401 HTML sign-in screen with no CSRF leak.
    let sp = start(H::build(Vec::new(), pairing_config())).await;
    join_board(&sp.h, TICKET, "widgets#41").await;
    let csrf = sp.csrf();

    let missing_html = sp
        .http
        .get(format!("{}/", sp.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .send()
        .await
        .unwrap();
    assert_eq!(missing_html.status(), 401);
    assert!(missing_html.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    assert_eq!(missing_html.headers()["cache-control"], "no-store");
    assert!(missing_html.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    let body = missing_html.text().await.unwrap();
    assert!(body.contains("inspan board pair"), "{body}");
    assert!(body.contains(r#"href="/pair""#), "{body}");
    assert!(!body.contains(&csrf), "auth page must never leak CSRF");
    assert!(!body.contains("widgets#41"), "auth page must never leak board data");

    // Revoked/invalid cookie gets expired/revoked copy.
    let expired_html = sp
        .http
        .get(format!("{}/", sp.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Accept", "text/html")
        .header("Cookie", format!("{}=stale-token", inspan::pairing::SESSION_COOKIE))
        .send()
        .await
        .unwrap();
    assert_eq!(expired_html.status(), 401);
    let body = expired_html.text().await.unwrap();
    assert!(body.contains("Session expired or revoked"), "{body}");
    assert!(body.contains(r#"href="/pair""#), "{body}");
    assert!(!body.contains(&csrf));

    for path in ["/v2", "/v2/"] {
        let v2_html = sp
            .http
            .get(format!("{}{path}", sp.base))
            .header("Host", "board.acme.example:47732")
            .header("X-Forwarded-Proto", "https")
            .header("Accept", "text/html")
            .send()
            .await
            .unwrap();
        assert_eq!(v2_html.status(), 401, "{path}");
        let body = v2_html.text().await.unwrap();
        assert!(body.contains(r#"href="/pair">Open pairing page"#), "{path}: {body}");
        assert!(body.contains(r#"href="/">Try again"#), "{path}: {body}");
        assert!(body.contains("scan the QR code or open the pairing link"), "{path}: {body}");
        assert!(!body.contains("next="), "{path}: {body}");
        assert!(!body.contains(&csrf), "{path}");
    }

    // Non-HTML Accept (or q=0) still returns JSON with structured auth metadata.
    let json_resp = sp
        .http
        .get(format!("{}/", sp.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Accept", "text/html;q=0, application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(json_resp.status(), 401);
    assert!(json_resp.headers()["content-type"].to_str().unwrap().starts_with("application/json"));
    let j: Value = json_resp.json().await.unwrap();
    assert_eq!(j["auth"]["kind"], "pairing");
    assert_eq!(j["auth"]["pairingUrl"], "/pair");

    // 2. Tailscale mode: disallowed login gets 403 HTML screen naming escaped caller login, never host login or /pair.
    let ht = H::build(Vec::new(), tailscale_config(None, false));
    ht.tailscale.set_host_login("alice@acme.example");
    let st = start(ht).await;
    let ts_csrf = st.csrf();

    let denied = st
        .http
        .get(format!("{}/", st.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Accept", "text/html")
        .header("Tailscale-User-Login", "bob<script>@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);
    assert!(denied.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
    let body = denied.text().await.unwrap();
    assert!(body.contains("Access denied"), "{body}");
    assert!(body.contains("bob&lt;script&gt;@acme.example"), "caller login must be HTML-escaped: {body}");
    assert!(!body.contains("<script>"), "{body}");
    assert!(!body.contains("alice@acme.example"), "must never leak host login: {body}");
    assert!(!body.contains(r#"href="/pair""#), "tailscale-only denial must not link /pair: {body}");
    assert!(
        body.contains("board.remote.allowUsers")
            && body.contains("host&#39;s own Tailscale login")
            && body.contains("restart inspan"),
        "{body}"
    );
    assert!(!body.contains("inspan board expose --tailscale --allow-user"), "{body}");
    assert!(!body.contains(&ts_csrf));

    // 3. Remote off stays 403 JSON even when Accept: text/html is sent.
    let off = start(H::new()).await;
    let r = off
        .http
        .get(format!("{}/", off.base))
        .header("Host", "board.acme.example:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"));
}

#[tokio::test]
async fn tailscale_live_auth_expiry_closes_sse_and_api_state_reports_tailscale_denied() {
    let h = H::build(Vec::new(), tailscale_config(None, false));
    h.tailscale.set_host_login("alice@acme.example");
    let s = start(h).await;
    join_board(&s.h, TICKET, "widgets#41").await;

    let mut sse = s
        .http
        .get(format!("{}/api/events", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), 200);
    let first = tokio::time::timeout(Duration::from_secs(5), sse.chunk()).await.unwrap().unwrap().unwrap();
    assert!(String::from_utf8_lossy(&first).contains("event: state"));

    // Host login changes while alice's stream is open.
    s.h.tailscale.set_host_login("bob@acme.example");
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = sse.chunk().await.unwrap() {
            let text = String::from_utf8_lossy(&chunk);
            assert!(!text.contains("event: state"), "unexpected state after auth revocation: {text}");
        }
    })
    .await;
    assert!(closed.is_ok(), "SSE stream did not close after host login changed");

    // The board's /api/state probe then gets 403 with structured tailscale_denied auth metadata.
    let probe = s
        .http
        .get(format!("{}/api/state", s.base))
        .header("Host", "box.acme.ts.net:47732")
        .header("X-Forwarded-Proto", "https")
        .header("Tailscale-User-Login", "alice@acme.example")
        .send()
        .await
        .unwrap();
    assert_eq!(probe.status(), 403);
    let body: Value = probe.json().await.unwrap();
    assert_eq!(body["auth"]["kind"], "tailscale_denied");
    assert_eq!(body["auth"]["login"], "alice@acme.example");
}

#[tokio::test]
async fn a_ticket_last_message_carries_its_iso_time() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "note", "body": "Waiting on [[card:b7]]."})).await;
    let last = by_label(&snapshot(&h)["tree"], "widgets#41")["last"].clone();
    assert!(last["iso"].as_str().is_some_and(|t| t.starts_with("20") && t.contains('T')), "{last}");
}

fn latest_of(h: &H) -> Value {
    by_label(&snapshot(h)["tree"], "widgets#41")["latest"].clone()
}

fn said_by(v: &Value) -> (Value, Value) {
    (v["label"].clone(), v["head"].clone())
}

#[tokio::test]
async fn a_quiet_tickets_latest_activity_is_its_workers_newer_note() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "note", "body": "Splitting the work in two"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/2", "role": "worker"})).await;
    let woke = sent_to(&h, TICKET).len();
    h.clock.set(&at(18));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green, opening the PR"})).await;

    let st = snapshot(&h);
    let t = by_label(&st["tree"], "widgets#41");
    let l = &t["latest"];
    assert_eq!(
        (&l["role"], &l["label"], &l["thread"], &l["kind"], &l["head"], &l["iso"]),
        (
            &json!("worker"),
            &json!("widgets#41 PR 1/2"),
            &json!(WORKER),
            &json!("note"),
            &json!("Tests green, opening the PR"),
            &json!(at(18))
        ),
        "{t}"
    );
    assert_eq!((&t["last"]["head"], &t["last"]["iso"]), (&json!("Splitting the work in two"), &json!(at(0))), "{t}");
    assert_eq!(sent_to(&h, TICKET).len(), woke, "a worker's note never wakes the ticket");
    assert_eq!(snapshot(&h)["tree"], st["tree"], "reading the board again leaves the row as it was");
}

#[tokio::test]
async fn the_latest_activity_goes_to_the_newest_sender_and_to_the_ticket_on_a_tie() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    for (w, label) in [(WORKER, "widgets#41 PR 1/2"), (SECOND, "widgets#41 PR 2/2")] {
        h.wf(w, "join", json!({"parent": TICKET, "label": label, "role": "worker"})).await;
    }
    assert_eq!(latest_of(&h), Value::Null, "no one has said anything yet");
    let say = |who: &'static str, minute: i64, body: &'static str| {
        let h = &h;
        async move {
            h.clock.set(&at(minute));
            h.wf(who, "send", json!({"kind": "note", "body": body})).await;
        }
    };
    let (ticket, one, two) = (json!("widgets#41"), json!("widgets#41 PR 1/2"), json!("widgets#41 PR 2/2"));

    say(TICKET, 1, "Split in two").await;
    say(WORKER, 2, "PR 1/2 tests green").await;
    say(SECOND, 3, "PR 2/2 tests green").await;
    assert_eq!(said_by(&latest_of(&h)), (two.clone(), json!("PR 2/2 tests green")));
    say(WORKER, 4, "PR 1/2 opened").await;
    assert_eq!(said_by(&latest_of(&h)), (one.clone(), json!("PR 1/2 opened")));
    say(TICKET, 5, "Both PRs are open").await;
    assert_eq!(said_by(&latest_of(&h)), (ticket.clone(), json!("Both PRs are open")));
    assert_eq!(latest_of(&h)["role"], "ticket");

    say(TICKET, 6, "Ticket at six").await;
    say(SECOND, 6, "PR 2/2 at six").await;
    assert_eq!(said_by(&latest_of(&h)), (ticket, json!("Ticket at six")), "the ticket wins a tie");
    say(SECOND, 7, "PR 2/2 at seven").await;
    say(WORKER, 7, "PR 1/2 at seven").await;
    assert_eq!(said_by(&latest_of(&h)), (one, json!("PR 1/2 at seven")), "between workers the later message wins");
    let l = latest_of(&h);
    assert_eq!((&l["iso"], &l["thread"]), (&json!(at(7)), &json!(WORKER)), "{l}");
}

#[tokio::test]
async fn a_workers_gate_is_the_latest_activity_and_carries_its_dismissed_card() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.wf(TICKET, "send", json!({"kind": "note", "body": "One PR"})).await;
    h.clock.set(&at(3));
    let ask = "**ACTION NEEDED:** decide the review finding: reply \"fix it\" or \"ship as is\", here: https://github.com/acme/widgets/pull/7";
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "review", "body": ask})).await;

    let open: Vec<Value> = cards(&h).into_iter().filter(|c| c["ticket"] == TICKET).collect();
    assert_eq!(open.len(), 1, "{open:?}");
    let l = latest_of(&h);
    assert_eq!((&l["kind"], &l["label"], &l["iso"]), (&json!("gate"), &json!("widgets#41 PR 1/1"), &json!(at(3))));
    assert!(l.get("dismissed").is_none(), "{l}");
    h.app.wf.dismiss(open[0]["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(latest_of(&h)["dismissed"], true, "{}", latest_of(&h));
}

#[tokio::test]
async fn a_workers_merge_gate_with_no_card_is_not_marked_answered_until_its_card_is() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.clock.set(&at(2));
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "merge", "body": GATE})).await;
    assert!(cards(&h).is_empty(), "a worker's merge gate goes to its ticket, not to a card");
    let l = latest_of(&h);
    assert_eq!((&l["kind"], &l["label"]), (&json!("gate"), &json!("widgets#41 PR 1/1")), "{l}");
    assert!(l.get("answered").is_none() && l.get("dismissed").is_none(), "{l}");

    let ask = "**ACTION NEEDED:** decide the review finding: reply \"fix it\" or \"ship as is\", here: https://github.com/acme/widgets/pull/7";
    h.clock.set(&at(3));
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "review", "body": ask})).await;
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    assert!(latest_of(&h).get("answered").is_none(), "{}", latest_of(&h));
    h.app.wf.answer(&id, "fix it").await.unwrap();
    assert_eq!(latest_of(&h)["answered"], true, "{}", latest_of(&h));
}

#[tokio::test]
async fn a_worker_that_moves_to_another_ticket_leaves_its_old_reports_behind() {
    let h = H::new();
    let other = "mcp:ticket-2";
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, other, "widgets#42").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.clock.set(&at(1));
    h.wf(other, "send", json!({"kind": "note", "body": "Waiting on a worker"})).await;
    h.clock.set(&at(2));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green for widgets#41"})).await;
    h.wf(WORKER, "join", json!({"parent": other, "label": "widgets#42 PR 1/1", "role": "worker"})).await;

    let st = snapshot(&h);
    let moved = &by_label(&st["tree"], "widgets#42")["latest"];
    assert_eq!(said_by(moved), (json!("widgets#42"), json!("Waiting on a worker")), "{moved}");
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green for widgets#42"})).await;
    let moved = latest_of_label(&h, "widgets#42");
    assert_eq!(said_by(&moved), (json!("widgets#42 PR 1/1"), json!("Tests green for widgets#42")), "{moved}");
}

#[tokio::test]
async fn a_report_stored_for_the_old_ticket_after_a_move_stays_off_the_new_row() {
    let h = H::new();
    let other = "mcp:ticket-2";
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, other, "widgets#42").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.clock.set(&at(1));
    h.wf(other, "send", json!({"kind": "note", "body": "Waiting on a worker"})).await;
    h.clock.set(&at(2));
    h.wf(WORKER, "join", json!({"parent": other, "label": "widgets#42 PR 1/1", "role": "worker"})).await;
    h.app.store.msg_new(WORKER, TICKET, "note", "Tests green for widgets#41", &at(2)).unwrap();

    let moved = latest_of_label(&h, "widgets#42");
    assert_eq!(said_by(&moved), (json!("widgets#42"), json!("Waiting on a worker")), "{moved}");
    h.clock.set(&at(3));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green for widgets#42"})).await;
    h.app.store.msg_new(WORKER, TICKET, "note", "Late note for widgets#41", &at(4)).unwrap();
    let moved = latest_of_label(&h, "widgets#42");
    assert_eq!(said_by(&moved), (json!("widgets#42 PR 1/1"), json!("Tests green for widgets#42")), "{moved}");
}

#[tokio::test]
async fn a_workers_reply_to_its_own_child_keeps_its_report_on_the_ticket_row() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.clock.set(&at(1));
    h.wf(TICKET, "send", json!({"kind": "note", "body": "Waiting on a worker"})).await;
    h.clock.set(&at(10));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green, review next"})).await;
    h.app.store.msg_new(WORKER, "mcp:reviewer", "reply", "Fixed, take another look", &at(11)).unwrap();

    let row = latest_of(&h);
    assert_eq!(said_by(&row), (json!("widgets#41 PR 1/1"), json!("Tests green, review next")), "{row}");
    assert_eq!(row["iso"], json!(at(10)), "{row}");
}

#[tokio::test]
async fn a_rebound_tickets_row_keeps_what_its_worker_sent_the_old_thread() {
    let h = H::new();
    let moved_to = "mcp:ticket-moved";
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.clock.set(&at(2));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green for widgets#41"})).await;
    crate::relay::rebind(&h, TICKET, moved_to, None);

    let row = latest_of_label(&h, "widgets#41");
    assert_eq!(said_by(&row), (json!("widgets#41 PR 1/1"), json!("Tests green for widgets#41")), "{row}");
}

#[tokio::test]
async fn a_worker_back_on_its_first_ticket_leaves_its_first_stint_behind() {
    let h = H::new();
    let other = "mcp:ticket-2";
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, other, "widgets#42").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    h.clock.set(&at(1));
    h.wf(TICKET, "send", json!({"kind": "note", "body": "Waiting on a worker"})).await;
    h.clock.set(&at(2));
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green, first try"})).await;
    h.wf(WORKER, "join", json!({"parent": other, "label": "widgets#42 PR 1/1", "role": "worker"})).await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;

    let back = latest_of_label(&h, "widgets#41");
    assert_eq!(said_by(&back), (json!("widgets#41"), json!("Waiting on a worker")), "{back}");
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Tests green again"})).await;
    let back = latest_of_label(&h, "widgets#41");
    assert_eq!(said_by(&back), (json!("widgets#41 PR 1/1"), json!("Tests green again")), "{back}");
}

#[tokio::test]
async fn an_adopting_ticket_keeps_its_workers_reports_and_their_card_state() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    let ask = "**ACTION NEEDED:** decide the review finding: reply \"fix it\" or \"ship as is\", here: https://github.com/acme/widgets/pull/7";
    h.clock.set(&at(2));
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "review", "body": ask})).await;
    h.clock.set(&at(3));
    join_board(&h, BOSS, "widgets#41 again").await;
    h.wf(BOSS, "adopt", json!({"from": TICKET})).await;
    let id = cards(&h).into_iter().find(|c| c["ticket"] == BOSS).unwrap()["id"].as_str().unwrap().to_string();
    h.app.wf.dismiss(&id).await.unwrap();

    let l = latest_of_label(&h, "widgets#41 again");
    assert_eq!(
        (&l["label"], &l["kind"], &l["iso"]),
        (&json!("widgets#41 PR 1/1"), &json!("gate"), &json!(at(2))),
        "{l}"
    );
    assert_eq!(l["dismissed"], true, "{l}");
}

#[tokio::test]
async fn a_gate_the_worker_cleared_itself_reads_as_answered() {
    let h = H::new();
    h.clock.set(&at(0));
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "widgets#41 PR 1/1", "role": "worker"})).await;
    let ask = "**ACTION NEEDED:** decide the review finding: reply \"fix it\" or \"ship as is\", here: https://github.com/acme/widgets/pull/7";
    h.clock.set(&at(2));
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "review", "body": ask})).await;
    assert_eq!(cards(&h).len(), 1);
    h.wf(WORKER, "gate", json!({"clear": true})).await;
    assert!(cards(&h).is_empty(), "clearing the gate closes its card");
    assert_eq!(latest_of(&h)["answered"], true, "{}", latest_of(&h));
}

fn latest_of_label(h: &H, label: &str) -> Value {
    by_label(&snapshot(h)["tree"], label)["latest"].clone()
}

#[test]
fn answers_stored_before_the_cut_flag_infer_it_from_their_shape() {
    let view = |d: Value| inspan::board::ask_view(1, &d)["answerCut"].clone();
    let capped = format!("{}...", "x".repeat(1500));
    assert_eq!(view(json!({"answer": capped})), true);
    assert_eq!(view(json!({"answer": "See https://acme.example/docs..."})), false);
    assert_eq!(view(json!({"answer": capped, "answerCut": false})), false);
    assert_eq!(view(json!({"answer": format!("{} ", "x".repeat(1600))})), true);
    assert_eq!(view(json!({"answer": null})), Value::Null);
}

#[test]
fn human_titles_drop_the_label_and_skip_urls_refs_and_slugs() {
    use inspan::board::human_title;
    let cases = [
        ("widgets#41: Fix the grader", "widgets#41", Some("Fix the grader")),
        ("#287 PR 2/4: feat: enrich board titles", "#287 PR 2/4", Some("feat: enrich board titles")),
        ("other#9: Tidy the docs", "widgets#41", Some("Tidy the docs")),
        ("widgets#41: https://github.com/acme/widgets/issues/41", "widgets#41", None),
        ("widgets#41: merge-gate", "widgets#41", None),
        ("widgets#41: acme/widgets#41", "widgets#41", None),
        ("widgets#41", "widgets#41", None),
        ("", "widgets#41", None),
    ];
    for (title, label, want) in cases {
        assert_eq!(human_title(title, label), want, "{title:?} under {label:?}");
    }
}

#[test]
fn a_pr_verdict_reads_its_state_and_readiness() {
    use inspan::board::pr_verdict;
    let pr = |state: &str, r: Value| {
        let mut p = json!({"number": 7, "url": "https://github.com/acme/widgets/pull/7", "state": state});
        if !r.is_null() {
            p["readiness"] = r;
        }
        p
    };
    let r = |draft: bool, merge: &str, review: Value, checks: Value| json!({"isDraft": draft, "mergeStateStatus": merge, "reviewDecision": review, "checks": checks});
    let cases = [
        (pr("merged", Value::Null), "merged"),
        (pr("closed", Value::Null), "closed"),
        (pr("queued", Value::Null), "queued"),
        (pr("open", Value::Null), "open"),
        (pr("open", r(false, "CLEAN", json!("APPROVED"), json!("passing"))), "ready"),
        (pr("open", r(false, "UNSTABLE", Value::Null, Value::Null)), "ready"),
        (pr("open", r(false, "BLOCKED", json!("APPROVED"), json!("failing"))), "failing"),
        (pr("open", r(true, "CLEAN", Value::Null, json!("passing"))), "draft"),
        (pr("open", r(false, "BLOCKED", json!("CHANGES_REQUESTED"), json!("passing"))), "changes"),
        (pr("open", r(false, "BLOCKED", Value::Null, json!("failing"))), "checksFailing"),
        (pr("open", r(false, "BLOCKED", Value::Null, json!("pending"))), "checksPending"),
        (pr("open", r(false, "DIRTY", Value::Null, json!("passing"))), "conflict"),
        (pr("open", r(false, "BEHIND", Value::Null, json!("passing"))), "behind"),
        (pr("open", r(false, "BLOCKED", json!("REVIEW_REQUIRED"), json!("passing"))), "review"),
    ];
    for (p, want) in cases {
        assert_eq!(pr_verdict(&p), Some(want), "{p}");
    }
    assert_eq!(pr_verdict(&Value::Null), None);
}

#[tokio::test]
async fn a_url_titled_ticket_is_served_with_its_issue_title() {
    let s = start(H::new()).await;
    s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    s.h.remotes.set("/src/widgets", "https://github.com/acme/widgets.git");
    s.h.github.set_issue("acme/widgets", inspan::fake::github_issue(41, "Fix the grader", &[], T0));
    let url = "https://github.com/acme/widgets/issues/41";
    let r = result(&s.h.exec(&format!("async () => wf.launchTicket({{ issue: '{url}' }})")).await);
    assert_eq!(r["title"], format!("widgets#41: {url}"), "{r}");
    let mut th = thread("launch:1", "running", T0);
    th["title"] = json!(format!("widgets#41: {url}"));
    s.h.fake.put(th);
    let state =
        || async { s.http.get(format!("{}/api/state", s.base)).send().await.unwrap().json::<Value>().await.unwrap() };

    let st = state().await;
    assert_eq!((&st["tree"][0]["humanTitle"], &st["tree"][0]["issueTitle"]), (&Value::Null, &Value::Null), "{st}");

    s.h.app.wf.board_tick().await.unwrap();
    let st = state().await;
    let t = &st["tree"][0];
    assert_eq!(t["title"], format!("widgets#41: {url}"), "the thread title itself is unchanged: {t}");
    assert_eq!((&t["humanTitle"], &t["issueTitle"]), (&json!("Fix the grader"), &json!("Fix the grader")), "{t}");
    let reads = || s.h.github.operations().iter().filter(|o| *o == "issueNode").count();
    assert_eq!(reads(), 1);

    s.h.app.wf.board_tick().await.unwrap();
    assert_eq!(reads(), 1, "a known title is not read again");
    s.h.wf(
        "launch:1",
        "join",
        json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "acme/widgets#41"}),
    )
    .await;
    assert_eq!(state().await["tree"][0]["humanTitle"], "Fix the grader", "the joined ticket keeps it");
}

#[tokio::test]
async fn a_missing_issue_title_is_read_once_and_a_slug_title_falls_back_to_the_report() {
    let h = H::new();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#42", "role": "ticket", "issue": "acme/widgets#42"}))
        .await;
    let mut th = thread(TICKET, "running", T0);
    th["title"] = json!("widgets#42: merge-gate");
    h.fake.put(th);
    h.app.wf.board_tick().await.unwrap();
    h.app.wf.board_tick().await.unwrap();
    let reads = h.github.operations().iter().filter(|o| *o == "issueNode").count();
    assert_eq!(reads, 1, "an issue GitHub cannot find is not read on every tick");
    assert_eq!(h.app.wf.tree().unwrap()[0]["humanTitle"], Value::Null);

    h.exec_as(BOSS, "async () => wf.issue({ url: 'acme/widgets#42', title: 'Tidy the merge gate' })").await;
    let t = &h.app.wf.tree().unwrap()[0];
    assert_eq!(
        (&t["humanTitle"], &t["issueTitle"]),
        (&json!("Tidy the merge gate"), &json!("Tidy the merge gate")),
        "{t}"
    );
}

const SECOND: &str = "mcp:worker-2";
const PR_HEAD: &str = "1111111111111111111111111111111111111111";

async fn two_step_ticket(h: &H) {
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#50", "role": "ticket", "issue": "acme/widgets#50"}))
        .await;
    h.wf(
        WORKER,
        "join",
        json!({"parent": TICKET, "label": "#50 PR 1/3", "role": "worker",
                                "issue": "acme/widgets#50", "part": "1/3"}),
    )
    .await;
    h.wf(
        SECOND,
        "join",
        json!({"parent": TICKET, "label": "#50 PR 2/3", "role": "worker",
                                "issue": "acme/widgets#282", "parentIssue": "acme/widgets#50", "part": "2/3"}),
    )
    .await;
    h.fake.set_prs(WORKER, vec![pull_request("acme/widgets", 6, "merged")]);
    h.fake.set_prs(SECOND, vec![pull_request("acme/widgets", 7, "open")]);
    let mut th = thread(SECOND, "running", T0);
    th["title"] = json!("#50 PR 2/3: feat: wire the grader");
    h.fake.put(th);
    h.tick(0).await;
}

#[tokio::test]
async fn workers_carry_their_step_pr_verdict_and_the_ticket_its_progress() {
    for counts in COUNTS {
        let h = counted(counts);
        two_step_ticket(&h).await;
        h.github.set_pr("acme/widgets", 7, inspan::fake::github_pr(PR_HEAD, "CLEAN", false));
        h.github.update_pr("acme/widgets", 7, json!({"reviewDecision": "APPROVED"}));
        h.github.set_checks("acme/widgets", 7, json!([inspan::fake::check_run("build", "SUCCESS")]));
        h.clock.set(&at(1));
        h.app.wf.reconcile().await.unwrap();

        let t = &h.app.wf.tree().unwrap()[0];
        assert_eq!(t["progress"], json!({"step": 2, "of": 3, "merged": 1}), "{counts:?}: {t}");
        let w: Vec<&Value> = t["workers"].as_array().unwrap().iter().collect();
        assert_eq!((&w[0]["step"], &w[1]["step"]), (&json!({"n": 1, "of": 3}), &json!({"n": 2, "of": 3})));
        assert_eq!((&w[0]["pr"]["verdict"], &w[0]["pr"]["ready"]), (&json!("merged"), &json!(false)), "{}", w[0]);
        assert_eq!((&w[1]["pr"]["verdict"], &w[1]["pr"]["ready"]), (&json!("ready"), &json!(true)), "{}", w[1]);
        assert_eq!(w[1]["humanTitle"], "feat: wire the grader");
        assert_eq!(h.app.wf.snapshot().unwrap()["tree"][0]["progress"], t["progress"]);
    }
}

#[tokio::test]
async fn a_new_issue_a_worker_already_covers_names_that_worker_and_pr() {
    let h = H::new();
    h.exec_as(BOSS, "async () => wf.issue({ url: 'acme/widgets#282', title: 'Seed 1080 race' })").await;
    h.exec_as(BOSS, "async () => wf.issue({ url: 'acme/widgets#283', title: 'Unrelated' })").await;
    two_step_ticket(&h).await;

    let snap = h.app.wf.snapshot().unwrap();
    let issues = snap["newIssues"].as_array().unwrap();
    let by = |n: u64| issues.iter().find(|i| i["number"] == n).unwrap()["coveredBy"].clone();
    let covered = by(282);
    assert_eq!(covered.as_array().unwrap().len(), 1, "{covered}");
    let c = &covered[0];
    assert_eq!(
        (&c["kind"], &c["ticket"], &c["worker"]),
        (&json!("pr"), &json!("widgets#50"), &json!("#50 PR 2/3")),
        "{c}"
    );
    assert_eq!((&c["thread"], &c["ticketThread"]), (&json!(SECOND), &json!(TICKET)));
    assert_eq!((&c["pr"]["repository"], &c["pr"]["number"]), (&json!("acme/widgets"), &json!(7)), "{c}");
    assert_eq!(by(283), json!([]));
    let row = |snap: &Value, n: u64| snap["newIssues"].as_array().unwrap().iter().find(|i| i["number"] == n).cloned();
    let covered = row(&snap, 282).expect("a covered issue stays on the list with its evidence");
    assert_eq!((&covered["disposition"], &covered["reason"]), (&json!("routed"), &json!("pr")), "{covered}");
    assert_eq!(covered["route"]["url"], c["pr"]["url"]);
    assert_eq!(covered["route"]["thread"], SECOND);
    assert_eq!(covered["why"], "PR #7 is open in worker #50 PR 2/3 under widgets#50.");
    assert_eq!(row(&snap, 283).unwrap()["disposition"], "triage");
    assert_eq!(snap["counts"]["newIssues"], 1, "only the uncovered issue waits for a decision");

    h.fake.set_prs(SECOND, vec![pull_request("acme/widgets", 7, "merged")]);
    h.tick(2).await;
    let snap = h.app.wf.snapshot().unwrap();
    let issue = row(&snap, 282).unwrap();
    assert_eq!(issue["coveredBy"][0]["kind"], "merged", "{issue}");
    assert_eq!((&issue["reason"], &issue["route"]["thread"]), (&json!("worker"), &json!(SECOND)), "{issue}");
    assert_eq!(snap["counts"]["newIssues"], 1, "its worker is still open");

    h.wf(SECOND, "send", json!({"kind": "handoff", "body": "done"})).await;
    let snap = h.app.wf.snapshot().unwrap();
    let issue = row(&snap, 282).unwrap();
    assert_eq!(issue["coveredBy"][0]["kind"], "merged", "the evidence stays: {issue}");
    assert_eq!((&issue["disposition"], &issue["reason"]), (&json!("triage"), &json!("coverageEnded")), "{issue}");
    assert_eq!(issue["route"], Value::Null);
    assert_eq!(snap["counts"]["newIssues"], 2, "a merged pull request alone does not close the issue");
}

async fn workflow_server() -> Srv {
    let s = worker_model_server().await;
    let skills = s.h.dir.path().join("home/.claude/skills");
    for name in ["sol-loop", "unslop", "pr", "aws-renew", "deploy-prod"] {
        let d = skills.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("SKILL.md"), format!("---\nname: {name}\ndescription: test\n---\n\nBody.\n")).unwrap();
    }
    let home = s.h.dir.path().join("home");
    let mut installed = json!({"version": 2, "plugins": {}});
    for (plugin, record) in [
        ("userok", json!({"scope": "user"})),
        ("homeonly", json!({"scope": "local", "projectPath": home.to_string_lossy()})),
    ] {
        let root = home.join(".claude/plugins/cache/acme").join(plugin).join("1.0.0");
        let d = root.join("skills").join(format!("{plugin}-skill"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("SKILL.md"), format!("---\nname: {plugin}-skill\ndescription: test\n---\n\nBody.\n"))
            .unwrap();
        let mut record = record;
        record["installPath"] = json!(root.to_string_lossy());
        installed["plugins"][format!("{plugin}@acme")] = json!([record]);
    }
    std::fs::write(home.join(".claude/plugins/installed_plugins.json"), installed.to_string()).unwrap();
    s
}

fn workflow_doctor_problems(h: &H) -> Vec<String> {
    use inspan::slots::{Caps, Enabled, Folders, Inputs, Resolved, doctor};
    let folders = Folders::under(&h.dir.path().join("home"), None);
    let root = h.dir.path().join("docs");
    let enabled = Enabled::load(&folders.claude, &root);
    let r = Resolved::build(&Inputs { folders: &folders, root: &root, listed: &[], enabled: &enabled });
    doctor(&r, &Caps::Unchecked).0
}

const WORKFLOW_BASE: &str = r#"{
  "version": 1,
  "writtenBy": "0.19.0",
  "review": "sol-loop",
  "passes": ["unslop"],
  "credentials": [{"match": "token expired", "skill": "aws-renew"}],
  "delivery": {"mode": "merge"},
  "models": {"worker": {"pool": "opus"}},
  "steps": ["slot:review"]
}"#;

#[tokio::test]
async fn board_workflow_route_sets_clears_and_preserves_each_slot() {
    let s = workflow_server().await;
    let base: Value = serde_json::from_str(WORKFLOW_BASE).unwrap();
    write_workflow_config(&s.h, base.clone());

    let view = s.get("/api/settings/workflow").await;
    let skills: Vec<&str> = view["skills"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(
        skills,
        ["aws-renew", "deploy-prod", "pr", "sol-loop", "unslop", "userok:userok-skill"],
        "a plugin installed only for one project root stays out of the user list: {view}"
    );
    assert_eq!(view["slots"]["review"]["set"], true);
    assert_eq!(view["slots"]["review"]["value"], "sol-loop");
    assert_eq!(view["slots"]["review"]["effective"]["skill"]["status"], "ok");
    assert_eq!(view["slots"]["passes"]["value"], json!(["unslop"]));
    assert_eq!(view["slots"]["delivery"]["form"], "mode");
    assert_eq!(view["configProblems"], json!([]));

    let cases = [
        ("review", json!(null)),
        ("review", json!("pr")),
        ("passes", json!(["pr", "unslop"])),
        ("passes", json!([])),
        ("credentials", json!([{"match": "(?i)expired", "skill": "aws-renew"}, {"match": "denied", "skill": "pr"}])),
        ("credentials", json!([])),
        ("delivery", json!({"mode": "tag-deploy", "skill": "deploy-prod"})),
        (
            "delivery",
            json!({"steps": [
                {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
                {"id": "deploy", "kind": "skill", "skill": "deploy-prod", "gate": "chain", "scope": "pr", "watch": true}
            ], "closeAfter": "pr"}),
        ),
    ];
    let mut rev = 0;
    for (slot, value) in cases {
        write_workflow_config(&s.h, base.clone());
        let r = s.put(&format!("/api/settings/workflow/{slot}"), json!({"value": value}), Some(&s.csrf())).await;
        assert_eq!(r.status(), 200, "{slot} {value}");
        rev += 1;
        let view: Value = r.json().await.unwrap();
        assert_eq!(view["slots"][slot]["set"], true, "{view}");
        assert_eq!(view["slots"][slot]["value"], value, "{view}");
        assert_eq!(view["modelsRev"], rev);
        let on_disk = read_workflow_config(&s.h);
        let mut want = base.clone();
        want[slot] = value.clone();
        assert_eq!(on_disk, want, "{slot}: only that key changes");
        assert_eq!(
            on_disk.as_object().unwrap().keys().collect::<Vec<_>>(),
            base.as_object().unwrap().keys().collect::<Vec<_>>(),
            "key order is kept"
        );
        assert_eq!(workflow_doctor_problems(&s.h), Vec::<String>::new(), "doctor after setting {slot} {value}");

        let r = s.delete(&format!("/api/settings/workflow/{slot}"), Some(&s.csrf())).await;
        assert_eq!(r.status(), 200, "clear {slot}");
        rev += 1;
        let view: Value = r.json().await.unwrap();
        assert_eq!(view["slots"][slot]["set"], false, "{view}");
        assert_eq!(view["slots"][slot]["effective"]["source"], "default", "{view}");
        let on_disk = read_workflow_config(&s.h);
        let mut want = base.clone();
        want.as_object_mut().unwrap().shift_remove(slot);
        assert_eq!(on_disk, want, "{slot}: clear drops only that key");
        assert_eq!(workflow_doctor_problems(&s.h), Vec::<String>::new(), "doctor after clearing {slot}");
    }

    let view = s.get("/api/settings/workflow").await;
    assert_eq!(view["slots"]["delivery"]["form"], "mode");
    write_workflow_config(&s.h, json!({"version": 1, "delivery": {"steps": [{"id": "merge"}], "closeAfter": "pr"}}));
    let view = s.get("/api/settings/workflow").await;
    assert_eq!(view["slots"]["delivery"]["form"], "steps", "{view}");

    let docs = s.h.dir.path().join("docs");
    write_workflow_config(&s.h, json!({"version": 1}));
    let r = s.put("/api/settings/workflow/passes", json!({"value": ["pr"]}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let slot = s.h.exec(&format!("async () => (await wf.slot('passes', {{ repo: {:?} }}))", docs)).await;
    let slot: Value = serde_json::from_str(&slot.text).unwrap();
    assert_eq!(slot["result"]["source"], "user", "{slot}");
    assert_eq!(slot["result"]["skills"][0]["name"], "pr", "{slot}");

    std::fs::remove_file(workflow_config_path(&s.h)).unwrap();
    let r = s.put("/api/settings/workflow/review", json!({"value": "sol-loop"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200, "a missing file is created");
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1, "review": "sol-loop"}));
    let r = s.delete("/api/settings/workflow/review", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1}));
    let r = s.delete("/api/settings/workflow/review", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200, "clearing an unset slot succeeds");
}

#[tokio::test]
async fn board_workflow_route_rejects_invalid_input_and_leaves_the_file_as_it_was() {
    let s = workflow_server().await;
    write_workflow_config(&s.h, serde_json::from_str(WORKFLOW_BASE).unwrap());
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();

    let cases: Vec<(&str, Value, &str)> = vec![
        ("review", json!("not a skill!"), "workflow.json.review: 'not a skill!' is not a skill name"),
        ("review", json!(5), "workflow.json.review: 5 is not a skill name"),
        ("review", json!("ghost"), "review: skill ghost is not installed"),
        ("passes", json!("pr"), "workflow.json.passes: must be a list of skill names"),
        ("passes", json!(["pr", "ghost"]), "passes[1]: skill ghost is not installed"),
        (
            "credentials",
            json!([{"match": "ok", "skill": "aws-renew"}, {"match": "(", "skill": "aws-renew"}]),
            "workflow config invalid: workflow.json.credentials[1].match: not a regular expression",
        ),
        (
            "credentials",
            json!([{"match": "x"}]),
            "workflow.json.credentials[0]: needs exactly the keys match and skill",
        ),
        ("credentials", json!([{"match": "x", "skill": "ghost"}]), "credentials[0]: skill ghost is not installed"),
        (
            "delivery",
            json!({"mode": "merge", "steps": [{"id": "merge"}]}),
            "workflow.json.delivery: cannot mix steps/closeAfter with legacy mode/skill",
        ),
        ("delivery", json!({"mode": "tag-deploy"}), "workflow.json.delivery: tag-deploy needs a deploy skill"),
        ("delivery", json!({"mode": "ship"}), "workflow.json.delivery.mode: 'ship' is not one of merge, tag-deploy"),
        (
            "delivery",
            json!({"steps": [{"id": "deploy", "kind": "skill", "skill": "ghost", "gate": "always", "scope": "pr"}]}),
            "delivery.deploy: skill ghost is not installed",
        ),
    ];
    for (slot, value, want) in cases {
        let r = s.put(&format!("/api/settings/workflow/{slot}"), json!({"value": value}), Some(&s.csrf())).await;
        assert_eq!(r.status(), 400, "{slot} {value}");
        let err: Value = r.json().await.unwrap();
        let msg = err["error"].as_str().unwrap();
        assert!(msg.contains(want), "{slot} {value}: {msg}");
        assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before, "{slot} {value} changed the file");
    }

    for (method, path, body) in [
        ("PUT", "/api/settings/workflow/models", json!({"value": {"worker": {"pool": "opus"}}})),
        ("PUT", "/api/settings/workflow/bogus", json!({"value": 1})),
        ("PUT", "/api/settings/workflow/review", json!({"skill": "pr"})),
        ("PUT", "/api/settings/workflow/review", json!({"value": "pr", "extra": 1})),
        ("DELETE", "/api/settings/workflow/models", Value::Null),
    ] {
        let r = if method == "PUT" {
            s.put(path, body.clone(), Some(&s.csrf())).await
        } else {
            s.delete(path, Some(&s.csrf())).await
        };
        assert_eq!(r.status(), 400, "{method} {path} {body}");
        assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before, "{method} {path} changed the file");
    }
    assert_eq!(s.put("/api/settings/workflow/review", json!({"value": "pr"}), Some("wrong")).await.status(), 403);
    assert_eq!(s.delete("/api/settings/workflow/review", Some("wrong")).await.status(), 403);
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);

    std::fs::write(s.h.dir.path().join("lms/AGENTS.md"), "## Agent workflow\n\n- Delivery: tag-deploy\n").unwrap();
    write_workflow_config(&s.h, json!({"version": 1, "delivery": {"mode": "tag-deploy", "skill": "deploy-prod"}}));
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let r = s.put("/api/settings/workflow/delivery", json!({"value": {"mode": "merge"}}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 400);
    let err: Value = r.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().contains("p-lms set delivery to tag-deploy"), "{err}");
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);
    let r = s.delete("/api/settings/workflow/delivery", Some(&s.csrf())).await;
    assert_eq!(r.status(), 400, "clearing would strand the repo's tag-deploy too");
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);
    let r = s
        .put(
            "/api/settings/workflow/delivery",
            json!({"value": {"mode": "tag-deploy", "skill": "pr"}}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200, "a change that keeps a deploy skill saves");
    assert_eq!(workflow_doctor_problems(&s.h), Vec::<String>::new());
    s.h.fake.fail_tool("t3_project_list");
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let r = s.put("/api/settings/workflow/delivery", json!({"value": {"mode": "merge"}}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 400, "an unchecked delivery change is refused when T3 cannot list projects");
    let err: Value = r.json().await.unwrap();
    assert!(err["error"].as_str().unwrap().starts_with("not saved: T3 could not list projects"), "{err}");
    assert_eq!(s.delete("/api/settings/workflow/delivery", Some(&s.csrf())).await.status(), 400);
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);
    s.h.fake.clear_faults_on("t3_project_list");
    std::fs::write(s.h.dir.path().join("lms/AGENTS.md"), "").unwrap();

    write_workflow_config(&s.h, json!({"version": 1, "credentials": [{"match": "(", "skill": "aws-renew"}]}));
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let view = s.get("/api/settings/workflow").await;
    assert!(
        view["configProblems"][0].as_str().unwrap().contains("credentials[0].match: not a regular expression"),
        "{view}"
    );
    let r = s.put("/api/settings/workflow/review", json!({"value": "pr"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 400, "a save keeps the rest of the file valid");
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before);
    let r = s.delete("/api/settings/workflow/credentials", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200, "clearing the broken slot fixes the file");
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1}));
}

#[tokio::test]
async fn board_workflow_view_shows_repo_overrides_per_project() {
    let s = workflow_server().await;
    let lms = s.h.dir.path().join("lms");
    let widgets = s.h.dir.path().join("widgets");
    std::fs::write(
        lms.join("AGENTS.md"),
        "## Agent workflow\n\n- Review: pr\n- Worker passes: unslop, pr\n- Credential renewal: no arrow here\n",
    )
    .unwrap();
    std::fs::write(
        widgets.join(".t3-workflow.json"),
        r#"{"version": 1, "delivery": {"mode": "tag-deploy", "skill": "deploy-prod"}, "models": {"worker": {"pool": "opus"}}}"#,
    )
    .unwrap();
    write_workflow_config(&s.h, json!({"version": 1, "review": "sol-loop"}));

    let view = s.get("/api/settings/workflow").await;
    let ovr: Vec<Value> = view["repoOverrides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| json!([o["title"], o["repo"], o["slot"], o["source"], o.get("error").is_some()]))
        .collect();
    assert_eq!(
        ovr,
        vec![
            json!(["p-lms", "acme/lms", "review", "AGENTS.md", false]),
            json!(["p-lms", "acme/lms", "reviewArgs", "AGENTS.md", false]),
            json!(["p-lms", "acme/lms", "passes", "AGENTS.md", false]),
            json!(["p-lms", "acme/lms", "credentials", "AGENTS.md", true]),
            json!(["p-lms", "acme/lms", "credentials", "AGENTS.md", false]),
            json!(["p-widgets", "acme/widgets", "delivery", ".t3-workflow.json", false]),
        ],
        "{view}"
    );
    let lines: Vec<&str> =
        view["repoOverrides"].as_array().unwrap().iter().filter_map(|o| o["line"].as_str()).collect();
    assert!(lines[0].starts_with("review: pr"), "{lines:?}");
    assert_eq!(lines[1], "args: none", "{lines:?}");
    assert!(lines[2].starts_with("passes: unslop") && lines[2].contains("pr"), "{lines:?}");
    assert_eq!(lines[3], "credentials: none [AGENTS.md]", "{lines:?}");
    assert!(lines[4].contains("deploy-prod"), "{lines:?}");
    assert_eq!(view["slots"]["review"]["effective"]["source"], "user", "repo overrides stay out of the user view");
}

async fn reviewer_slot_line(h: &H, repo: &std::path::Path) -> (Value, String) {
    let out = h.exec(&format!("async () => (await wf.slots({{ repo: {:?} }})).models.reviewer", repo)).await;
    let out: Value = serde_json::from_str(&out.text).unwrap();
    let reviewer = out["result"].clone();
    let line = inspan::slots::slot_line(&json!({"models": {"reviewer": reviewer.clone()}}), "models");
    (reviewer, line.join("; "))
}

#[tokio::test]
async fn board_workflow_reviewer_slot_sets_a_model_a_list_and_a_pool_then_clears() {
    let s = workflow_server().await;
    let base: Value = serde_json::from_str(WORKFLOW_BASE).unwrap();
    write_workflow_config(&s.h, base.clone());
    let docs = s.h.dir.path().join("docs");
    let view = s.get("/api/settings/workflow").await;
    let entry = &view["slots"]["reviewer"];
    assert_eq!(entry["set"], false, "{view}");
    assert_eq!(entry["value"], Value::Null);
    assert_eq!(entry["line"], "model reviewer: unset (the review skill's own default) [default]", "{view}");
    assert_eq!(entry["skillDefault"], "gpt-6.2-sol effort high on codex", "{view}");

    let one = json!([{"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "high"}]);
    let list = json!([
        {"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"},
        {"mode": "pool", "pool": "opus"}
    ]);
    let pool = json!([{"mode": "pool", "pool": "opus"}]);
    let any = json!([{"mode": "model", "model": "gpt-6.2-sol", "effort": "high"}, {"mode": "pool", "pool": "opus"}]);
    let cases = [
        (any, json!([{"model": "gpt-6.2-sol", "effort": "high"}, {"pool": "opus"}])),
        (one, json!({"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"})),
        (list, json!([{"provider": "codex", "model": "gpt-6.2-sol", "effort": "xhigh"}, {"pool": "opus"}])),
        (pool, json!({"pool": "opus"})),
    ];
    for (sent, saved) in cases {
        let r = s.put("/api/settings/workflow/reviewer", json!({"value": sent}), Some(&s.csrf())).await;
        assert_eq!(r.status(), 200, "{sent}");
        let view: Value = r.json().await.unwrap();
        let on_disk = read_workflow_config(&s.h);
        assert_eq!(on_disk["models"]["reviewer"], saved, "{sent}");
        assert_eq!(on_disk["models"]["worker"], base["models"]["worker"], "the worker model is kept");
        assert_eq!(on_disk["review"], "sol-loop", "the review skill is kept");
        assert_eq!(view["slots"]["reviewer"]["set"], true);
        assert_eq!(view["slots"]["reviewer"]["value"], saved);
        let (reviewer, line) = reviewer_slot_line(&s.h, &docs).await;
        assert_eq!(reviewer["source"], "user", "{reviewer}");
        assert_eq!(view["slots"]["reviewer"]["line"], line, "the board shows what inspan slots prints");
        assert!(line.starts_with("model reviewer: ") && line.ends_with(" [user]"), "{line}");
        assert_eq!(workflow_doctor_problems(&s.h), Vec::<String>::new(), "doctor after {sent}");
    }
    let view = s.get("/api/settings/workflow").await;
    assert!(view["slots"]["reviewer"]["line"].as_str().unwrap().contains("pool opus"), "{view}");

    let r = s.delete("/api/settings/workflow/reviewer", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let view: Value = r.json().await.unwrap();
    assert_eq!(view["slots"]["reviewer"]["set"], false, "{view}");
    assert_eq!(read_workflow_config(&s.h), base, "clear drops only models.reviewer");
    let (reviewer, _) = reviewer_slot_line(&s.h, &docs).await;
    assert_eq!(reviewer["source"], "default", "{reviewer}");

    write_workflow_config(&s.h, json!({"version": 1, "models": {"reviewer": {"pool": "opus"}}}));
    let r = s.delete("/api/settings/workflow/reviewer", Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1}), "an emptied models block goes too");
}

#[tokio::test]
async fn board_workflow_reviewer_slot_rejects_invalid_input_and_leaves_the_file_as_it_was() {
    let s = workflow_server().await;
    write_workflow_config(&s.h, serde_json::from_str(WORKFLOW_BASE).unwrap());
    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let cases: Vec<(Value, &str)> = vec![
        (json!([]), "list at least one reviewer model or pool"),
        (json!({"mode": "pool", "pool": "opus"}), "reviewer: give a list"),
        (json!([{"mode": "pool", "pool": "ghost"}]), "reviewer 1: "),
        (
            json!([{"mode": "pool", "pool": "opus"}, {"mode": "model", "provider": "claude-off", "model": "claude-opus-5-5"}]),
            "reviewer 2: ",
        ),
        (json!([{"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "effort": "max"}]), "reviewer 1: "),
        (json!([{"mode": "model", "provider": "codex", "model": "gpt-6.2-sol", "extra": 1}]), "reviewer: give a list"),
        (json!([{"mode": "model", "model": "ghost-model"}]), "reviewer 1: "),
        (
            json!([{"mode": "model", "model": "gpt-6.2-sol", "pool": "opus"}]),
            "reviewer 1: mode \"model\" does not accept pool",
        ),
        (json!([{"mode": "model"}]), "reviewer 1: "),
    ];
    for (value, want) in cases {
        let r = s.put("/api/settings/workflow/reviewer", json!({"value": value}), Some(&s.csrf())).await;
        assert_eq!(r.status(), 400, "{value}");
        let err: Value = r.json().await.unwrap();
        assert!(err["error"].as_str().unwrap().contains(want), "{value}: {err}");
        assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before, "{value} changed the file");
    }
}

async fn review_slot_line(h: &H, repo: &std::path::Path) -> (Value, String) {
    let out = h.exec(&format!("async () => (await wf.slots({{ repo: {:?} }})).review", repo)).await;
    let out: Value = serde_json::from_str(&out.text).unwrap();
    let review = out["result"].clone();
    let line = inspan::slots::slot_line(&json!({"review": review.clone()}), "review");
    (review, line.join("; "))
}

#[tokio::test]
async fn board_workflow_review_args_save_and_clear_and_leave_the_skill_alone() {
    let s = workflow_server().await;
    let base: Value = serde_json::from_str(WORKFLOW_BASE).unwrap();
    write_workflow_config(&s.h, base.clone());
    let docs = s.h.dir.path().join("docs");
    let view = s.get("/api/settings/workflow").await;
    let entry = &view["slots"]["reviewArgs"];
    assert_eq!(entry["set"], false, "{view}");
    assert_eq!(entry["value"], Value::Null);
    assert_eq!(entry["skill"], "sol-loop");
    assert_eq!(entry["line"], "args: none [user]");

    let args = "rounds=5 focus=auth and the session store";
    let r = s
        .put(
            "/api/settings/workflow/reviewArgs",
            json!({"value": {"skill": "sol-loop", "args": args}}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200);
    let view: Value = r.json().await.unwrap();
    let mut want = base.clone();
    want["review"] = json!({"skill": "sol-loop", "args": args});
    assert_eq!(read_workflow_config(&s.h), want, "only review.args is added");
    assert_eq!(view["slots"]["reviewArgs"]["set"], true, "{view}");
    assert_eq!(view["slots"]["reviewArgs"]["value"], args);
    assert_eq!(view["slots"]["reviewArgs"]["line"], format!("args: {args} [user]"));
    assert_eq!(view["slots"]["review"]["line"], format!("review: sol-loop (Skill tool), args: {args} [user]"));
    let (review, line) = review_slot_line(&s.h, &docs).await;
    assert_eq!(review["args"], args, "{review}");
    assert_eq!(view["slots"]["review"]["line"], line, "the board shows what inspan slots prints");
    assert_eq!(workflow_doctor_problems(&s.h), Vec::<String>::new());

    let r = s.put("/api/settings/workflow/review", json!({"value": "sol-loop"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    assert_eq!(read_workflow_config(&s.h), want, "saving the same review skill keeps the args");
    let r = s
        .put(
            "/api/settings/workflow/reviewArgs",
            json!({"value": {"skill": "sol-loop", "args": "--strict"}}),
            Some(&s.csrf()),
        )
        .await;
    assert_eq!(r.status(), 200);
    let r = s.put("/api/settings/workflow/review", json!({"value": "pr"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    want["review"] = json!("pr");
    assert_eq!(read_workflow_config(&s.h), want, "another review skill drops the args written for the old one");
    let r = s
        .put("/api/settings/workflow/reviewArgs", json!({"value": {"skill": "pr", "args": args}}), Some(&s.csrf()))
        .await;
    assert_eq!(r.status(), 200);
    want["review"] = json!({"skill": "pr", "args": args});
    assert_eq!(read_workflow_config(&s.h), want);

    let r = s.delete("/api/settings/workflow/reviewArgs", Some(&s.csrf())).await;
    assert_eq!(r.status(), 400, "an unchecked clear is refused");
    let clear = json!({"value": {"skill": "sol-loop", "args": null}});
    let r = s.put("/api/settings/workflow/reviewArgs", clear, Some(&s.csrf())).await;
    assert_eq!(r.status(), 400, "a clear for another skill is refused");
    let clear = json!({"value": {"skill": "pr", "args": null}});
    let r = s.put("/api/settings/workflow/reviewArgs", clear.clone(), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let view: Value = r.json().await.unwrap();
    want["review"] = json!("pr");
    assert_eq!(read_workflow_config(&s.h), want, "clear drops only review.args");
    assert_eq!(view["slots"]["reviewArgs"]["set"], false, "{view}");
    let (review, _) = review_slot_line(&s.h, &docs).await;
    assert_eq!(review["args"], Value::Null, "{review}");

    let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
    let r = s.put("/api/settings/workflow/reviewArgs", clear, Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before, "clearing unset args writes nothing");
}

#[tokio::test]
async fn board_workflow_review_args_reject_bad_input_and_a_review_with_no_skill() {
    let s = workflow_server().await;
    let mut cfg: Value = serde_json::from_str(WORKFLOW_BASE).unwrap();
    let cases: Vec<(Option<Value>, Value, &str)> = vec![
        (Some(json!("sol-loop")), json!({"skill": "sol-loop", "args": ""}), "non-empty string"),
        (Some(json!("sol-loop")), json!({"skill": "sol-loop", "args": "   "}), "non-empty string"),
        (Some(json!("sol-loop")), json!({"skill": "sol-loop", "args": 3}), "non-empty string"),
        (Some(json!("sol-loop")), json!("rounds=2"), "give {skill, args}"),
        (Some(json!("sol-loop")), json!({"args": "rounds=2"}), "give {skill, args}"),
        (Some(json!("sol-loop")), json!({"skill": "sol-loop", "args": "x", "extra": 1}), "give {skill, args}"),
        (Some(json!("sol-loop")), Value::Null, "give {skill, args}"),
        (Some(json!("sol-loop")), json!(["sol-loop", "rounds=2"]), "give {skill, args}"),
        (Some(json!({"skill": "sol-loop", "args": "rounds=2"})), json!({"skill": "sol-loop"}), "give {skill, args}"),
        (None, json!({"skill": "sol-loop", "args": null}), "review uses the default skill"),
        (Some(Value::Null), json!({"skill": "sol-loop", "args": null}), "review is off"),
        (Some(json!("pr")), json!({"skill": "sol-loop", "args": null}), "the review skill is now pr, not sol-loop"),
        (
            Some(json!("pr")),
            json!({"skill": "sol-loop", "args": "rounds=2"}),
            "the review skill is now pr, not sol-loop",
        ),
        (None, json!({"skill": "sol-loop", "args": "rounds=2"}), "review uses the default skill"),
        (Some(Value::Null), json!({"skill": "sol-loop", "args": "rounds=2"}), "review is off"),
    ];
    for (review, value, want) in cases {
        match &review {
            Some(r) => cfg["review"] = r.clone(),
            None => {
                cfg.as_object_mut().unwrap().remove("review");
            }
        }
        write_workflow_config(&s.h, cfg.clone());
        let before = std::fs::read(workflow_config_path(&s.h)).unwrap();
        let r = s.put("/api/settings/workflow/reviewArgs", json!({"value": value}), Some(&s.csrf())).await;
        assert_eq!(r.status(), 400, "{review:?} {value}");
        let err: Value = r.json().await.unwrap();
        assert!(err["error"].as_str().unwrap().contains(want), "{value}: {err}");
        assert_eq!(std::fs::read(workflow_config_path(&s.h)).unwrap(), before, "{value} changed the file");
    }
}

#[tokio::test]
async fn board_workflow_view_shows_repo_review_args() {
    let s = workflow_server().await;
    let widgets = s.h.dir.path().join("widgets");
    std::fs::write(
        widgets.join(".t3-workflow.json"),
        r#"{"version": 1, "review": {"skill": "sol-loop", "args": "rounds=2"}}"#,
    )
    .unwrap();
    write_workflow_config(&s.h, json!({"version": 1, "review": {"skill": "pr", "args": "rounds=4"}}));
    let view = s.get("/api/settings/workflow").await;
    let ovr: Vec<&Value> =
        view["repoOverrides"].as_array().unwrap().iter().filter(|o| o["slot"] == "reviewArgs").collect();
    assert_eq!(ovr.len(), 1, "{view}");
    assert_eq!(ovr[0]["title"], "p-widgets");
    assert_eq!(ovr[0]["source"], ".t3-workflow.json");
    assert_eq!(ovr[0]["line"], "args: rounds=2");
    assert_eq!(view["slots"]["reviewArgs"]["value"], "rounds=4", "repo overrides stay out of the user view");

    std::fs::write(widgets.join(".t3-workflow.json"), r#"{"version": 1, "review": null}"#).unwrap();
    let view = s.get("/api/settings/workflow").await;
    let ovr: Vec<&Value> =
        view["repoOverrides"].as_array().unwrap().iter().filter(|o| o["slot"] == "reviewArgs").collect();
    assert_eq!(ovr.len(), 1, "a repo that turns review off is listed too: {view}");
    assert_eq!(ovr[0]["line"], "args: none (review off)");
}

#[tokio::test]
async fn board_workflow_view_shows_a_repo_reviewer_override() {
    let s = workflow_server().await;
    let widgets = s.h.dir.path().join("widgets");
    std::fs::write(
        widgets.join(".t3-workflow.json"),
        r#"{"version": 1, "models": {"reviewer": [{"model": "gpt-6.2-sol", "effort": "high"}, {"pool": "opus"}]}}"#,
    )
    .unwrap();
    write_workflow_config(&s.h, json!({"version": 1, "models": {"reviewer": {"pool": "opus"}}}));
    let view = s.get("/api/settings/workflow").await;
    let ovr: Vec<&Value> =
        view["repoOverrides"].as_array().unwrap().iter().filter(|o| o["slot"] == "reviewer").collect();
    assert_eq!(ovr.len(), 1, "{view}");
    assert_eq!(ovr[0]["title"], "p-widgets");
    assert_eq!(ovr[0]["source"], ".t3-workflow.json");
    let line = ovr[0]["line"].as_str().unwrap();
    assert!(line.starts_with("model reviewer: ") && line.contains("chain [0] gpt-6.2-sol effort high"), "{line}");
    assert_eq!(view["slots"]["reviewer"]["effective"]["source"], "user", "repo overrides stay out of the user view");
}

#[tokio::test]
async fn board_workflow_view_marks_a_user_repo_override_with_its_layer_and_value() {
    let s = workflow_server().await;
    let widgets = s.h.dir.path().join("widgets");
    let git = |args: &[&str]| {
        inspan::platform::git().arg("-C").arg(&widgets).args(args).output().is_ok_and(|o| o.status.success())
    };
    if !git(&["init", "-q"]) || !git(&["remote", "add", "origin", "https://github.com/acme/widgets.git"]) {
        return;
    }
    std::fs::write(widgets.join(".inspan.json"), r#"{"version": 1, "passes": ["unslop"]}"#).unwrap();
    write_workflow_config(
        &s.h,
        json!({
            "version": 1,
            "review": {"skill": "pr", "args": "rounds=4"},
            "models": {"reviewer": {"pool": "opus"}},
            "repos": {"Acme/Widgets": {
                "review": {"skill": "sol-loop", "args": "rounds=2"},
                "models": {"reviewer": {"pool": "opus"}}
            }}
        }),
    );
    let view = s.get("/api/settings/workflow").await;
    let ovr = view["repoOverrides"].as_array().unwrap();
    let of = |slot: &str| ovr.iter().find(|o| o["slot"] == slot).cloned().unwrap_or_else(|| panic!("{slot}: {view}"));
    let passes = of("passes");
    assert_eq!((passes["layer"].as_str(), passes["source"].as_str()), (Some("repo"), Some(".inspan.json")));
    assert!(passes.get("key").is_none(), "{passes}");
    for slot in ["review", "reviewArgs", "reviewer"] {
        let e = of(slot);
        assert_eq!(e["title"], "p-widgets", "{e}");
        assert_eq!((e["layer"].as_str(), e["source"].as_str()), (Some("user"), Some("user repo override")), "{e}");
        assert_eq!(e["key"], "Acme/Widgets", "{e}");
    }
    assert_eq!(of("review")["value"], json!({"skill": "sol-loop", "args": "rounds=2"}));
    assert_eq!(of("reviewArgs")["value"], "rounds=2");
    assert_eq!(of("reviewArgs")["line"], "args: rounds=2");
    assert_eq!(of("reviewer")["value"], json!({"pool": "opus"}));
    assert_eq!(view["slots"]["reviewArgs"]["value"], "rounds=4", "the override stays out of the user view");
    assert_eq!(
        view["userRepos"],
        json!([{"key": "Acme/Widgets", "value": {
            "review": {"skill": "sol-loop", "args": "rounds=2"},
            "models": {"reviewer": {"pool": "opus"}}
        }, "errors": [], "editable": true}])
    );

    std::fs::write(widgets.join(".inspan.json"), r#"{"version": 1, "review": {"skill": "pr", "args": "rounds=1"}}"#)
        .unwrap();
    let view = s.get("/api/settings/workflow").await;
    let rows: Vec<&Value> =
        view["repoOverrides"].as_array().unwrap().iter().filter(|o| o["slot"] == "review").collect();
    assert_eq!(rows.len(), 1, "only the winning row is an override: {view}");
    assert_eq!(rows[0]["layer"], "user");
    let hidden: Vec<&Value> =
        view["shadowedOverrides"].as_array().unwrap().iter().filter(|o| o["slot"] == "review").collect();
    assert_eq!(hidden.len(), 1, "{view}");
    assert_eq!((hidden[0]["layer"].as_str(), hidden[0]["source"].as_str()), (Some("repo"), Some(".inspan.json")));
    assert_eq!((hidden[0]["title"].as_str(), hidden[0]["shadowed"].as_bool()), (Some("p-widgets"), Some(true)));
    let again = s.get("/api/settings/workflow").await;
    for field in ["repoOverrides", "shadowedOverrides", "userRepos"] {
        assert_eq!(again[field], view[field], "a cached resolution keeps {field}");
    }
}

async fn put_override(s: &Srv, slot: &str, repo: &str, value: Value, rev: u64) -> (u16, Value) {
    let body = json!({"repo": repo, "value": value, "rev": rev});
    let r = s.put(&format!("/api/settings/workflow/repos/{slot}"), body, Some(&s.csrf())).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn clear_override(s: &Srv, slot: &str, repo: &str, rev: u64) -> (u16, Value) {
    let body = json!({"repo": repo, "rev": rev});
    let r = s.delete_json(&format!("/api/settings/workflow/repos/{slot}"), body, Some(&s.csrf())).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

fn rev_of(view: &Value) -> u64 {
    view["modelsRev"].as_u64().unwrap_or_else(|| panic!("no modelsRev: {view}"))
}

#[tokio::test]
async fn board_repo_override_routes_set_and_clear_each_slot_under_the_matching_key() {
    let s = workflow_server().await;
    write_workflow_config(
        &s.h,
        json!({"version": 1, "passes": ["unslop"], "repos": {"Acme/Widgets": {"passes": ["pr"]}}}),
    );
    let mut rev = rev_of(&s.get("/api/settings/workflow").await);
    let lab = "gitlab.acme.example/team/widgets";

    let (code, view) = put_override(&s, "passes", "acme/widgets", json!(["sol-loop", "unslop"]), rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    let (code, view) =
        put_override(&s, "reviewer", "ACME/widgets", json!([{"mode": "pool", "pool": "opus"}]), rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    let (code, view) = put_override(&s, "review", lab, json!("sol-loop"), rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    let (code, view) = put_override(&s, "reviewArgs", lab, json!({"skill": "sol-loop", "args": "rounds=2"}), rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    let (code, view) = put_override(&s, "review", lab, json!("sol-loop"), rev).await;
    assert_eq!(code, 200, "saving the same skill keeps its arguments: {view}");
    rev = rev_of(&view);
    let (code, view) =
        put_override(&s, "delivery", lab, json!({"mode": "tag-deploy", "skill": "deploy-prod"}), rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    assert_eq!(
        read_workflow_config(&s.h),
        json!({"version": 1, "passes": ["unslop"], "repos": {
            "Acme/Widgets": {"passes": ["sol-loop", "unslop"], "models": {"reviewer": {"pool": "opus"}}},
            lab: {"review": {"skill": "sol-loop", "args": "rounds=2"}, "delivery": {"mode": "tag-deploy", "skill": "deploy-prod"}}
        }}),
        "a key that differs only in case edits the saved entry"
    );
    let keys: Vec<&str> = view["userRepos"].as_array().unwrap().iter().map(|e| e["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["Acme/Widgets", lab], "{view}");

    let (code, view) = clear_override(&s, "reviewArgs", lab, rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    assert_eq!(
        read_workflow_config(&s.h)["repos"][lab]["review"],
        "sol-loop",
        "clearing the arguments keeps the skill"
    );
    for (slot, repo) in [("reviewer", "acme/widgets"), ("passes", "acme/widgets"), ("review", lab)] {
        let (code, view) = clear_override(&s, slot, repo, rev).await;
        assert_eq!(code, 200, "{slot}: {view}");
        rev = rev_of(&view);
    }
    assert_eq!(
        read_workflow_config(&s.h),
        json!({"version": 1, "passes": ["unslop"], "repos": {lab: {"delivery": {"mode": "tag-deploy", "skill": "deploy-prod"}}}}),
        "an emptied entry is removed"
    );
    let (code, view) = clear_override(&s, "delivery", lab, rev).await;
    assert_eq!(code, 200, "{view}");
    rev = rev_of(&view);
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1, "passes": ["unslop"]}), "the last entry drops repos");
    let (code, view) = clear_override(&s, "passes", "acme/widgets", rev).await;
    assert_eq!(code, 200, "clearing an unset override succeeds: {view}");
    assert_eq!(rev_of(&view), rev, "and writes nothing");
}

#[tokio::test]
async fn board_repo_override_routes_refuse_a_bad_value_and_a_stale_revision() {
    let s = workflow_server().await;
    let saved = json!({"version": 1, "repos": {"acme/widgets": {"passes": ["pr"]}}});
    write_workflow_config(&s.h, saved.clone());
    let rev = rev_of(&s.get("/api/settings/workflow").await);

    let refusals = [
        ("passes", "acme/widgets", json!(["nope"]), r#"repos["acme/widgets"].passes[0]: skill nope is not installed"#),
        (
            "delivery",
            "acme/widgets",
            json!({"mode": "tag-deploy"}),
            r#"workflow.json.repos["acme/widgets"].delivery: tag-deploy needs a deploy skill"#,
        ),
        (
            "credentials",
            "acme/widgets",
            json!([{"match": "(", "skill": "pr"}]),
            r#"repos["acme/widgets"].credentials[0]"#,
        ),
        ("reviewArgs", "acme/widgets", json!({"skill": "pr", "args": "x"}), "sets no review skill"),
        ("passes", "widgets", json!(["pr"]), "is not a repository"),
        ("passes", " acme/widgets", json!(["pr"]), "is not a repository"),
        ("models", "acme/widgets", json!({}), "is not a workflow slot"),
    ];
    for (slot, repo, value, said) in refusals {
        let (code, body) = put_override(&s, slot, repo, value, rev).await;
        assert_eq!(code, 400, "{slot}: {body}");
        assert!(body["error"].as_str().unwrap().contains(said), "{slot}: {body}");
    }
    assert_eq!(read_workflow_config(&s.h), saved, "a refused override writes nothing");

    let (code, body) = put_override(&s, "passes", "acme/widgets", json!(["unslop"]), rev + 1).await;
    assert_eq!(code, 409, "{body}");
    assert!(body["error"].as_str().unwrap().contains("changed since Settings loaded it"), "{body}");
    let (code, body) = clear_override(&s, "passes", "acme/widgets", rev.wrapping_sub(1)).await;
    assert_eq!(code, 409, "{body}");
    assert_eq!(read_workflow_config(&s.h), saved, "a stale revision writes nothing");

    let outside = json!({"version": 1, "repos": {"acme/widgets": {"passes": ["unslop"]}}});
    write_workflow_config(&s.h, outside.clone());
    let (code, body) = put_override(&s, "passes", "acme/widgets", json!(["pr"]), rev).await;
    assert_eq!(code, 409, "an edit made outside the board makes the revision stale: {body}");
    let rev = rev_of(&s.get("/api/settings/workflow").await);
    let body = json!({"repo": "acme/widgets", "value": ["pr"], "rev": rev, "session": "an earlier run"});
    let r = s.put("/api/settings/workflow/repos/passes", body, Some(&s.csrf())).await;
    assert_eq!(r.status().as_u16(), 409, "a revision from another service run is stale");
    assert_eq!(read_workflow_config(&s.h), outside, "neither stale write lands");

    write_workflow_config(&s.h, json!({"version": 1, "repos": {"acme/widgets": {"passes": "pr", "review": "pr"}}}));
    let view = s.get("/api/settings/workflow").await;
    let errors = &view["userRepos"][0]["errors"];
    assert_eq!(errors.as_array().map(Vec::len), Some(1), "{view}");
    assert_eq!(errors[0]["slot"], "passes", "{view}");
    assert!(
        errors[0]["error"].as_str().unwrap().starts_with(r#"workflow.json.repos["acme/widgets"].passes"#),
        "{view}"
    );
    let (code, view) = put_override(&s, "passes", "acme/widgets", json!(["pr"]), rev_of(&view)).await;
    assert_eq!(code, 200, "the broken row is fixed in place: {view}");
    assert_eq!(view["userRepos"][0]["errors"], json!([]), "{view}");
}

#[tokio::test]
async fn board_repo_override_routes_repair_one_broken_entry_while_others_stay_broken() {
    let s = workflow_server().await;
    let saved = json!({"version": 1, "repos": {"acme/widgets": {"passes": ["pr"]}}});
    write_workflow_config(&s.h, saved.clone());
    let rev = rev_of(&s.get("/api/settings/workflow").await);
    let r = s
        .put("/api/settings/workflow/repos/review", json!({"repo": "acme/widgets", "rev": rev}), Some(&s.csrf()))
        .await;
    assert!(r.status().is_client_error(), "a PUT with no value is refused: {}", r.status());
    assert_eq!(read_workflow_config(&s.h), saved, "a PUT with no value writes nothing");

    write_workflow_config(
        &s.h,
        json!({"version": 1, "repos": {
            "acme/widgets": {"passes": "pr", "credentials": "x"},
            "acme/gadgets": {"passes": "x"},
            "acme/tools": {"models": "x"},
            "acme/parts": {"review": {"args": "--strict"}, "passes": ["pr"]},
        }}),
    );
    let view = s.get("/api/settings/workflow").await;
    let tools = view["userRepos"].as_array().unwrap().iter().find(|u| u["key"] == "acme/tools").unwrap();
    assert_eq!(tools["errors"][0]["slot"], "reviewer", "{view}");
    let (code, view) = clear_override(&s, "reviewer", "acme/tools", rev_of(&view)).await;
    assert_eq!(code, 200, "a broken models block is removed with the reviewer: {view}");
    assert!(read_workflow_config(&s.h)["repos"].get("acme/tools").is_none());
    let (code, view) = put_override(&s, "passes", "acme/widgets", json!(["pr"]), rev_of(&view)).await;
    assert_eq!(code, 200, "one row is fixed while others stay broken: {view}");
    let (code, view) = clear_override(&s, "reviewArgs", "acme/parts", rev_of(&view)).await;
    assert_eq!(code, 200, "{view}");
    let repos = &read_workflow_config(&s.h)["repos"];
    assert_eq!(repos["acme/widgets"], json!({"passes": ["pr"], "credentials": "x"}));
    assert_eq!(repos["acme/gadgets"], json!({"passes": "x"}));
    assert_eq!(repos["acme/parts"], json!({"passes": ["pr"]}), "arguments with no skill leave no review behind");

    write_workflow_config(
        &s.h,
        json!({"version": 1, "repos": {"acme/tools": {"models": {"worker": 5, "reviewer": {"pool": "opus"}}}}}),
    );
    let view = s.get("/api/settings/workflow").await;
    let errors = view["userRepos"][0]["errors"].as_array().unwrap();
    assert!(
        !errors.is_empty() && errors.iter().all(|e| e["slot"].is_null()),
        "a worker problem is not the reviewer's: {view}"
    );

    write_workflow_config(
        &s.h,
        json!({"version": 1, "repos": {"Acme/Widgets": {"passes": ["pr"]}, "acme/widgets": {"passes": ["unslop"]}}}),
    );
    let rev = rev_of(&s.get("/api/settings/workflow").await);
    let (code, view) = clear_override(&s, "passes", "acme/widgets", rev).await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(read_workflow_config(&s.h)["repos"], json!({"Acme/Widgets": {"passes": ["pr"]}}), "the exact key wins");
}

#[tokio::test]
async fn board_repo_override_clear_keeps_the_only_deploy_skill_of_a_tag_deploy_repo() {
    let s = workflow_server().await;
    let widgets = s.h.dir.path().join("widgets");
    let git = |args: &[&str]| {
        inspan::platform::git().arg("-C").arg(&widgets).args(args).output().is_ok_and(|o| o.status.success())
    };
    if !git(&["init", "-q"]) || !git(&["remote", "add", "origin", "https://github.com/acme/widgets.git"]) {
        return;
    }
    std::fs::write(widgets.join(".inspan.json"), r#"{"version": 1, "delivery": {"mode": "tag-deploy"}}"#).unwrap();
    let saved = json!({"version": 1, "repos": {"acme/widgets": {"delivery": {"skill": "pr"}}}});
    write_workflow_config(&s.h, saved.clone());
    let rev = rev_of(&s.get("/api/settings/workflow").await);
    let (code, body) = clear_override(&s, "delivery", "acme/widgets", rev).await;
    assert_eq!(code, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("no deploy skill"), "{body}");
    assert_eq!(read_workflow_config(&s.h), saved);
}

#[tokio::test]
async fn board_workflow_view_offers_project_and_ticket_repos_for_an_override() {
    let s = workflow_server().await;
    let widgets = s.h.dir.path().join("widgets");
    let git = |args: &[&str]| {
        inspan::platform::git().arg("-C").arg(&widgets).args(args).output().is_ok_and(|o| o.status.success())
    };
    if !git(&["init", "-q"]) || !git(&["remote", "add", "origin", "git@github.com:acme/widgets.git"]) {
        return;
    }
    for (t, issue) in [
        ("mcp:t1", "acme/gadgets#3"),
        ("mcp:t2", "PROJ-12"),
        ("mcp:t3", "gitlab.acme.example/team/tools#4"),
        ("mcp:t4", "ACME/Widgets#9"),
    ] {
        s.h.fake.put(thread(t, "idle", &at(0)));
        s.h.wf(t, "join", json!({"parent": BOARD, "label": issue, "role": "ticket", "issue": issue})).await;
    }
    let view = s.get("/api/settings/workflow").await;
    assert_eq!(
        view["repoChoices"],
        json!([
            {"key": "acme/gadgets", "title": null, "kind": "ticket"},
            {"key": "acme/widgets", "title": "p-widgets", "kind": "project"},
            {"key": "gitlab.acme.example/team/tools", "title": null, "kind": "ticket"},
        ]),
        "{view}"
    );
}

#[tokio::test]
async fn state_reports_capacity_and_each_links_stall_fields() {
    let h = H::new();
    for t in ["mcp:t1", "mcp:t2", "mcp:t3", "mcp:w1"] {
        h.fake.put(thread(t, "idle", &at(0)));
    }
    h.tick(0).await;
    for (t, label, issue) in [
        ("mcp:t1", "widgets#1", "acme/widgets#1"),
        ("mcp:t2", "PROJ-12", "PROJ-12"),
        ("mcp:t3", "widgets#41", "gitlab.acme.example/team/widgets#41"),
    ] {
        h.wf(t, "join", json!({"parent": BOARD, "label": label, "role": "ticket", "issue": issue})).await;
    }
    h.tick(5).await;
    h.wf("mcp:w1", "join", json!({"parent": "mcp:t1", "label": "widgets#1 PR", "role": "worker"})).await;
    h.fake.update("mcp:w1", json!({"status": "running"}));
    h.tick(10).await;
    h.wf("mcp:t2", "send", json!({"kind": "blocker", "body": "**ACTION NEEDED:** pick a schema"})).await;
    h.tick(15).await;
    h.wf("mcp:t3", "send", json!({"kind": "gate", "gate": "scope", "body": "**ACTION NEEDED:** settle the scope"}))
        .await;

    let st = snapshot(&h);
    let cap = st["maxTicketsTotal"].as_u64().unwrap();
    assert_eq!(
        st["capacity"],
        json!({"slotsUsed": 3, "slotsCap": cap, "slotsFree": cap - 3, "activeWorkUsed": 3, "activeWorkCap": cap,
               "activeWorkFree": cap - 3, "activeRunningWorkers": 1,
               "waitingPersonOpenTickets": 2, "waitingPersonLaunchOffers": 0}),
        "{st}"
    );
    assert_eq!(st["stallThresholdMins"], 120);
    let node = |label: &str| st["tree"].as_array().unwrap().iter().find(|t| t["label"] == label).unwrap().clone();
    let (t1, t2, t3) = (node("widgets#1"), node("PROJ-12"), node("widgets#41"));
    assert_eq!([&t1["tracker"], &t2["tracker"], &t3["tracker"]], [&json!("github"), &json!("jira"), &json!("gitlab")]);
    assert_eq!(t1["upAt"], at(0));
    assert_eq!(t1["lastProgressAt"], at(5), "a worker's later activity counts: {t1}");
    let w1 = &t1["workers"][0];
    assert_eq!((w1["busySince"].clone(), w1["lastProgressAt"].clone()), (json!(at(10)), json!(at(5))), "{w1}");
    assert_eq!(t2["lastProgressAt"], at(10), "{t2}");
    assert_eq!((t3["gate"].clone(), t3["gateSince"].clone()), (json!("scope"), json!(at(15))), "{t3}");
    for t in [&t1, &t2, &t3] {
        assert_eq!((t["nudges"].clone(), t["escalated"].clone()), (json!(0), json!(false)), "{t}");
        assert!(t.get("isEpicWatcher").is_none(), "{t}");
    }
    assert!(t1.get("gateSince").is_none() && t1.get("busySince").is_none(), "{t1}");
    assert_eq!([&t1["activeSlots"], &t2["activeSlots"], &t3["activeSlots"]], [&json!(1), &json!(1), &json!(1)]);
}

#[tokio::test]
async fn each_open_ticket_reports_the_execution_slots_it_holds() {
    let h = H::new();
    for t in ["mcp:t1", "mcp:t2", "mcp:w1", "mcp:w2"] {
        h.fake.put(thread(t, "idle", &at(0)));
    }
    h.tick(0).await;
    for (t, label) in [("mcp:t1", "widgets#1"), ("mcp:t2", "widgets#2")] {
        h.wf(t, "join", json!({"parent": BOARD, "label": label, "role": "ticket", "issue": format!("acme/{label}")}))
            .await;
    }
    for w in ["mcp:w1", "mcp:w2"] {
        h.wf(w, "join", json!({"parent": "mcp:t1", "label": format!("{w} PR"), "role": "worker"})).await;
    }
    h.wf("mcp:t2", "pause", json!({})).await;
    h.tick(1).await;

    let st = snapshot(&h);
    let slots = |label: &str| {
        st["tree"].as_array().unwrap().iter().find(|t| t["label"] == label).unwrap()["activeSlots"].clone()
    };
    assert_eq!(
        (slots("widgets#1"), slots("widgets#2")),
        (json!(2), json!(0)),
        "a fan-out holds two, a paused ticket none: {st}"
    );
    assert_eq!((&st["capacity"]["activeWorkUsed"], &st["capacity"]["slotsUsed"]), (&json!(2), &json!(2)), "{st}");
}

#[test]
fn launch_shorthand_takes_a_project_name_and_an_issue_number() {
    use inspan::launch_line::shorthand;
    let named = |name: &str, n: u64| Some((name.to_string(), n));
    assert_eq!(shorthand("widgets#380"), named("widgets", 380));
    assert_eq!(shorthand("widgets issue 380"), named("widgets", 380));
    assert_eq!(shorthand("Widgets Issue #380"), named("Widgets", 380));
    assert_eq!(shorthand("widgets #380"), named("widgets", 380));
    assert_eq!(shorthand("acme/widgets issue 7"), named("acme/widgets", 7));
    assert_eq!(shorthand("Gadget  Shop issue 5"), named("Gadget Shop", 5));
    assert_eq!(shorthand("Gadget Shop#5"), named("Gadget Shop", 5));
    assert_eq!(shorthand("Support Issue#380"), named("Support Issue", 380));
    assert_eq!(shorthand("Support issue #380"), named("Support", 380));
    for bad in [
        "widgets",
        "issue 380",
        "issue #380",
        "widgets 380",
        "widgets#0",
        "widgets#07",
        "#5",
        "a b c d",
        "widgets issue x",
        "https://example.com/x#5",
    ] {
        assert_eq!(shorthand(bad), None, "{bad}");
    }
    use inspan::launch_line::bare_number;
    for (line, n) in [("issue 380", 380), ("Issue #380", 380), ("issue#7", 7), ("#5", 5), ("42", 42)] {
        assert_eq!(bare_number(line), Some(n), "{line}");
    }
    for bad in ["issues 3", "issue", "#0", "issue 07", "widgets 380", "380 widgets"] {
        assert_eq!(bare_number(bad), None, "{bad}");
    }
}

async fn shorthand_board(trackers: Value) -> Srv {
    let h = H::build(Vec::new(), Config::from_value(json!({ "trackers": trackers })).unwrap());
    let s = start(h).await;
    let mut gadgets = project("p-gadgets", "/src/gadgets");
    gadgets["title"] = json!("Gadget Shop");
    s.h.fake.set_projects(vec![
        project("p-widgets", "/src/widgets"),
        gadgets,
        project("p-api", "/src/api"),
        project("p-scratch", "/src/scratch"),
        project("p-fork", "/src/fork"),
        project("p-lab", "/src/lab"),
    ]);
    s.h.remotes.set("/src/lab", "http://token@gitlab.lab.example:8080/team/lab.git");
    s.h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    s.h.remotes.set("/src/gadgets", "git@github.com:acme/gadgets.git");
    s.h.remotes.set("/src/api", "git@gitlab.acme.example:team/api.git");
    s.h.remotes.set("/src/fork", "git@github.com:other/gizmo.git");
    s
}

#[tokio::test]
async fn launch_resolves_project_shorthand_through_launch_ticket() {
    let s = shorthand_board(json!({ "jira": { "MAPPED": "p-api" } })).await;
    let issues = ["p-widgets issue 380", "Gadget Shop #5", "gadgets#6", "api#9", "mapped#4", "lab#2", "acme/widgets#1"];
    let r = s.post("/api/launch", json!({ "issues": issues }), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    let got: Vec<(Value, Value, Value, Value)> = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["ok"].clone(), x["issue"].clone(), x["resolution"].clone(), x["resolved"].clone()))
        .collect();
    assert_eq!(
        got,
        [
            (json!(true), json!("p-widgets issue 380"), json!("shorthand"), json!("acme/widgets#380")),
            (json!(true), json!("Gadget Shop #5"), json!("shorthand"), json!("acme/gadgets#5")),
            (json!(true), json!("gadgets#6"), json!("shorthand"), json!("acme/gadgets#6")),
            (json!(true), json!("api#9"), json!("shorthand"), json!("gitlab.acme.example/team/api#9")),
            (json!(true), json!("mapped#4"), json!("shorthand"), json!("MAPPED-4")),
            (
                json!(true),
                json!("lab#2"),
                json!("shorthand"),
                json!("http://gitlab.lab.example:8080/team/lab/-/issues/2")
            ),
            (json!(true), json!("acme/widgets#1"), json!("ref"), Value::Null),
        ],
        "{body}"
    );
    let launched = s.h.fake.launched();
    let placed: Vec<(Value, Value)> = launched.iter().map(|l| (l["title"].clone(), l["projectId"].clone())).collect();
    assert_eq!(
        placed,
        [
            (json!("widgets#380: https://github.com/acme/widgets/issues/380"), json!("p-widgets")),
            (json!("gadgets#5: https://github.com/acme/gadgets/issues/5"), json!("p-gadgets")),
            (json!("gadgets#6: https://github.com/acme/gadgets/issues/6"), json!("p-gadgets")),
            (json!("api#9: https://gitlab.acme.example/team/api/-/issues/9"), json!("p-api")),
            (json!("MAPPED-4"), json!("p-api")),
            (json!("lab#2: http://gitlab.lab.example:8080/team/lab/-/issues/2"), json!("p-lab")),
            (json!("widgets#1: https://github.com/acme/widgets/issues/1"), json!("p-widgets")),
        ]
    );
}

async fn twin_board() -> Srv {
    let s = shorthand_board(json!({})).await;
    s.h.fake.set_projects(vec![
        project("p-widgets", "/src/widgets"),
        project("p-scratch", "/src/scratch"),
        project("p-twin", "/src/twin"),
    ]);
    s.h.remotes.set("/src/twin", "git@github.com:other/widgets.git");
    s
}

async fn launch(s: &Srv, issues: Value) -> Vec<Value> {
    let r = s.post("/api/launch", json!({ "issues": issues }), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    body["results"].as_array().unwrap().clone()
}

#[tokio::test]
async fn ambiguous_launch_lines_ask_which_project_and_launch_nothing() {
    let s = twin_board().await;
    let got = launch(&s, json!(["issue 380", "widgets#4", "p-scratch#2"])).await;
    let options = |n: u64| {
        json!([
            {"project": "p-widgets", "title": "p-widgets", "issue": format!("acme/widgets#{n}")},
            {"project": "p-twin", "title": "p-twin", "issue": format!("other/widgets#{n}")},
        ])
    };
    assert_eq!(
        got,
        [
            json!({"ok": false, "issue": "issue 380", "resolution": "clarify",
                   "question": "Which project is issue 380 in?", "options": options(380)}),
            json!({"ok": false, "issue": "widgets#4", "resolution": "clarify",
                   "question": "\"widgets\" matches several T3 projects. Which one is #4 in?",
                   "options": [options(4)[1].clone(), options(4)[0].clone()]}),
            json!({"ok": false, "issue": "p-scratch#2", "resolution": "unresolved",
                   "error": "T3 project \"p-scratch\" has no git remote to take issue numbers from"}),
        ]
    );
    assert!(s.h.fake.launched().is_empty());
    assert!(cards(&s.h).is_empty());
}

#[tokio::test]
async fn a_bare_issue_number_counts_jira_mapped_projects_as_candidates() {
    let s = shorthand_board(json!({ "jira": { "MAPPED": "p-scratch", "WID": "p-widgets" } })).await;
    s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-scratch", "/src/scratch")]);
    let got = launch(&s, json!(["issue 380"])).await;
    let issues: Vec<&Value> = got[0]["options"].as_array().unwrap().iter().map(|o| &o["issue"]).collect();
    assert_eq!(issues, [&json!("acme/widgets#380"), &json!("MAPPED-380"), &json!("WID-380")], "{got:?}");
    let again = launch(&s, json!([{ "issue": "issue 380", "answer": "p-widgets" }])).await;
    let issues: Vec<&Value> = again[0]["options"].as_array().unwrap().iter().map(|o| &o["issue"]).collect();
    assert_eq!(issues, [&json!("acme/widgets#380"), &json!("WID-380")], "a reply naming both still asks: {again:?}");
    let done = launch(&s, json!([{ "issue": "issue 380", "answer": "wid" }])).await;
    assert_eq!((&done[0]["ok"], &done[0]["resolved"]), (&json!(true), &json!("WID-380")), "{done:?}");
    assert_eq!(s.h.fake.launched().len(), 1);
    s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-lab", "/src/lab")]);
    let lab = launch(&s, json!([{ "issue": "issue 2", "answer": "team/lab" }])).await;
    assert_eq!(lab[0]["resolved"], "http://gitlab.lab.example:8080/team/lab/-/issues/2", "{lab:?}");
}

#[tokio::test]
async fn a_clarified_launch_line_completes_without_retyping() {
    let s = twin_board().await;
    let asked = launch(&s, json!(["issue 380"])).await;
    let pick = &asked[0]["options"][1];
    let picked = launch(&s, json!([{ "issue": pick["issue"], "project": pick["project"] }])).await;
    assert_eq!((&picked[0]["ok"], &picked[0]["label"]), (&json!(true), &json!("widgets#380")), "{picked:?}");
    let answered = launch(&s, json!([{ "issue": "issue 381", "answer": "p-widgets" }])).await;
    assert_eq!(
        (&answered[0]["ok"], &answered[0]["resolution"], &answered[0]["resolved"]),
        (&json!(true), &json!("shorthand"), &json!("acme/widgets#381")),
        "{answered:?}"
    );
    let named = launch(&s, json!([{ "issue": "widgets#4", "answer": "p-twin" }])).await;
    assert_eq!(named[0]["resolved"], "other/widgets#4", "a reply picks from the named line's options: {named:?}");
    let placed: Vec<(Value, Value)> =
        s.h.fake.launched().iter().map(|l| (l["title"].clone(), l["projectId"].clone())).collect();
    assert_eq!(
        placed,
        [
            (json!("widgets#380: https://github.com/other/widgets/issues/380"), json!("p-twin")),
            (json!("widgets#381: https://github.com/acme/widgets/issues/381"), json!("p-widgets")),
            (json!("widgets#4: https://github.com/other/widgets/issues/4"), json!("p-twin")),
        ]
    );
}

fn answer_scratch(s: &Srv, thread: &str, text: &str) {
    s.h.fake.update(thread, json!({"status": "completed"}));
    s.h.fake.set_items(thread, vec![json!({"type": "assistant_message", "position": 1, "text": text})]);
}

#[tokio::test]
async fn a_mixed_launch_batch_resolves_its_free_text_lines_with_the_board_model() {
    let s = twin_board().await;
    let lines = ["acme/widgets#1", "the login bug, widgets issue 12", "inspan issue 380"];
    let got = launch(&s, json!(lines)).await;
    assert_eq!((&got[0]["ok"], &got[0]["resolution"]), (&json!(true), &json!("ref")), "{got:?}");
    for (slot, x) in got[1..].iter().enumerate() {
        assert_eq!(
            x,
            &json!({"ok": false, "pending": true, "issue": lines[slot + 1], "resolution": "model",
                    "resolve": "l1", "slot": slot})
        );
    }
    let launched = s.h.fake.launched();
    assert_eq!(launched.len(), 2, "{launched:?}");
    assert_eq!(launched[0]["projectId"], "p-widgets", "the mechanical line launches before the model answers");
    let scratch = &launched[1];
    assert_eq!((&scratch["scratch"], &scratch["interactionMode"]), (&json!(true), &json!("plan")));
    assert_eq!(scratch["runtimeMode"], "approval-required");
    assert!(scratch.get("message").is_none(), "{scratch}");
    let brief = s.h.fake.sent()[0]["message"].as_str().unwrap().to_string();
    for want in [
        "1. \"the login bug, widgets issue 12\"",
        "2. \"inspan issue 380\"",
        "id \"p-twin\", title \"p-twin\", its issue 41 is other/widgets#41",
        "id \"p-scratch\", title \"p-scratch\", no git remote",
        "STRICT RULE",
    ] {
        assert!(brief.contains(want), "{want} not in {brief}");
    }
    let blocked = s.h.exec_as("launch:2", "async () => wf.launchTicket({ issue: 'acme/widgets#9' })").await;
    assert!(blocked.is_error && blocked.text.contains("read-only"), "{}", blocked.text);
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["done"], false, "{status}");
    assert_eq!(s.get("/api/state").await["asks"], json!([]));

    answer_scratch(
        &s,
        "launch:2",
        r#"```json
{"lines": [
  {"line": 1, "issues": [{"issue": "acme/widgets#12", "project": "p-widgets"}]},
  {"line": 2, "question": "Which project holds issue 380?", "options": [
    {"project": "p-twin", "issue": "other/widgets#380"},
    {"project": "p-ghost", "issue": "ghost/repo#380"}
  ]}
]}
```"#,
    );
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    let launched = s.h.fake.launched();
    assert_eq!(
        (&launched[2]["title"], &launched[2]["projectId"]),
        (&json!("widgets#12: https://github.com/acme/widgets/issues/12"), &json!("p-widgets"))
    );
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["done"], true, "{status}");
    let resolved = &status["results"][0];
    assert_eq!((&resolved["ok"], &resolved["resolution"]), (&json!(true), &json!("model")), "{status}");
    let one = &resolved["launches"][0];
    assert_eq!(
        (&one["ok"], &one["label"], &one["resolved"], &one["issue"]),
        (&json!(true), &json!("widgets#12"), &json!("acme/widgets#12"), &json!(lines[1])),
        "{status}"
    );
    assert_eq!(
        status["results"][1],
        json!({"ok": false, "issue": lines[2], "resolution": "clarify", "question": "Which project holds issue 380?",
               "options": [{"project": "p-twin", "title": "p-twin", "issue": "other/widgets#380"}],
               "resolve": "l1", "slot": 1})
    );
    assert!(s.h.fake.organized().contains(&json!({"threadId": "launch:2", "action": "archive"})));
    assert_eq!(s.get("/api/state").await["asks"], json!([]));
}

#[tokio::test]
async fn launch_lines_the_board_model_cannot_resolve_fail_one_by_one() {
    let s = twin_board().await;
    let got = launch(&s, json!(["something vague", "widgets bug 7", "the big one", "maybe eight", "nine"])).await;
    assert!(got.iter().all(|x| x["pending"] == true), "{got:?}");
    answer_scratch(
        &s,
        "launch:1",
        r#"{"lines": [{"line": 1, "error": "No issue number."}, {"line": 2, "issues": [{"issue": "acme/widgets#7", "project": "p-ghost"}]},
            {"line": 4, "issues": [{"issue": "acme/widgets#8"}], "question": "Is it #8?", "options": []},
            {"line": 5, "issues": [{"issue": "acme/widgets#9"}]}]}"#,
    );
    s.h.app.wf.check_asks(None).await.unwrap();
    let status: Value = s.get("/api/launch/l1").await;
    let errors: Vec<&Value> = status["results"].as_array().unwrap().iter().map(|x| &x["error"]).collect();
    assert_eq!(
        errors,
        [
            &json!("No issue number."),
            &json!("the board model named T3 project \"p-ghost\", which T3 did not list"),
            &json!("the board model gave no answer for this line"),
            &Value::Null,
            &json!("the board model named no T3 project for acme/widgets#9"),
        ],
        "{status}"
    );
    assert_eq!(status["results"][3]["resolution"], "clarify", "a question wins over issues: {status}");
    assert_eq!(s.h.fake.launched().len(), 1);

    launch(&s, json!(["another vague line"])).await;
    let held = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#10' })").await;
    assert!(held.is_error && held.text.contains("launch resolver is running"), "{}", held.text);
    answer_scratch(&s, "launch:2", "I could not work it out.");
    s.h.app.wf.check_asks(None).await.unwrap();
    let status: Value = s.get("/api/launch/l2").await;
    assert_eq!(status["results"][0]["error"], "the board model did not answer with the JSON it was asked for");
    let missing = s.http.get(format!("{}/api/launch/l99", s.base)).send().await.unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn a_timed_out_launch_resolver_holds_anonymous_writes_until_it_stops() {
    let s = twin_board().await;
    launch(&s, json!(["something vague"])).await;
    s.h.fake.update("launch:1", json!({"status": "running", "latestRunId": "run:1"}));
    s.h.fake.fail_tool("t3_thread_read");
    s.h.clock.set(&at(10));
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "a failed read before the timeout keeps waiting");
    assert_eq!(s.get("/api/launch/l1").await["done"], false);
    s.h.fake.fail_tool("t3_thread_interrupt");
    s.h.clock.set(&at(120));
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "an unstopped resolver keeps polling");
    s.h.fake.clear_faults_on("t3_thread_read");
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["results"][0]["error"], "the board model did not answer in time", "{status}");
    let held = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(held.is_error && held.text.contains("caller thread id is required"), "{}", held.text);
    s.h.fake.clear_faults_on("t3_thread_interrupt");
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());
    assert!(s.h.fake.interrupted().iter().any(|v| v["threadId"] == "launch:1" && v["stop"] == true));
    let free = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(!free.is_error, "{}", free.text);
}

#[tokio::test]
async fn a_harness_that_cannot_interrupt_reports_it_and_leaves_the_resolver_running() {
    let s = twin_board().await;
    let lacking = Features { interrupt: false, pool_moves: true };
    s.h.app.wf.set_harness(std::sync::Arc::new(LimitedHarness::new(s.h.fake.clone(), lacking)));
    launch(&s, json!(["something vague"])).await;
    s.h.fake.update("launch:1", json!({"status": "running", "latestRunId": "run:1"}));
    s.h.clock.set(&at(120));

    s.h.app.wf.check_asks(None).await.unwrap();

    let (_, data) = s.h.app.store.ask_get(1).unwrap().unwrap();
    assert_eq!(data["status"], "timed out", "{data}");
    assert_eq!(data["threadStopped"], false, "{data}");
    assert_eq!(data["stopError"], "this harness does not support interrupting a thread", "{data}");
    assert!(!s.h.fake.calls().iter().any(|c| c == "t3_thread_interrupt"));
    assert_eq!(s.h.fake.thread("launch:1").unwrap()["status"], "running");
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["stopError"], "this harness does not support interrupting a thread", "{status}");
    let held = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(held.is_error && held.text.contains("caller thread id is required"), "{}", held.text);

    s.h.fake.update("launch:1", json!({"status": "idle"}));
    assert!(!s.h.app.wf.check_asks(None).await.unwrap());

    let free = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(!free.is_error, "{}", free.text);
    let status: Value = s.get("/api/launch/l1").await;
    assert!(status.get("stopError").is_none(), "{status}");
}

#[tokio::test]
async fn a_restart_mid_batch_resumes_unsent_issues_and_reports_the_uncertain_one() {
    let s = twin_board().await;
    launch(&s, json!(["the login bugs", "the signup bug"])).await;
    let (open, mut data) = s.h.app.store.ask_get(1).unwrap().unwrap();
    data["lines"][0]["state"] = json!("launch");
    data["lines"][0]["refs"] = json!([
        {"issue": "acme/widgets#12", "project": "p-widgets", "state": "launching", "claimedAt": at(0)},
        {"issue": "acme/widgets#14", "project": "p-widgets"},
    ]);
    data["lines"][1]["state"] = json!("launch");
    data["lines"][1]["refs"] = json!([{"issue": "acme/widgets#13", "project": "p-widgets"}]);
    s.h.app.store.ask_update(1, open, &data).unwrap();
    s.h.app.wf.check_asks(None).await.unwrap();
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["results"][0]["pending"], true, "a fresh claim is still in flight: {status}");
    assert_eq!(status["results"][1]["launches"][0]["label"], "widgets#13", "an unsent line resumes: {status}");
    s.h.clock.set(&at(6));
    s.h.app.wf.check_asks(None).await.unwrap();
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["done"], true, "{status}");
    let first = &status["results"][0]["launches"];
    assert_eq!(
        (&first[0]["resolved"], &first[0]["error"]),
        (&json!("acme/widgets#12"), &json!("the launch was interrupted, so check the board before launching it again")),
        "{status}"
    );
    assert_eq!((&first[1]["ok"], &first[1]["label"]), (&json!(true), &json!("widgets#14")), "{status}");
    let titles: Vec<Value> = s.h.fake.launched().iter().skip(1).map(|l| l["title"].clone()).collect();
    assert_eq!(
        titles,
        [
            json!("widgets#14: https://github.com/acme/widgets/issues/14"),
            json!("widgets#13: https://github.com/acme/widgets/issues/13"),
        ],
        "the uncertain issue is never retried"
    );
}

#[tokio::test]
async fn board_workflow_save_on_a_legacy_only_install_writes_workflow_json() {
    let s = workflow_server().await;
    let base: Value = serde_json::from_str(WORKFLOW_BASE).unwrap();
    let legacy = s.h.dir.path().join("home/.config/t3-workflow/config.json");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, base.to_string()).unwrap();
    let view = s.get("/api/settings/workflow").await;
    assert_eq!(view["slots"]["review"]["value"], "sol-loop", "the legacy file is read: {view}");
    assert_eq!(view["configPath"].as_str(), workflow_config_path(&s.h).to_str(), "saves go to workflow.json");

    let r = s.put("/api/settings/workflow/review", json!({"value": "pr"}), Some(&s.csrf())).await;
    assert_eq!(r.status(), 200);
    let mut want = base.clone();
    want["review"] = json!("pr");
    assert_eq!(read_workflow_config(&s.h), want, "workflow.json starts from the legacy file's keys");
    assert_eq!(std::fs::read_to_string(&legacy).unwrap(), base.to_string(), "the legacy file is left as it was");
}

#[tokio::test]
async fn a_launch_resolver_whose_reply_was_lost_records_one_read_only_thread_when_resent() {
    let s = twin_board().await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    let got = launch(&s, json!(["something vague"])).await;
    assert!(!s.h.app.store.read_only_thread("launch:1").unwrap());
    assert!(s.h.fake.sent().is_empty());
    let stored = s.h.app.store.ask_launches().unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!((&got[0]["pending"], &got[0]["resolve"]), (&json!(true), &json!(stored[0].client_request_id)));

    s.h.app.wf.resume_launches().await.unwrap();
    let launches = || s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count();
    assert_eq!(launches(), 2);
    let launched = s.h.fake.launched();
    assert_eq!(launched.len(), 1, "the resend reuses the stored id: {launched:?}");
    assert_eq!(launched[0]["clientRequestId"].as_str(), Some(stored[0].client_request_id.as_str()));
    assert!(s.h.app.store.read_only_thread("launch:1").unwrap());
    assert!(s.h.app.store.ask_launches().unwrap().is_empty());
    let sent = s.h.fake.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["threadId"], "launch:1");
    assert_eq!(s.get("/api/launch/l1").await["done"], false);
    let held = s.h.exec_as("launch:1", "async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(held.is_error && held.text.contains("read-only"), "{}", held.text);

    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!((launches(), s.h.fake.sent().len()), (2, 1));
}

async fn pooled_resolver_board() -> Srv {
    let c = json!({
        "pools": {"opus": {"driver": "claudeAgent", "model": "claude-opus-5-5", "effort": "high",
                           "members": [{"instanceId": "claude-a", "weight": 1}]}},
        "board": {"askPool": "opus"},
    });
    let s = start(H::build(Vec::new(), Config::from_value(c).unwrap())).await;
    s.h.fake.set_providers(vec![inspan::fake::provider("claude-a", "claudeAgent", &["claude-opus-5-5"])]);
    s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    s.h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).fail_after_effect(Failure::down("the reply was lost")));
    s
}

#[tokio::test]
async fn an_unconfirmed_launch_resolver_is_followed_through_its_handle_to_the_answer() {
    let s = pooled_resolver_board().await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(2).fail_after_effect(Failure::down("the reply was lost")));
    let lines = ["the login bug, widgets issue 12", "widgets issue 380 or so"];
    let got = launch(&s, json!(lines)).await;
    let stored = s.h.app.store.ask_launches().unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
    let handle = stored[0].client_request_id.clone();
    assert!(handle.starts_with("inspan-launch-resolve-"), "{handle}");
    for (slot, x) in got.iter().enumerate() {
        assert_eq!(
            x,
            &json!({"ok": false, "pending": true, "issue": lines[slot], "resolution": "model",
                    "resolve": handle, "slot": slot})
        );
    }
    let path = format!("/api/launch/{handle}");
    let status: Value = s.get(&path).await;
    assert_eq!((&status["done"], &status["results"]), (&json!(false), &json!(got)), "{status}");

    let again = launch(&s, json!(lines)).await;
    assert_eq!(again, got, "resubmitting the same lines follows the same resolver");
    let launches = || s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count();
    assert_eq!(launches(), 2, "resubmitting resends the stored request");
    assert_eq!(s.h.fake.launched().len(), 1, "the resend reuses the stored request id");
    assert_eq!(s.h.app.store.picks("opus", 10).unwrap().len(), 1, "no second pool pick");
    assert!(s.h.fake.sent().is_empty());

    s.h.app.wf.resume_launches().await.unwrap();
    assert_eq!(launches(), 3);
    assert_eq!(s.h.fake.launched().len(), 1, "the resend reuses the stored request id");
    assert_eq!(s.h.fake.sent().len(), 1, "the resolver is briefed once");
    let status: Value = s.get(&path).await;
    assert_eq!(status["done"], false, "{status}");
    assert_eq!(status["results"][0]["resolve"], "l1", "{status}");
    let again = launch(&s, json!(lines)).await;
    assert_eq!(again[1]["resolve"], "l1", "a confirmed resolver is still followed: {again:?}");
    assert_eq!((launches(), s.h.fake.sent().len()), (3, 1));

    answer_scratch(
        &s,
        "launch:1",
        r#"{"lines": [
  {"line": 1, "issues": [{"issue": "acme/widgets#12", "project": "p-widgets"}]},
  {"line": 2, "question": "Is it #380 or #381?", "options": [
    {"project": "p-widgets", "issue": "acme/widgets#380"},
    {"project": "p-widgets", "issue": "acme/widgets#381"}
  ]}
]}"#,
    );
    s.h.app.wf.check_asks(None).await.unwrap();
    let status: Value = s.get(&path).await;
    assert_eq!(status["done"], true, "{status}");
    let one = &status["results"][0]["launches"][0];
    assert_eq!(
        (&status["results"][0]["ok"], &one["label"], &one["resolved"], &one["issue"]),
        (&json!(true), &json!("widgets#12"), &json!("acme/widgets#12"), &json!(lines[0])),
        "{status}"
    );
    assert_eq!(
        status["results"][1],
        json!({"ok": false, "issue": lines[1], "resolution": "clarify", "question": "Is it #380 or #381?",
               "options": [{"project": "p-widgets", "title": "p-widgets", "issue": "acme/widgets#380"},
                           {"project": "p-widgets", "title": "p-widgets", "issue": "acme/widgets#381"}],
               "resolve": "l1", "slot": 1})
    );
    assert_eq!(
        (&status["results"][0]["resolve"], &status["results"][0]["slot"]),
        (&json!("l1"), &json!(0)),
        "{status}"
    );
    let by_seq: Value = s.get("/api/launch/l1").await;
    assert_eq!(by_seq["results"], status["results"]);
}

pub(crate) async fn stop_at_the_brief<F: std::future::Future>(s: &Srv, start: F) {
    let gate = inspan::fake::Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_send").call(1).gate(&gate));
    let start = std::pin::pin!(start);
    tokio::select! {
        _ = start => panic!("the start finished before its brief went out"),
        _ = gate.arrived() => {}
    }
}

#[tokio::test]
async fn a_launch_resolver_stopped_before_its_brief_is_briefed_once_after_a_restart() {
    let s = twin_board().await;
    let lines = vec![("the login bug, widgets issue 12".to_string(), None)];
    stop_at_the_brief(&s, s.h.app.wf.start_launch_resolve(lines.clone())).await;
    assert!(s.h.fake.sent().is_empty());
    let unbriefed = s.h.app.store.asks_unbriefed().unwrap();
    assert_eq!(unbriefed.len(), 1, "{unbriefed:?}");
    let stored = unbriefed[0].brief.clone();
    assert!(stored.send_request_id.starts_with("inspan-launch-resolve-send-"), "{stored:?}");

    let s = s.restart().await;
    let path = "/api/launch/l1";
    let status: Value = s.get(path).await;
    assert_eq!((&status["done"], &status["results"][0]["pending"]), (&json!(false), &json!(true)), "{status}");
    s.h.app.wf.board_tick().await.unwrap();
    s.h.app.wf.board_tick().await.unwrap();
    let sent = s.h.fake.sent();
    assert_eq!(sent.len(), 1, "the brief goes out once: {sent:?}");
    assert_eq!(
        (&sent[0]["threadId"], &sent[0]["clientRequestId"], &sent[0]["message"]),
        (&json!("launch:1"), &json!(stored.send_request_id), &json!(stored.brief))
    );
    assert!(s.h.app.store.asks_unbriefed().unwrap().is_empty());

    answer_scratch(
        &s,
        "launch:1",
        r#"{"lines": [{"line": 1, "issues": [{"issue": "acme/widgets#12", "project": "p-widgets"}]}]}"#,
    );
    s.h.app.wf.check_asks(None).await.unwrap();
    let status: Value = s.get(path).await;
    assert_eq!((&status["done"], &status["results"][0]["ok"]), (&json!(true), &json!(true)), "{status}");
}

#[tokio::test]
async fn a_launch_resolver_brief_t3_does_not_confirm_is_resent_with_the_same_request_id() {
    let s = twin_board().await;
    s.h.fake.fault(Rule::on("t3_thread_send").fail(Failure::down("T3 is restarting")));
    let got = launch(&s, json!(["something vague"])).await;
    assert_eq!((&got[0]["pending"], &got[0]["resolve"]), (&json!(true), &json!("l1")), "{got:?}");
    let unbriefed = s.h.app.store.asks_unbriefed().unwrap();
    assert_eq!(unbriefed.len(), 1, "{unbriefed:?}");
    let stored = unbriefed[0].brief.send_request_id.clone();

    s.h.clock.advance_minutes(60);
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "a resolver that was never asked stays open past the timeout");
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(status["done"], false, "{status}");
    assert!(s.h.fake.sent().is_empty());
    assert_eq!(s.h.app.store.asks_unbriefed().unwrap().len(), 1);
    assert!(s.h.app.wf.ask_poll_due(1), "the answer poll keeps retrying an unconfirmed brief");

    s.h.fake.clear_faults_on("t3_thread_send");
    assert!(s.h.app.wf.check_asks(None).await.unwrap());
    let sent = s.h.fake.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["clientRequestId"], json!(stored));
    assert!(s.h.app.store.asks_unbriefed().unwrap().is_empty());
    s.h.clock.advance_minutes(1);
    s.h.fake.update("launch:1", json!({"status": "idle"}));
    assert!(s.h.app.wf.check_asks(None).await.unwrap(), "the resolver's clock starts when its brief goes out");
    assert_eq!(s.h.fake.sent().len(), 1);
    assert!(s.h.app.wf.ask_poll_due(1), "the poll's window restarts with the brief");
    s.h.clock.advance_minutes(20);
    assert!(!s.h.app.wf.ask_poll_due(1));
}

#[tokio::test]
async fn a_brief_resend_t3_refuses_after_the_answer_landed_keeps_the_answer() {
    let s = twin_board().await;
    let gate = inspan::fake::Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_send").call(1).fail_after_effect(Failure::down("the reply was lost")));
    s.h.fake.fault(Rule::on("t3_thread_send").call(2).gate(&gate));
    s.h.fake.fault(Rule::on("t3_thread_send").call(2).fail(Failure::refused("t3_thread_send: send refused")));
    let got = launch(&s, json!(["something vague"])).await;
    assert_eq!(got[0]["resolve"], "l1", "{got:?}");
    answer_scratch(&s, "launch:1", r#"{"lines": [{"line": 1, "error": "No issue number."}]}"#);

    let resend = s.h.app.wf.check_asks(None);
    let harvest = async {
        gate.arrived().await;
        s.h.app.wf.check_asks(Some(1)).await.unwrap();
        gate.release();
    };
    let (resent, ()) = tokio::join!(resend, harvest);
    resent.unwrap();
    let status: Value = s.get("/api/launch/l1").await;
    assert_eq!(
        (&status["done"], &status["results"][0]["error"]),
        (&json!(true), &json!("No issue number.")),
        "{status}"
    );
    assert!(s.h.app.store.asks_unbriefed().unwrap().is_empty());
}

#[tokio::test]
async fn a_stalled_launch_resolver_start_does_not_hold_up_other_lines() {
    let s = twin_board().await;
    let gate = inspan::fake::Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_launch").call(1).gate(&gate));
    let stalled = launch(&s, json!(["something vague"]));
    let other = async {
        gate.arrived().await;
        let got = launch(&s, json!(["another vague line"])).await;
        gate.release();
        got
    };
    let (stalled, other) = tokio::join!(stalled, other);
    assert_eq!((&other[0]["pending"], &other[0]["resolve"]), (&json!(true), &json!("l1")), "{other:?}");
    assert_eq!((&stalled[0]["pending"], &stalled[0]["resolve"]), (&json!(true), &json!("l2")), "{stalled:?}");
}

#[tokio::test]
async fn an_identical_post_queued_behind_a_resolver_that_settles_shares_its_answer() {
    let s = twin_board().await;
    let gate = inspan::fake::Gate::new();
    s.h.fake.fault(Rule::on("t3_thread_send").call(1).gate(&gate));
    let first = launch(&s, json!(["something vague"]));
    let queued = async {
        gate.arrived().await;
        let queued = launch(&s, json!(["something vague"]));
        let settle = async {
            answer_scratch(&s, "launch:1", r#"{"lines": [{"line": 1, "error": "No issue number."}]}"#);
            s.h.app.wf.check_asks(None).await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            gate.release();
        };
        tokio::join!(queued, settle).0
    };
    let (first, queued) = tokio::join!(first, queued);
    assert_eq!(first[0]["resolve"], "l1", "{first:?}");
    assert_eq!(queued[0]["error"], "No issue number.", "{queued:?}");
    assert_eq!(s.h.fake.calls().iter().filter(|c| *c == "t3_thread_launch").count(), 1);
}

#[tokio::test]
async fn an_unconfirmed_launch_resolver_t3_refuses_on_resend_settles_its_handle() {
    let s = pooled_resolver_board().await;
    s.h.fake.fault(Rule::on("t3_thread_launch").call(2).fail(Failure::refused("t3_thread_launch: launch refused")));
    let got = launch(&s, json!(["something vague"])).await;
    let handle = got[0]["resolve"].as_str().unwrap().to_string();

    let again = launch(&s, json!(["something vague"])).await;
    assert_eq!(again[0]["error"].as_str().map(|e| e.contains("T3 refused")), Some(true), "{again:?}");
    assert!(s.h.app.store.ask_launches().unwrap().is_empty());
    let status: Value = s.get(&format!("/api/launch/{handle}")).await;
    assert_eq!(status["done"], true, "{status}");
    let error = status["results"][0]["error"].as_str().unwrap();
    assert!(error.contains("T3 refused") && error.contains("launch refused"), "{status}");
    let held = s.h.exec("async () => tools.call('t3.t3_thread_list', {})").await;
    assert!(!held.is_error, "a refused resolver holds nothing: {}", held.text);
    let fresh = launch(&s, json!(["something vague"])).await;
    assert_ne!(fresh[0]["resolve"], json!(handle), "a refused resolver is not followed again: {fresh:?}");
}

#[tokio::test]
async fn launch_ticket_and_dispatch_resolve_and_carry_a_work_profile() {
    use inspan::fake::provider;

    let s = start(H::new()).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
    ]);
    write_workflow_config(
        &s.h,
        json!({
            "models": {"ticket": {"provider": "claude-2", "model": "claude-opus-5-5", "effort": "medium"}},
            "profiles": {
                "docs": {"models": {"ticket": {"model": "claude-haiku-5-5", "effort": "low"}}},
                "plain": {"models": {"ticket": null}}
            }
        }),
    );

    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1', profile: 'nope' })").await;
    assert!(err_text(&out).contains("no profile \"nope\"; profiles are docs, plain"), "{}", out.text);
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1', profile: 'doc review' })").await;
    assert!(err_text(&out).contains("no profile \"doc review\""), "{}", out.text);
    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1', profile: ' ' })").await;
    assert!(err_text(&out).contains("no profile \"\""), "{}", out.text);
    let cards = s.h.app.wf.cards().unwrap();
    assert_eq!(cards.iter().filter(|c| c.text.contains("no profile")).count(), 3, "each unknown profile leaves a card");
    assert!(s.h.fake.launched().is_empty());
    assert!(s.h.app.store.pending_all().unwrap().is_empty());

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2', profile: 'DOCS' })").await);
    assert_eq!((res["model"].as_str(), res["effort"].as_str()), (Some("claude-haiku-5-5"), Some("low")), "{res}");
    assert_eq!(res["modelSource"], "profile docs");
    let message = s.h.fake.launched()[0]["message"].as_str().unwrap().to_string();
    assert!(
        message.contains("role: \"ticket\", issue: \"acme/widgets#2\", profile: \"docs\", launchId: "),
        "{message}"
    );
    let thread = res["thread"].as_str().unwrap().to_string();
    let pending = s.h.app.store.pending_all().unwrap();
    assert_eq!(pending.iter().find(|p| p.label == "widgets#2").unwrap().profile.as_deref(), Some("docs"));
    let state = s.get("/api/state").await;
    let row = state["tree"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["label"] == "widgets#2")
        .unwrap_or_else(|| panic!("{state}"))
        .clone();
    assert_eq!(row["profile"], "docs");

    s.h.wf(&thread, "join", json!({"parent": BOARD, "label": "widgets#2", "role": "ticket"})).await;
    assert_eq!(s.h.app.store.link_get(&thread).unwrap().unwrap().profile.as_deref(), Some("docs"));
    let state = s.get("/api/state").await;
    let node = state["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#2").unwrap().clone();
    assert_eq!(node["profile"], "docs");

    let res = result(
        &s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3', profile: 'docs', model: 'claude-opus-5-5', effort: 'high' })")
            .await,
    );
    assert_eq!((res["model"].as_str(), res["effort"].as_str()), (Some("claude-opus-5-5"), Some("high")), "{res}");
    assert_eq!(res["modelSource"], "argument");

    let res = result(
        &s.h.exec("async () => wf.dispatch({ project: 'p-widgets', request: 'Cut a release.', profile: 'docs' })")
            .await,
    );
    assert_eq!(res["model"], "claude-haiku-5-5", "{res}");
    let message = s.h.fake.launched().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(message.contains("profile: \"docs\""), "{message}");
    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#4', profile: 'plain' })").await);
    assert_eq!(
        (res["model"].as_str(), res["modelSource"].as_str()),
        (Some("claude-opus-5-5"), Some("default")),
        "{res}"
    );
    let out =
        s.h.exec("async () => wf.dispatch({ project: 'p-widgets', request: 'Cut a release.', profile: 'gone' })").await;
    assert!(err_text(&out).contains("no profile \"gone\""), "{}", out.text);
}

#[tokio::test]
async fn launch_ticket_takes_the_first_runnable_entry_of_a_ticket_list() {
    use inspan::fake::provider;

    let s = start(H::new()).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    let mut low_only = provider("claude-lo", "claudeAgent", &["claude-lo-1"]);
    low_only["models"][0]["options"][0]["values"] = json!(["low"]);
    s.h.fake
        .set_providers(vec![provider("claude-2", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]), low_only]);
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": [{"model": "claude-gone-1"}, {"model": "claude-haiku-5-5", "effort": "low"}]},
               "profiles": {"lowfirst": {"models": {"ticket": [{"model": "claude-lo-1", "effort": "low"},
                                                                {"model": "claude-haiku-5-5", "effort": "low"}]}},
                            "bykind": {"models": {"ticket": [{"provider": "claudeAgent", "model": "claude-haiku-5-5"},
                                                              {"model": "claude-opus-5-5"}]}},
                            "dead": {"models": {"ticket": [{"model": "claude-gone-1"}, {"pool": "nowhere"}]}}}}),
    );

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1' })").await);
    assert_eq!((res["model"].as_str(), res["effort"].as_str()), (Some("claude-haiku-5-5"), Some("low")), "{res}");
    assert_eq!(s.h.fake.launched()[0]["modelSelection"]["instanceId"], "claude-2");

    let out = s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2', profile: 'dead' })").await;
    let text = err_text(&out);
    assert!(
        text.contains("models.ticket (profile dead): no ticket candidate can run: [0] claude-gone-1: T3 offers no"),
        "{}",
        out.text
    );
    assert!(text.contains("[1] pool nowhere: pool nowhere is not in inspan's config"), "{}", out.text);
    assert_eq!(s.h.fake.launched().len(), 1, "a list with no runnable entry launches nothing");

    let res = result(
        &s.h.exec(
            "async () => wf.launchTicket({ issue: 'acme/widgets#3', profile: 'dead', model: 'claude-opus-5-5' })",
        )
        .await,
    );
    assert_eq!(res["model"], "claude-opus-5-5", "an explicit model needs no list entry: {res}");

    let res = result(
        &s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#4', profile: 'lowfirst', effort: 'high' })")
            .await,
    );
    assert_eq!(
        (res["model"].as_str(), res["effort"].as_str()),
        (Some("claude-haiku-5-5"), Some("high")),
        "an effort override is judged on each entry: {res}"
    );

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#5', profile: 'bykind' })").await);
    assert_eq!(
        (res["model"].as_str(), res["instanceId"].as_str()),
        (Some("claude-opus-5-5"), Some("claude-2")),
        "an entry pinned to an instance T3 lacks falls through, never onto a sibling of its driver: {res}"
    );
}

#[tokio::test]
async fn a_ticket_list_skips_a_mixed_pool_for_an_effort_and_searches_a_pinned_instance() {
    use inspan::fake::provider;

    let cfg = Config::from_value(json!({
        "pools": {"frontier": {"mixed": true, "members": [{"instanceId": "codex-a", "model": "gpt-6.2-sol", "effort": "xhigh"}]}}
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &["claude-opus-5-5", "claude-haiku-5-5"]),
        provider("claude-2", "claudeAgent", &["claude-haiku-5-5", "claude-opus-5-5"]),
        codex_provider("codex-a", &["gpt-6.2-sol"]),
    ]);
    s.h.fake.set_short_list(1);
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": [{"pool": "frontier"}, {"model": "claude-opus-5-5", "effort": "low"}]},
               "profiles": {"allmixed": {"models": {"ticket": [{"pool": "frontier"}]}},
                            "pinned": {"models": {"ticket": [{"provider": "claudeAgent", "model": "claude-haiku-5-5"}]}}}}),
    );

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1', effort: 'high' })").await);
    assert_eq!(
        (res["model"].as_str(), res["effort"].as_str()),
        (Some("claude-opus-5-5"), Some("high")),
        "a mixed pool cannot take an effort, so the next entry does: {res}"
    );

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2', profile: 'pinned' })").await);
    assert_eq!(
        (res["model"].as_str(), res["instanceId"].as_str()),
        (Some("claude-haiku-5-5"), Some("claudeAgent")),
        "a pinned instance is searched for its model, not judged by a sibling's short list: {res}"
    );

    let out =
        s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#3', profile: 'allmixed', effort: 'high' })").await;
    assert!(
        err_text(&out).contains("[0] pool frontier: pool frontier is a mixed pool, which takes no effort high"),
        "{}",
        out.text
    );
}

const BOOTLOG: &str = "**ACTION NEEDED:** decide the bootlog check: reply \"a\" to keep it or \"b\" to drop it, \
here: https://github.com/acme/widgets/pull/7";
const QUESTION: &str = "What's the purpose of the bootlog check?";
const EXPLAINED: &str = "It fails the boot when the log shows a kernel panic.";

fn all_cards(h: &H) -> Vec<Value> {
    h.app.wf.cards_with(true).unwrap().into_iter().map(|c| serde_json::to_value(c).unwrap()).collect()
}

fn texts(sent: &[Value]) -> Vec<String> {
    sent.iter().map(|s| s["message"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_question_is_told_from_an_answer_in_code() {
    let options = vec!["a".to_string(), "fix it".to_string(), "do it".to_string()];
    for q in [
        QUESTION,
        "why not b",
        "Could you explain the risk",
        "explain",
        "Clarify (a) first",
        "is it safe",
        "what's next",
        "ship it?",
        "  which one  ",
    ] {
        assert!(inspan::board::is_question(&options, q), "{q:?} is a question");
    }
    for a in
        ["a", "A", "fix it", "do it", "hold", "merge?", "Merge and deploy", "ship as is", "whatever works", "isn't"]
    {
        assert!(!inspan::board::is_question(&options, a), "{a:?} is an answer");
    }
}

fn ask_of(h: &H, id: &str, n: usize) -> String {
    let c = cards(h).into_iter().find(|c| c["id"] == id).expect("open card");
    c["asked"][n]["id"].as_str().unwrap().to_string()
}

async fn worker_gate(h: &H) -> String {
    join_board(h, TICKET, "widgets#41").await;
    worker_gate_on(h).await
}

async fn worker_gate_on(h: &H) -> String {
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await["card"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_question_on_a_relayed_worker_card_keeps_it_open_until_an_option_is_picked() {
    let s = start(H::new()).await;
    let h = &s.h;
    let id = worker_gate(h).await;
    let path = format!("/api/cards/{id}/answer");
    let r = s.post(&path, json!({"text": QUESTION}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let out: Value = r.json().await.unwrap();
    assert_eq!(out["asked"], true, "{out}");
    assert!(sent_to(h, WORKER).is_empty(), "a question must not reach the waiting worker");
    let ask = ask_of(h, &id, 0);
    assert_eq!(out["ask"], ask.as_str(), "{out}");
    let ticket = texts(&sent_to(h, TICKET));
    assert_eq!(ticket.len(), 1);
    assert!(ticket[0].contains(&format!("The user asks about {id}, which #41 PR 1/1 sent past you")), "{}", ticket[0]);
    assert!(ticket[0].contains("in a typed reply that reads as a question"), "{}", ticket[0]);
    assert!(ticket[0].contains(&format!("wf.cardReply({{ card: \"{id}\", ask: \"{ask}\"")), "{}", ticket[0]);
    assert!(ticket[0].contains(&format!("wf.reply({{ ask: \"{ask}\", body }})")), "{}", ticket[0]);
    assert!(!ticket[0].contains("The user says"), "{}", ticket[0]);
    let open = cards(h);
    assert_eq!(open.len(), 1, "the card stays on Needs you");
    assert_eq!(open[0]["asked"][0]["text"], QUESTION);
    assert!(open[0]["asked"][0]["at"].is_string());
    assert!(open[0].get("resolution").is_none());
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("relay:bootlog"));
    assert_eq!(h.app.store.link_get(WORKER).unwrap().unwrap().gate.as_deref(), Some("bootlog"));

    let reply = h.wf(TICKET, "cardReply", json!({"card": id, "ask": ask, "body": EXPLAINED})).await;
    assert_eq!(reply["answered"], true);
    assert_eq!(reply["question"], QUESTION);
    let open = cards(h);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["asked"][0]["answer"]["text"], EXPLAINED);
    assert_eq!(open[0]["asked"][0]["answer"]["by"], "widgets#41");
    let state = s.get("/api/state").await;
    let shown = state["cards"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).expect("on the board");
    assert_eq!(shown["asked"][0]["answer"]["text"], EXPLAINED);
    h.tick(100).await;
    assert_eq!(sent_to(h, TICKET).len(), 1, "an asked card still holds the ticket's relay gate");

    let r = s.post(&path, json!({"text": "a"}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let worker = texts(&sent_to(h, WORKER));
    assert_eq!(worker.len(), 1);
    assert!(worker[0].contains(&format!("The user says \"a\" about {id}")), "{}", worker[0]);
    assert!(cards(h).is_empty());
    let done = all_cards(h).into_iter().find(|c| c["id"] == id.as_str()).unwrap();
    assert_eq!(done["resolution"], "answered: a");
    assert_eq!(done["asked"][0]["answer"]["text"], EXPLAINED);
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate, None);
}

#[tokio::test]
async fn a_held_discuss_question_leaves_the_card_when_the_ticket_rejoins_for_other_work() {
    let s = start(H::new()).await;
    let h = &s.h;
    join_board(h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    h.app.store.meta_set(inspan::wf::LAST_PASS, T0).unwrap();
    h.fake.update(TICKET, json!({"status": "running"}));
    let card = cards(h)[0].clone();
    let id = card["id"].as_str().unwrap().to_string();
    let r = s
        .post(
            &format!("/api/cards/{id}/discuss"),
            json!({"text": "tell me more first", "at": card["at"], "token": card["token"]}),
            Some(&s.csrf()),
            Some(&s.base),
        )
        .await;
    assert_eq!(r.status(), 200);
    let out: Value = r.json().await.unwrap();
    assert_eq!(out["delivery"], "queued", "{out}");
    assert_eq!(cards(h)[0]["asked"].as_array().map(Vec::len), Some(1));
    join_board(h, TICKET, "widgets#42").await;
    h.fake.update(TICKET, json!({"status": "idle", "updatedAt": at(1)}));
    h.tick(1).await;
    assert!(texts(&sent_to(h, TICKET)).iter().all(|t| !t.contains("tell me more first")));
    let open = cards(h);
    let held = open.iter().find(|c| c["id"] == id.as_str()).expect("the card stays open");
    assert!(held["asked"].as_array().is_none_or(Vec::is_empty), "{held}");
}

#[tokio::test]
async fn a_held_discuss_question_leaves_the_card_when_the_board_adopts_a_ticket_that_rejoined() {
    let s = start(H::new()).await;
    let h = &s.h;
    join_board(h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    h.app.store.meta_set(inspan::wf::LAST_PASS, T0).unwrap();
    h.fake.update(TICKET, json!({"status": "running"}));
    let card = cards(h)[0].clone();
    let id = card["id"].as_str().unwrap().to_string();
    let r = s
        .post(
            &format!("/api/cards/{id}/discuss"),
            json!({"text": "tell me more first", "at": card["at"], "token": card["token"]}),
            Some(&s.csrf()),
            Some(&s.base),
        )
        .await;
    assert_eq!(r.status(), 200);
    let out: Value = r.json().await.unwrap();
    assert_eq!(out["delivery"], "queued", "{out}");
    let held = out["handle"].as_str().unwrap().to_string();
    join_board(h, TICKET, "widgets#42").await;
    h.wf(BOARD, "adopt", json!({"from": TICKET})).await;
    h.fake.update(TICKET, json!({"status": "idle", "updatedAt": at(1)}));
    h.tick(1).await;
    assert!(texts(&sent_to(h, TICKET)).iter().all(|t| !t.contains("tell me more first")));
    assert!(h.app.store.outbox_was_dropped(&held).unwrap());
    for c in cards(h).iter().filter(|c| c["id"] == id.as_str()) {
        assert!(c["asked"].as_array().is_none_or(Vec::is_empty), "{c}");
    }
}

#[tokio::test]
async fn discussing_a_ticket_card_keeps_it_open_until_an_option_is_picked() {
    let s = start(H::new()).await;
    let h = &s.h;
    join_board(h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let card = cards(h)[0].clone();
    let id = card["id"].as_str().unwrap().to_string();
    let r = s
        .post(
            &format!("/api/cards/{id}/discuss"),
            json!({"text": "do it, but tell me more first", "at": card["at"], "token": card["token"]}),
            Some(&s.csrf()),
            Some(&s.base),
        )
        .await;
    assert_eq!(r.status(), 200);
    let ticket = texts(&sent_to(h, TICKET));
    assert_eq!(ticket.len(), 1);
    assert!(
        ticket[0].contains(&format!("The user asks about {id} with Discuss, so it is a question")),
        "{}",
        ticket[0]
    );
    assert!(ticket[0].contains("\"do it, but tell me more first\""), "{}", ticket[0]);
    assert!(!ticket[0].contains("wf.reply"), "{}", ticket[0]);
    let first = ask_of(h, &id, 0);

    let r = s.post(&format!("/api/cards/{id}/answer"), json!({"text": QUESTION}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(sent_to(h, TICKET).len(), 2);
    let second = ask_of(h, &id, 1);
    assert_ne!(first, second);

    h.wf(TICKET, "cardReply", json!({"card": id, "ask": first, "body": "Only on boot."})).await;
    h.wf(TICKET, "cardReply", json!({"card": id, "ask": second, "body": EXPLAINED})).await;
    let open = cards(h);
    assert_eq!(open[0]["asked"][0]["answer"]["text"], "Only on boot.");
    assert_eq!(open[0]["asked"][1]["answer"]["text"], EXPLAINED);
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("bootlog"));

    let r = s.post(&format!("/api/cards/{id}/answer"), json!({"text": "b"}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let ticket = texts(&sent_to(h, TICKET));
    assert_eq!(ticket.len(), 3);
    assert!(ticket[2].contains(&format!("The user says \"b\" about {id}")), "{}", ticket[2]);
    assert!(cards(h).is_empty());
    let done = all_cards(h).into_iter().find(|c| c["id"] == id.as_str()).unwrap();
    assert_eq!(done["resolution"], "answered: b");
}

#[tokio::test]
async fn a_tickets_reply_naming_the_card_settles_it() {
    let h = H::new();
    let id = worker_gate(&h).await;
    let blocker = h
        .wf(WORKER, "send", json!({"kind": "blocker", "body": "**ACTION NEEDED:** sign in, then reply \"retry\""}))
        .await["card"]
        .as_str()
        .unwrap()
        .to_string();
    let out = h.app.wf.answer(&id, QUESTION).await.unwrap();
    assert_eq!(out["asked"], true);
    let ask = ask_of(&h, &id, 0);
    let out = h.wf(TICKET, "reply", json!({"to": "#41 PR 1/1", "body": "How far along is the PR?"})).await;
    assert!(out.get("settled").is_none(), "a reply that names no question settles none: {out}");
    assert_eq!(cards(&h).len(), 2);
    let out = h.wf(TICKET, "reply", json!({"ask": ask, "body": "The user picks a."})).await;
    assert_eq!(out["settled"], id.as_str());
    assert!(
        texts(&sent_to(&h, WORKER)).iter().any(|m| m.contains("The user picks a.")),
        "the ask finds the card's worker"
    );
    let open = cards(&h);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["id"], blocker.as_str(), "the worker's other card stays open");
    let done = all_cards(&h).into_iter().find(|c| c["id"] == id.as_str()).unwrap();
    assert_eq!(done["resolution"], "settled: widgets#41 sent the worker its answer");
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("relay:blocker"));
}

#[tokio::test]
async fn a_reply_naming_a_question_on_another_card_is_refused_before_sending() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let own = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&own, QUESTION).await.unwrap();
    let own_ask = ask_of(&h, &own, 0);
    let err = h.wf_err(TICKET, "reply", json!({"to": WORKER, "ask": own_ask, "body": "go"})).await;
    assert!(err.contains("that this worker sent past you"), "{err}");

    let old = h.wf(WORKER, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await["card"]
        .as_str()
        .unwrap()
        .to_string();
    h.app.wf.answer(&old, QUESTION).await.unwrap();
    let old_ask = ask_of(&h, &old, 0);
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let err = h.wf_err(TICKET, "reply", json!({"to": WORKER, "ask": old_ask, "body": "a"})).await;
    assert!(err.contains("no open board card with question"), "a superseded card's question settles nothing: {err}");
    assert!(sent_to(&h, WORKER).is_empty());
    assert_eq!(cards(&h).len(), 2);
}

#[tokio::test]
async fn only_the_cards_own_threads_answer_on_it() {
    let h = H::new();
    join_board(&h, "mcp:other", "widgets#42").await;
    let id = worker_gate(&h).await;
    let err = h.wf_err(WORKER, "cardReply", json!({"card": id, "ask": "x", "body": EXPLAINED})).await;
    assert!(err.contains("has no question"), "{err}");
    h.app.wf.answer(&id, QUESTION).await.unwrap();
    let ask = ask_of(&h, &id, 0);
    let err = h.wf_err("mcp:other", "cardReply", json!({"card": id, "ask": ask, "body": EXPLAINED})).await;
    assert!(err.contains("is not yours"), "{err}");
    let err = h.wf_err(TICKET, "cardReply", json!({"card": id, "ask": ask, "body": "  "})).await;
    assert!(err.contains("empty body"), "{err}");
    let out = h.wf(WORKER, "cardReply", json!({"card": id, "ask": ask, "body": EXPLAINED})).await;
    assert_eq!(out["answered"], true);
    assert_eq!(cards(&h)[0]["asked"][0]["answer"]["by"], "#41 PR 1/1");
    let err = h.wf_err(TICKET, "cardReply", json!({"card": "z9", "ask": ask, "body": EXPLAINED})).await;
    assert!(err.contains("no open board card"), "{err}");
}

#[tokio::test]
async fn a_card_holds_twenty_questions_and_refuses_one_more() {
    let h = H::new();
    let id = worker_gate(&h).await;
    for n in 0..20 {
        h.app.wf.answer(&id, &format!("why {n}?")).await.unwrap();
    }
    let ask = ask_of(&h, &id, 0);
    h.wf(TICKET, "cardReply", json!({"card": id, "ask": ask, "body": EXPLAINED})).await;
    let err = h.app.wf.answer(&id, "why again?").await.unwrap_err();
    assert!(format!("{err:#}").contains("already holds 20 questions"), "{err:#}");
    assert_eq!(sent_to(&h, TICKET).len(), 20);
    let open = cards(&h);
    assert_eq!(open[0]["asked"].as_array().unwrap().len(), 20);
    assert_eq!(open[0]["asked"][0]["answer"]["text"], EXPLAINED);
}

#[tokio::test]
async fn an_asked_ticket_blocker_holds_off_nudges() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "blocker", "body": "**ACTION NEEDED:** sign in, then reply \"retry\""})).await;
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate, None);
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, QUESTION).await.unwrap();
    assert_eq!(sent_to(&h, TICKET).len(), 1);
    h.tick(300).await;
    assert_eq!(sent_to(&h, TICKET).len(), 1, "a ticket whose card the user asked about is not nudged");
    h.fake.update(TICKET, json!({"status": "failed", "updatedAt": at(301)}));
    h.tick(302).await;
    let sent = texts(&sent_to(&h, TICKET));
    assert_eq!(sent.len(), 2, "a failed run is still nudged: {sent:?}");
    assert!(sent[1].contains("Your last run ended failed."), "{}", sent[1]);
}

#[tokio::test]
async fn a_newer_gate_or_a_handoff_resolves_an_asked_card() {
    let h = H::new();
    let id = worker_gate(&h).await;
    h.app.wf.answer(&id, QUESTION).await.unwrap();
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let done = all_cards(&h).into_iter().find(|c| c["id"] == id.as_str()).unwrap();
    assert_eq!(done["resolution"], "superseded by a newer gate");
    let next = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&next, QUESTION).await.unwrap();
    h.wf(TICKET, "send", json!({"kind": "handoff", "body": "done"})).await;
    assert!(cards(&h).is_empty());
}

const NOT_A_PICK: &str = "Tell me what the bootlog check guards first";

fn reply_handle(h: &H, to: &str) -> String {
    let last = texts(&sent_to(h, to)).pop().expect("a message");
    last.split("msg=").nth(1).and_then(|r| r.split(']').next()).expect("a handle").to_string()
}

fn revive_js(id: &str, extra: &str) -> String {
    format!("async () => wf.reviveCard({}, {{ answer: {}{extra} }})", json!(id), json!(EXPLAINED))
}

#[tokio::test]
async fn a_ticket_revives_an_answered_relayed_card_and_a_pick_then_reaches_the_worker() {
    let s = start(H::new()).await;
    let h = &s.h;
    let id = worker_gate(h).await;
    let options = cards(h)[0]["options"].clone();
    let path = format!("/api/cards/{id}/answer");
    let r = s.post(&path, json!({"text": NOT_A_PICK}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let ticket = texts(&sent_to(h, TICKET));
    assert!(ticket[0].contains(&format!("The user says {} about {id}", json!(NOT_A_PICK))), "{}", ticket[0]);
    assert!(cards(h).is_empty(), "the classifier sent it as an answer");
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate, None);

    let out = result(&h.exec_as(TICKET, &revive_js(&id, "")).await);
    assert_eq!(out["card"], id.as_str(), "{out}");
    assert_eq!(out["revived"], id.as_str());
    assert_eq!(out["question"], NOT_A_PICK);
    assert_eq!(out["options"], options);
    let open = cards(h);
    assert_eq!(open.len(), 1, "the card is back on Needs you");
    assert_eq!(open[0]["id"], id.as_str());
    assert_eq!(open[0]["options"], options);
    assert!(open[0]["text"].as_str().unwrap().contains("decide the bootlog check"), "{}", open[0]["text"]);
    assert_eq!(open[0]["worker"]["thread"], WORKER);
    assert_eq!(open[0]["asked"][0]["text"], NOT_A_PICK);
    assert_eq!(open[0]["asked"][0]["answer"]["text"], EXPLAINED);
    assert_eq!(open[0]["asked"][0]["answer"]["by"], "widgets#41");
    let state = s.get("/api/state").await;
    let shown = state["cards"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).expect("on the board");
    assert_eq!(shown["asked"][0]["answer"]["text"], EXPLAINED);
    let earlier: Vec<Value> =
        all_cards(h).into_iter().filter(|c| c["id"] == id.as_str() && c["resolved"].is_string()).collect();
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[0]["resolution"], format!("revived: {NOT_A_PICK}"));
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("relay:bootlog"));
    assert!(sent_to(h, WORKER).is_empty());
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": id, "answer": EXPLAINED})).await;
    assert!(err.contains("not answered by a reply sent to you"), "a revival is not revived twice: {err}");

    let r = s.post(&path, json!({"text": "a"}), Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    let worker = texts(&sent_to(h, WORKER));
    assert_eq!(worker.len(), 1);
    assert!(worker[0].contains(&format!("The user says \"a\" about {id}")), "{}", worker[0]);
    assert!(cards(h).is_empty());
    let done: Vec<Value> = all_cards(h).into_iter().filter(|c| c["id"] == id.as_str()).collect();
    assert_eq!(done.len(), 2);
    assert_eq!(done[1]["resolution"], "answered: a");
    assert_eq!(done[1]["asked"][0]["answer"]["text"], EXPLAINED);
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate, None);
}

#[tokio::test]
async fn a_thread_revives_only_its_own_recent_answered_card() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    join_board(&h, "mcp:other", "widgets#42").await;
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let dismissed = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.dismiss(&dismissed).await.unwrap();
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": dismissed, "answer": EXPLAINED})).await;
    assert!(err.contains("\"dismissed\", not answered"), "{err}");

    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, NOT_A_PICK).await.unwrap();
    assert!(cards(&h).is_empty());
    for who in ["mcp:other", WORKER] {
        let err = h.wf_err(who, "reviveCard", json!({"card": id, "answer": EXPLAINED})).await;
        assert!(err.contains("is not yours"), "{who}: {err}");
    }
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": id, "answer": " "})).await;
    assert!(err.contains("empty answer"), "{err}");
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": "z9", "answer": EXPLAINED})).await;
    assert!(err.contains("no resolved board card"), "{err}");
    assert!(cards(&h).is_empty(), "a refused revival leaves the board as it was");

    h.clock.advance_minutes(24 * 60 + 1);
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": id, "answer": EXPLAINED})).await;
    assert!(err.contains("over 24 hours ago"), "{err}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn a_ticket_revives_its_own_card_and_the_pick_resolves_it() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, NOT_A_PICK).await.unwrap();
    h.clock.advance_minutes(60);
    let out = h.wf(TICKET, "reviveCard", json!({"card": id, "answer": EXPLAINED})).await;
    assert_eq!(out["card"], id.as_str());
    assert_eq!(cards(&h)[0]["asked"][0]["answer"]["by"], "widgets#41");
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("bootlog"));
    h.app.wf.answer(&id, "b").await.unwrap();
    let ticket = texts(&sent_to(&h, TICKET));
    assert!(ticket.last().unwrap().contains(&format!("The user says \"b\" about {id}")), "{ticket:?}");
    let done = all_cards(&h).into_iter().rfind(|c| c["id"] == id.as_str()).unwrap();
    assert_eq!(done["resolution"], "answered: b");
}

#[tokio::test]
async fn a_card_whose_gate_moved_on_is_not_revived() {
    let h = H::new();
    let id = worker_gate(&h).await;
    h.app.wf.answer(&id, NOT_A_PICK).await.unwrap();
    h.wf(WORKER, "gate", json!({"clear": true})).await;
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": id, "answer": EXPLAINED})).await;
    assert!(err.contains("gate is no longer open"), "{err}");
    h.wf(WORKER, "gate", json!({"open": "bootlog"})).await;
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": id, "answer": EXPLAINED})).await;
    assert!(err.contains("gate is no longer open"), "a gate reopened in the same second is a new one: {err}");
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn a_card_behind_a_newer_gate_is_not_revived() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let old = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&old, NOT_A_PICK).await.unwrap();
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "release", "body": "**ACTION NEEDED:** reply \"ship\""})).await;
    let newer = cards(&h)[0]["id"].as_str().unwrap().to_string();
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": old, "answer": EXPLAINED})).await;
    assert!(err.contains("replaced that gate"), "{err}");
    let open = cards(&h);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["id"], newer.as_str(), "the newer gate's card stays the only one");

    let relayed = worker_gate_on(&h).await;
    h.app.wf.answer(&relayed, NOT_A_PICK).await.unwrap();
    h.wf(WORKER, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": relayed, "answer": EXPLAINED})).await;
    assert!(err.contains("replaced that gate"), "a same-named newer worker gate supersedes it: {err}");
}

#[tokio::test]
async fn a_merge_card_replaced_by_a_newer_ready_is_not_revived() {
    let h = merge_answer::setup(merge_answer::merge_only());
    merge_answer::ticket_and_worker(&h, "1/1", Some("rebase")).await;
    let linked = "**ACTION NEEDED:** decide the bootlog check: reply \"a\" or \"b\", here: https://github.com/acme/widgets/pull/7";
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": linked})).await;
    let bootlog = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&bootlog, NOT_A_PICK).await.unwrap();
    let row = h.app.store.waiting_resolved_by_id(BOARD, &bootlog).unwrap().remove(0).1.unwrap();
    assert_eq!(row["pr"]["number"], 7, "the gate links the PR: {row}");
    merge_answer::open_pr(&h, false);
    let old = merge_answer::ready_card(&h).await;
    h.app.wf.answer(&old, NOT_A_PICK).await.unwrap();
    let newer = merge_answer::ready_card(&h).await;
    let err = h.wf_err(TICKET, "reviveCard", json!({"card": old, "answer": EXPLAINED})).await;
    assert!(err.contains("replaced that gate"), "{err}");
    let open: Vec<Value> = cards(&h).into_iter().map(|c| c["id"].clone()).collect();
    assert_eq!(open, vec![json!(newer)], "the newer merge card stays the only one");
    let out = h.wf(TICKET, "reviveCard", json!({"card": bootlog, "answer": EXPLAINED})).await;
    assert_eq!(out["card"], bootlog.as_str(), "a gate that only links the PR is not a merge card: {out}");
}

#[tokio::test]
async fn unrevive_marks_only_unmarked_cards_answered_within_the_revive_window() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let old = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&old, NOT_A_PICK).await.unwrap();
    h.clock.advance_minutes(24 * 60 + 1);
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let recent = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&recent, NOT_A_PICK).await.unwrap();
    let since = h.app.wf.revive_since();
    assert_eq!(h.app.store.waiting_unrevive(BOARD, TICKET, &since).unwrap(), 1, "only the recent card");
    assert_eq!(h.app.store.waiting_unrevive(BOARD, TICKET, &since).unwrap(), 0, "a marked card is not rewritten");
    let moved = |id: &str| {
        h.app.store.waiting_resolved_by_id(BOARD, id).unwrap()[0].1.as_ref().is_some_and(|d| d["gateMoved"] == true)
    };
    assert!(moved(&recent));
    assert!(!moved(&old), "a card past the revive window is left as it was");
    h.clock.set("2026-11-18T12:00:00.5Z");
    assert_eq!(h.app.wf.revive_since(), "2026-11-17T12:00:01Z", "a row 24h and 0.5s old is past the window");
    h.clock.set("2026-11-18T12:00:00Z");
    assert_eq!(h.app.wf.revive_since(), "2026-11-17T12:00:00Z");
}

#[tokio::test]
async fn a_recycled_card_id_needs_the_reply_handle_to_revive() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "gate": "bootlog", "body": BOOTLOG})).await;
    let id = cards(&h)[0]["id"].as_str().unwrap().to_string();
    h.app.wf.answer(&id, NOT_A_PICK).await.unwrap();
    let first = reply_handle(&h, TICKET);
    for _ in 0..40 {
        h.wf(TICKET, "send", json!({"kind": "blocker", "body": "**ACTION NEEDED:** sign in, then reply \"retry\""}))
            .await;
        let open = cards(&h);
        let card = open.last().unwrap()["id"].as_str().unwrap().to_string();
        if card == id {
            break;
        }
        h.app.wf.dismiss(&card).await.unwrap();
    }
    assert_eq!(cards(&h).last().unwrap()["id"], id.as_str(), "the id came round again");
    h.app.wf.answer(&id, "Not sure yet, still thinking").await.unwrap();
    assert!(cards(&h).is_empty());

    let err = err_text(&h.exec_as(TICKET, &revive_js(&id, "")).await).to_string();
    assert!(err.contains("2 cards with id"), "{err}");
    let err = err_text(&h.exec_as(TICKET, &revive_js(&id, ", msg: 'm0'")).await).to_string();
    assert!(err.contains("was answered by the [inspan reply] m0"), "{err}");
    let out = result(&h.exec_as(TICKET, &revive_js(&id, &format!(", msg: {}", json!(first)))).await);
    assert_eq!(out["question"], NOT_A_PICK, "{out}");
    let open = cards(&h);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["options"], json!(["a", "b"]));
    assert_eq!(open[0]["asked"][0]["text"], NOT_A_PICK);
}

#[tokio::test]
async fn a_reply_by_ask_reaches_the_cards_worker_over_a_sibling_labeled_with_its_id() {
    let h = H::new();
    let id = worker_gate(&h).await;
    h.wf("mcp:sibling", "join", json!({"parent": TICKET, "label": WORKER, "role": "worker"})).await;
    h.app.wf.answer(&id, QUESTION).await.unwrap();
    let ask = ask_of(&h, &id, 0);
    let err = h.wf_err(TICKET, "reply", json!({"to": WORKER, "ask": ask, "body": "a"})).await;
    assert!(err.contains("that this worker sent past you"), "a label match never settles another child's card: {err}");
    let out = h.wf(TICKET, "reply", json!({"ask": ask, "body": "a"})).await;
    assert_eq!(out["settled"], id.as_str());
    assert_eq!(sent_to(&h, WORKER).len(), 1);
    assert!(sent_to(&h, "mcp:sibling").is_empty());
    let err = h.wf_err(TICKET, "reply", json!({"body": "a"})).await;
    assert!(err.contains("needs to"), "{err}");
}

const ESCALATE_OPTIONS: [&str; 4] = ["Open thread", "Nudge again", "Relaunch", "Close link"];

async fn escalated_ticket(h: &H) -> Value {
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket", "issue": "o/widgets#41"}))
        .await;
    assert_eq!(h.tick(75).await, vec!["nudge widgets#41 (1/2)"]);
    assert_eq!(h.tick(150).await, vec!["nudge widgets#41 (2/2)"]);
    assert_eq!(h.tick(225).await, vec!["escalate widgets#41 to board"]);
    let c = cards(h);
    assert_eq!(c.len(), 1, "{c:?}");
    c[0].clone()
}

fn escalate_body(h: &H, card: &Value) -> String {
    let m = h.app.store.msg_get(card["handle"].as_str().unwrap()).unwrap().unwrap();
    serde_json::to_value(m).unwrap()["body"].as_str().unwrap().to_string()
}

fn agent_free(text: &str) {
    for bad in ["wf.", "t3.", "mcp:"] {
        assert!(!text.contains(bad), "{bad:?} in {text:?}");
    }
}

#[tokio::test]
async fn an_idle_escalation_card_reads_as_a_decision_for_a_person() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    assert_eq!(c["kind"], "escalate");
    assert_eq!(c["text"], "widgets#41 stopped and isn't responding.");
    assert_eq!(c["options"], json!(ESCALATE_OPTIONS));
    assert_eq!(
        c["escalation"],
        json!({"reason": "idle", "idleSince": T0, "nudges": 2, "thread": TICKET, "recovered": false})
    );
    assert_eq!(c["link"], "https://t3/mcp:ticket");
    let body = escalate_body(&h, &c);
    assert!(body.contains("No activity since ") && body.contains("2 nudges went unanswered"), "{body}");
    agent_free(&body);
    agent_free(c["text"].as_str().unwrap());
    for o in c["options"].as_array().unwrap() {
        agent_free(o.as_str().unwrap());
    }
    assert!(sent_to(&h, BOARD).is_empty());
}

#[tokio::test]
async fn an_escalation_after_failed_runs_counts_them() {
    let h = one_ticket_board();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    for (minute, run) in [(1, "run:2"), (2, "run:3")] {
        h.fake.update(TICKET, json!({"status": "failed", "latestRunId": run}));
        assert_eq!(h.tick(minute).await.len(), 1);
    }
    h.fake.update(TICKET, json!({"status": "failed", "latestRunId": "run:4"}));
    assert_eq!(h.tick(3).await, vec!["escalate widgets#41 to board"]);
    let c = cards(&h).remove(0);
    assert_eq!(c["escalation"]["reason"], "failed");
    assert_eq!(c["escalation"]["failedRuns"], 3);
    assert_eq!(c["escalation"]["ended"], "failed");
    assert_eq!(c["options"], json!(["Open thread", "Nudge again", "Close link"]));
    let body = escalate_body(&h, &c);
    assert!(body.contains("Its last 3 runs failed, and 2 nudges went unanswered."), "{body}");
    agent_free(&body);
}

#[tokio::test]
async fn open_thread_answers_with_the_link_and_keeps_the_card() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let out = h.app.wf.answer(c["id"].as_str().unwrap(), "Open thread").await.unwrap();
    assert_eq!((out["open"].as_str(), out["resolved"].as_bool()), (Some("https://t3/mcp:ticket"), Some(false)));
    assert_eq!(cards(&h).len(), 1);
    assert_eq!(sent_to(&h, TICKET).len(), 2, "no reply sent");
}

#[tokio::test]
async fn nudge_again_nudges_the_ticket_resolves_the_card_and_rearms_the_escalation() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let out = h.app.wf.answer(c["id"].as_str().unwrap(), "nudge again").await.unwrap();
    assert_eq!(out["nudged"], "widgets#41");
    let last = sent_to(&h, TICKET).pop().unwrap();
    let msg = last["message"].as_str().unwrap();
    assert!(msg.starts_with("[inspan nudge from=watcher") && msg.contains("This nudge came from the user."), "{msg}");
    assert!(cards(&h).is_empty());
    let ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    assert_eq!((ln.escalated, ln.nudges), (false, 2));
    h.fake.update(TICKET, json!({"status": "idle", "updatedAt": at(225)}));
    assert_eq!(h.tick(301).await, vec!["escalate widgets#41 to board"]);
    assert_eq!(cards(&h).len(), 1);
}

#[tokio::test]
async fn close_link_closes_the_ticket_and_resolves_the_card() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let out = h.app.wf.answer(c["id"].as_str().unwrap(), "Close link").await.unwrap();
    assert_eq!((out["closed"].as_bool(), out["card"].as_str()), (Some(true), c["id"].as_str()));
    assert!(h.app.store.link_get(TICKET).unwrap().unwrap().closed);
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn relaunch_closes_the_ticket_and_launches_its_issue_again() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let out = h.app.wf.answer(c["id"].as_str().unwrap(), "Relaunch").await.unwrap();
    assert_eq!(out["closed"]["closed"], true, "{out}");
    assert_eq!(out["launch"]["thread"], "launch:1", "{out}");
    assert!(h.app.store.link_get(TICKET).unwrap().unwrap().closed);
    let pending = h.app.store.pending_all().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].identity.issue.as_deref(), Some("o/widgets#41"));
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn relaunch_resend_refuses_when_the_issue_node_moved() {
    let h = one_ticket_board();
    h.github.set_planning_statuses("o/widgets", &["Backlog", "In progress", "Done"]);
    let mut first = inspan::fake::github_issue(41, "Original issue", &[], T0);
    first["id"] = json!("I_orig_41");
    h.github.set_issue("o/widgets", first);
    let c = escalated_ticket(&h).await;
    let mut ln = h.app.store.link_get(TICKET).unwrap().unwrap();
    ln.identity.issue_node = Some("I_orig_41".into());
    h.app.store.link_save(&ln).unwrap();

    h.fake.fault(Rule::on("t3_thread_launch").call(1).fail(Failure::down("T3 is restarting")));
    let out = h.app.wf.answer(c["id"].as_str().unwrap(), "Relaunch").await.unwrap();
    assert_eq!(out["launch"]["pending"], true, "{out}");

    let mut other = inspan::fake::github_issue(41, "Another repository's issue", &[], T0);
    other["id"] = json!("I_other_41");
    h.github.set_issue("o/widgets", other);

    h.app.wf.resume_launches().await.unwrap();

    assert!(h.fake.launched().is_empty(), "relaunch resend must not launch for another issue");
    assert!(h.app.store.pending_all().unwrap().is_empty(), "pending launch must roll back");
    assert!(!h.github.operations().contains(&"setIssueStatus".to_string()), "no Status write");
}

#[tokio::test]
async fn a_busy_escalated_ticket_offers_dismiss() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    h.fake.update(TICKET, json!({"status": "running", "updatedAt": at(226)}));
    h.tick(226).await;
    let open = cards(&h).remove(0);
    assert_eq!(open["id"], c["id"]);
    assert_eq!(open["escalation"]["recovered"], true);
    assert_eq!(open["options"].as_array().unwrap().last().unwrap(), "Dismiss");
    h.app.wf.answer(c["id"].as_str().unwrap(), "Dismiss").await.unwrap();
    assert!(cards(&h).is_empty());
}

#[tokio::test]
async fn free_text_on_an_escalate_card_still_reaches_the_ticket() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let n = sent_to(&h, TICKET).len();
    h.app.wf.answer(c["id"].as_str().unwrap(), "check the logs first").await.unwrap();
    let sent = sent_to(&h, TICKET);
    assert_eq!(sent.len(), n + 1);
    assert!(sent[n]["message"].as_str().unwrap().contains("check the logs first"));
    assert!(cards(&h).is_empty());
}

fn move_ticket(h: &H, fork: &str, link: Option<&str>) {
    h.fake.put(inspan::fake::thread(fork, "idle", &at(225)));
    h.app
        .store
        .rebind(&inspan::store::Rebind {
            old: TICKET,
            new: fork,
            link,
            board: BOARD,
            card: None,
            pick: 0,
            summary: "moved the ticket",
            at: &at(225),
        })
        .unwrap();
}

#[tokio::test]
async fn an_escalate_card_follows_its_ticket_to_a_moved_thread() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let fork = "mcp:ticket-fork";
    move_ticket(&h, fork, None);
    let moved = cards(&h).remove(0);
    assert_eq!(
        (&moved["id"], &moved["ticket"], &moved["escalation"]["thread"]),
        (&c["id"], &json!(fork), &json!(fork))
    );
    assert_eq!(moved["link"], Value::Null, "no URL until the new thread has one: {moved}");
    let err = h.app.wf.answer(c["id"].as_str().unwrap(), "Open thread").await.unwrap_err();
    assert!(format!("{err:#}").contains("has not given this thread a link yet"), "{err:#}");
    assert_eq!(h.app.store.link_get(fork).unwrap().unwrap().link, None);
    h.tick(226).await;
    let after = all_cards(&h).into_iter().find(|x| x["id"] == c["id"]).unwrap();
    assert_eq!(after["link"], format!("https://t3/{fork}"));
    assert_eq!(after["escalation"]["thread"], fork);
}

#[tokio::test]
async fn an_escalate_card_opens_the_new_thread_as_soon_as_a_move_names_its_url() {
    let h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    move_ticket(&h, "mcp:ticket-fork", Some("https://t3/fork-url"));
    let out = h.app.wf.answer(c["id"].as_str().unwrap(), "Open thread").await.unwrap();
    assert_eq!(out["open"], "https://t3/fork-url");
    assert_eq!(cards(&h)[0]["link"], "https://t3/fork-url");
}

#[tokio::test]
async fn a_ticket_card_shows_no_thread_link_while_its_moved_thread_has_none() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    assert_eq!(cards(&h)[0]["link"], format!("https://t3/{TICKET}"));
    let fork = "mcp:ticket-fork";
    move_ticket(&h, fork, None);
    assert_eq!(cards(&h)[0]["link"], Value::Null);
    h.tick(226).await;
    assert_eq!(cards(&h)[0]["link"], format!("https://t3/{fork}"));
}

#[tokio::test]
async fn a_card_reads_its_tickets_current_url_over_the_one_it_stored() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let conn = rusqlite::Connection::open(h.app.store.path()).unwrap();
    conn.execute("UPDATE waiting SET link = 'https://t3/somewhere-else'", []).unwrap();
    drop(conn);
    assert_eq!(cards(&h)[0]["link"], format!("https://t3/{TICKET}"));
}

#[tokio::test]
async fn an_escalate_card_stored_with_the_agent_text_reads_as_a_human_card_after_a_restart() {
    let mut h = one_ticket_board();
    let c = escalated_ticket(&h).await;
    let legacy = format!(
        "widgets#41 has sat idle for 150 min through 2 nudges, with no gate open. Look at it \
         (t3.t3_thread_read), then wf.reply, relaunch it, or wf.close({{child: \"{TICKET}\"}}). \
         Its thread: https://t3/{TICKET}"
    );
    let seq = h.app.wf.cards().unwrap()[0].seq;
    let handle: i64 = c["handle"].as_str().unwrap()[1..].parse().unwrap();
    let conn = rusqlite::Connection::open(h.app.store.path()).unwrap();
    conn.execute(
        "UPDATE waiting SET text = ?2, data = json_set(json_remove(data, '$.escalation'), '$.options', json(?3)) \
         WHERE seq = ?1",
        rusqlite::params![seq, card_text(&legacy), json!(reply_options(&legacy)).to_string()],
    )
    .unwrap();
    conn.execute("UPDATE messages SET body = ?2 WHERE seq = ?1", rusqlite::params![handle, legacy]).unwrap();
    drop(conn);
    assert_eq!(cards(&h)[0]["escalation"], Value::Null, "the row reads as a card stored before escalation fields");
    h.reopen();
    let up = cards(&h).remove(0);
    assert_eq!(up["id"], c["id"]);
    assert_eq!(up["text"], "widgets#41 stopped and isn't responding.");
    assert_eq!(up["options"], json!(ESCALATE_OPTIONS));
    assert_eq!(
        up["escalation"],
        json!({"reason": "idle", "idleSince": at(75), "nudges": 2, "thread": TICKET, "recovered": false})
    );
    let body = escalate_body(&h, &up);
    assert!(body.contains("No activity since ") && body.contains("2 nudges went unanswered"), "{body}");
    agent_free(&body);
    agent_free(up["text"].as_str().unwrap());
    let out = h.app.wf.answer(up["id"].as_str().unwrap(), "Open thread").await.unwrap();
    assert_eq!(out["open"], format!("https://t3/{TICKET}"));
}

#[tokio::test]
async fn nudge_again_after_a_failed_run_waits_before_escalating_that_run_again() {
    let h = one_ticket_board();
    h.wf(TICKET, "join", json!({"parent": BOARD, "label": "widgets#41", "role": "ticket"})).await;
    for (minute, run) in [(1, "run:2"), (2, "run:3"), (3, "run:4")] {
        h.fake.update(TICKET, json!({"status": "failed", "latestRunId": run}));
        h.tick(minute).await;
    }
    let c = cards(&h).remove(0);
    h.clock.set(&at(4));
    h.app.wf.answer(c["id"].as_str().unwrap(), "Nudge again").await.unwrap();
    assert!(h.tick(5).await.is_empty());
    assert!(cards(&h).is_empty());
    h.fake.update(TICKET, json!({"status": "failed", "latestRunId": "run:5"}));
    assert_eq!(h.tick(6).await, vec!["escalate widgets#41 to board"]);
    assert_eq!(cards(&h).remove(0)["escalation"]["failedRuns"], 3);
}

#[tokio::test]
async fn a_snoozed_card_survives_a_restart_wakes_on_time_and_holds_its_nudges_until_then() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "report", "body": "Telemetry has 1 fetch so far"})).await;
    let card = cards(&s.h)[0].clone();
    let snooze =
        json!({"until": at(180), "readyWhen": "telemetry has 5 fetches", "at": card["at"], "token": card["token"]});
    let r = s.post("/api/cards/a1/snooze", snooze, Some(&s.csrf()), Some(&s.base)).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.json::<Value>().await.unwrap()["snoozedUntil"], at(180));
    let s = s.restart().await;
    let card = cards(&s.h)[0].clone();
    assert_eq!(
        (card["snoozedUntil"].as_str(), card["readyWhen"].as_str()),
        (Some(at(180).as_str()), Some("telemetry has 5 fetches"))
    );
    for minutes in [45, 90, 135, 179] {
        assert_eq!(s.h.tick(minutes).await, Vec::<String>::new(), "at {minutes} min");
    }
    assert!(sent_to(&s.h, TICKET).is_empty());
    assert!(cards(&s.h).iter().all(|c| c["kind"] != "escalate"));
    let actions = s.h.tick(180).await;
    assert_eq!(actions, ["woke snoozed card a1", "nudge widgets#41 (1/2)"]);
    let card = cards(&s.h)[0].clone();
    assert_eq!((card["id"].as_str(), card.get("snoozedUntil"), card.get("readyWhen")), (Some("a1"), None, None));
}

#[tokio::test]
async fn a_card_wakes_early_on_request_and_refuses_a_stale_or_past_snooze() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE})).await;
    let token = cards(&s.h)[0]["token"].clone();
    let csrf = s.csrf();
    for (path, body, status) in [
        ("a1/snooze", json!({"token": token, "until": at(-1)}), 400),
        ("a1/snooze", json!({"token": token, "until": "tomorrow"}), 400),
        ("a1/snooze", json!({"token": token, "until": at(60), "extra": true}), 400),
        ("a1/snooze", json!({"until": at(60)}), 400),
        ("a1/snooze", json!({"token": "999", "until": at(60)}), 404),
        ("z9/snooze", json!({"token": token, "until": at(60)}), 404),
        ("a1/wake", json!({}), 400),
        ("a1/wake", json!({"token": "999"}), 404),
    ] {
        let r = s.post(&format!("/api/cards/{path}"), body.clone(), Some(&csrf), None).await;
        assert_eq!(r.status(), status, "{path} {body}");
    }
    assert!(cards(&s.h)[0].get("snoozedUntil").is_none());
    let late = json!({"token": token, "until": "2026-11-17T13:00:00.250Z"});
    let r = s.post("/api/cards/a1/snooze", late, Some(&csrf), None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["snoozedUntil"], "2026-11-17T13:00:01Z");
    let r = s.post("/api/cards/a1/wake", json!({"token": token}), Some(&csrf), None).await;
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"card": "a1", "woke": true}));
    assert!(cards(&s.h)[0].get("snoozedUntil").is_none());
    let r = s.post("/api/cards/a1/wake", json!({"token": token}), Some(&csrf), None).await;
    assert_eq!(r.json::<Value>().await.unwrap()["woke"], false);
    let snooze = json!({"token": token, "until": at(60)});
    assert_eq!(s.post("/api/cards/a1/snooze", snooze, Some(&csrf), None).await.status(), 200);
    assert_eq!(s.post("/api/cards/a1/answer", json!({"text": "merge"}), Some(&csrf), None).await.status(), 200);
    let done = s.h.app.wf.cards_with(true).unwrap();
    assert!(done.iter().all(|c| c.snoozed_until.is_none()), "{done:?}");
}

#[tokio::test]
async fn queued_watcher_wakes_about_a_snoozed_worker_wait_until_its_card_wakes() {
    let s = start(H::new()).await;
    join_board(&s.h, TICKET, "widgets#41").await;
    s.h.wf(WORKER, "join", json!({"parent": TICKET, "label": "#41 PR 1/1", "role": "worker"})).await;
    let blocker = "**ACTION NEEDED:** sign in to GitHub, then reply \"retry\", here: `gh auth login`";
    let id =
        s.h.wf(WORKER, "send", json!({"kind": "blocker", "body": blocker})).await["card"].as_str().unwrap().to_string();
    let token = cards(&s.h).into_iter().find(|c| c["id"] == id).unwrap()["token"].clone();
    let snooze = json!({"token": token, "until": at(180)});
    assert_eq!(s.post(&format!("/api/cards/{id}/snooze"), snooze, Some(&s.csrf()), None).await.status(), 200);
    let escalation = |about: &str, handle: &str| {
        format!(
            "[inspan escalate from=watcher msg={handle}]\n{about} has sat idle for 90 min through 2 nudges, with no \
             gate open. Look at it (t3.t3_thread_read), then wf.reply, relaunch it, or {}. Its thread: {about}",
            inspan::store::close_call(about)
        )
    };
    let store = &s.h.app.store;
    store.outbox_push(WORKER, "[inspan nudge from=watcher msg=m90]\nIdle 45 min.", "m90", &at(0)).unwrap();
    store.outbox_push(TICKET, &escalation(WORKER, "m91"), "m91", &at(0)).unwrap();
    store.outbox_push(TICKET, &escalation("mcp:other", "m92"), "m92", &at(0)).unwrap();
    let texts = |who: &str| -> Vec<String> {
        sent_to(&s.h, who).iter().map(|m| m["message"].as_str().unwrap().to_string()).collect()
    };
    s.h.tick(10).await;
    assert!(texts(WORKER).iter().all(|m| !m.contains("msg=m90")), "{:?}", texts(WORKER));
    let ticket = texts(TICKET);
    assert!(ticket.len() == 1 && ticket[0].contains("msg=m92") && !ticket[0].contains("msg=m91"), "{ticket:?}");
    s.h.fake.put(thread(TICKET, "running", &at(59)));
    store.outbox_push(TICKET, "[inspan reply from=board msg=m93]\nFresh.", "m93", &at(59)).unwrap();
    s.h.tick(60).await;
    assert_eq!(texts(TICKET).len(), 1, "{:?}", texts(TICKET));
    s.h.fake.put(thread(TICKET, "idle", &at(170)));
    let actions = s.h.tick(180).await;
    assert!(actions.contains(&format!("woke snoozed card {id}")), "{actions:?}");
    assert!(texts(WORKER).iter().any(|m| m.contains("msg=m90")), "{:?}", texts(WORKER));
    let ticket = texts(TICKET).join("\n");
    assert!(ticket.contains("msg=m91") && ticket.contains("msg=m93"), "{ticket}");
}

#[tokio::test]
async fn a_gate_sent_with_ready_at_stays_snoozed_until_then_and_a_fresh_ask_wakes_it() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let gate = json!({"kind": "gate", "body": GATE, "readyAt": at(120), "readyWhen": " telemetry has 5 fetches "});
    let r = h.wf(TICKET, "send", gate).await;
    assert_eq!(
        (r["card"].as_str(), r["snoozedUntil"].as_str(), r["readyWhen"].as_str()),
        (Some("a1"), Some(at(120).as_str()), Some("telemetry has 5 fetches"))
    );
    for minutes in [30, 60, 119] {
        assert_eq!(h.tick(minutes).await, Vec::<String>::new(), "at {minutes} min");
        let card = cards(&h).remove(0);
        assert_eq!(card["snoozedUntil"], at(120), "at {minutes} min");
        assert_eq!(card["readyWhen"], "telemetry has 5 fetches");
    }
    assert!(sent_to(&h, TICKET).is_empty());
    assert_eq!(h.tick(120).await, ["woke snoozed card a1"]);
    let card = cards(&h).remove(0);
    assert_eq!((card["id"].as_str(), card.get("snoozedUntil"), card.get("readyWhen")), (Some("a1"), None, None));

    let again = json!({"kind": "gate", "body": GATE, "readyAt": at(300)});
    assert_eq!(h.wf(TICKET, "send", again).await["snoozedUntil"], at(300));
    let fresh = "Telemetry has 6 fetches now.\n**ACTION NEEDED:** reply \"launch\" to launch, here: https://github.com/o/widgets/pull/81";
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": fresh})).await;
    assert!(r.get("snoozedUntil").is_none(), "{r}");
    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!((open[0]["id"] == r["card"], open[0].get("snoozedUntil")), (true, None));
    assert_eq!(open[0]["options"], json!(["launch"]));
    let snoozed = json!({"kind": "gate", "body": GATE, "readyAt": at(400)});
    let r = h.wf(TICKET, "send", snoozed).await;
    let open = cards(&h);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!((open[0]["id"] == r["card"], open[0]["snoozedUntil"].as_str()), (true, Some(at(400).as_str())));
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate.as_deref(), Some("user"));
}

#[tokio::test]
async fn ready_at_is_checked_before_anything_is_sent_and_rounds_up_to_a_second() {
    let h = H::new();
    join_board(&h, TICKET, "widgets#41").await;
    let long = "x".repeat(501);
    for (args, want) in [
        (
            json!({"kind": "gate", "body": GATE, "readyAt": at(-1)}),
            "wf.send: readyAt 2026-11-17T11:59:00Z has already passed",
        ),
        (json!({"kind": "gate", "body": GATE, "readyAt": at(0)}), "has already passed"),
        (
            json!({"kind": "gate", "body": GATE, "readyAt": "after 17:05"}),
            "wf.send: readyAt \"after 17:05\" is not a time",
        ),
        (json!({"kind": "gate", "body": GATE, "readyWhen": "telemetry is in"}), "wf.send: readyWhen needs readyAt"),
        (json!({"kind": "gate", "body": GATE, "readyAt": at(60), "readyWhen": long}), "readyWhen is longer than 500"),
        (json!({"kind": "report", "body": GATE, "readyAt": at(60)}), "apply only to kinds gate and blocker"),
        (json!({"kind": "note", "body": "x", "readyWhen": "later"}), "apply only to kinds gate and blocker"),
    ] {
        let err = h.wf_err(TICKET, "send", args.clone()).await;
        assert!(err.contains(want), "{args}: {err}");
    }
    assert!(cards(&h).is_empty());
    assert_eq!(h.app.store.link_get(TICKET).unwrap().unwrap().gate, None);
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE, "readyAt": "2026-11-17T13:00:00.250Z"})).await;
    assert_eq!(r["snoozedUntil"], "2026-11-17T13:00:01Z");
    let ok = "é".repeat(500);
    let r = h.wf(TICKET, "send", json!({"kind": "gate", "body": GATE, "readyAt": at(60), "readyWhen": ok})).await;
    assert_eq!(r["readyWhen"].as_str().map(|w| w.chars().count()), Some(500));
}

#[tokio::test]
async fn a_ticket_list_checks_a_pool_at_the_launch_effort() {
    use inspan::fake::provider;

    let cfg = Config::from_value(json!({
        "pools": {"lo": {"driver": "claudeAgent", "model": "claude-lo-1", "effort": "low", "members": [{"instanceId": "claude-lo"}]}}
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p-widgets", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    let mut low_only = provider("claude-lo", "claudeAgent", &["claude-lo-1"]);
    low_only["models"][0]["options"][0]["values"] = json!(["low"]);
    s.h.fake.set_providers(vec![provider("claude-2", "claudeAgent", &["claude-opus-5-5"]), low_only]);
    write_workflow_config(
        &s.h,
        json!({"models": {"ticket": [{"pool": "lo"}, {"model": "claude-opus-5-5", "effort": "low"}]},
               "profiles": {"onlylo": {"models": {"ticket": [{"pool": "lo"}]}}}}),
    );

    let res = result(&s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#1', effort: 'high' })").await);
    assert_eq!(
        (res["model"].as_str(), res["effort"].as_str()),
        (Some("claude-opus-5-5"), Some("high")),
        "a pool whose model has no effort high gives way to the next entry: {res}"
    );

    let out =
        s.h.exec("async () => wf.launchTicket({ issue: 'acme/widgets#2', profile: 'onlylo', effort: 'high' })").await;
    assert!(
        err_text(&out)
            .contains("[0] pool lo: pool lo launches its model at effort \"high\": effort high is not offered"),
        "{}",
        out.text
    );
}

#[tokio::test]
async fn the_worker_preview_shows_the_entry_a_worker_launches_on() {
    let s = start(H::new()).await;
    s.h.fake.set_providers(vec![
        inspan::fake::provider("claudeAgent", "claudeAgent", &["claude-opus-5-5"]),
        codex_provider("codex-a", &["gpt-6.2-sol"]),
    ]);
    write_workflow_config(
        &s.h,
        json!({"models": {"worker": [{"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"},
                                     {"model": "claude-opus-5-5", "effort": "high"}]}}),
    );
    let docs = s.h.dir.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let slot = result(&s.h.exec(&format!("async () => (await wf.slot('models', {{ repo: {docs:?} }})).worker")).await);
    assert_eq!(slot["chosen"], 0, "{slot}");
    let body = s.get("/api/models").await;
    assert_eq!(body["worker"]["model"], "gpt-6.2-sol", "{body}");
}

fn choice_reply(model: &str, choice: &str, confidence: f64, probs: &[(&str, f64)]) -> crate::typesafe::Reply {
    let probabilities: serde_json::Map<String, Value> =
        probs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect();
    crate::typesafe::Reply::Json(
        200,
        json!({
            "model": model,
            "answers": {
                "activity": {
                    "type": "choice",
                    "choice": choice,
                    "confidence": confidence,
                    "probabilities": probabilities,
                }
            },
            "usage": { "input_tokens": 90, "output_tokens": 8 }
        }),
        Vec::new(),
    )
}

fn clear_activity_reply(choice: &str) -> crate::typesafe::Reply {
    clear_activity_reply_model("jev-1.16.0", choice)
}

fn clear_activity_reply_model(model: &str, choice: &str) -> crate::typesafe::Reply {
    let all = ["implementation", "testing", "review", "waiting for CI", "addressing feedback", "unclear"];
    let probs: Vec<(&str, f64)> = all.iter().map(|&k| (k, if k == choice { 0.90 } else { 0.02 })).collect();
    choice_reply(model, choice, 0.90, &probs)
}

fn activity_config(dir: &std::path::Path, activity: bool) -> Config {
    Config {
        typesafe: crate::typesafe::enabled(dir),
        decisions: inspan::decide::DecisionsConfig { provider: None, activity, ..Default::default() },
        ..Config::default()
    }
}

#[tokio::test]
async fn activity_labeling_is_disabled_by_default_and_preserves_behavior() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = activity_config(dir.path(), false);
    assert!(!cfg.decisions.activity);
    let s = start(H::build(Vec::new(), cfg)).await;
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("review")]).await;
    let client = s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#12", role: "ticket" });
            return wf.send({ kind: "note", body: "Tests passed, now reading review comments" });
        }"#,
    )
    .await;
    s.h.app.wf.wait_activity_idle().await;

    assert_eq!(client.asked(), 0);
    assert_eq!(mock.requests(), 0);
    let state = s.get("/api/state").await;
    assert_eq!(state["feed"][0]["head"], "Tests passed, now reading review comments");
    assert!(state["feed"][0].get("activity").is_none());
    assert_eq!(state["tree"][0]["latest"]["head"], "Tests passed, now reading review comments");
    assert!(state["tree"][0]["latest"].get("activity").is_none());
    assert!(state["tree"][0]["last"].get("activity").is_none());
    let metrics = s.h.app.wf.activity_metrics();
    assert_eq!((metrics.calls, metrics.labeled, metrics.abstained), (0, 0, 0));
}

fn write_activity(h: &H, enabled: bool) {
    let config = json!({ "typesafe": h.config.typesafe, "decisions": { "activity": enabled } });
    std::fs::write(h.dir.path().join("inspan-config.json"), config.to_string()).unwrap();
}

fn activity_board(cfg: Config) -> H {
    let h = H::build(Vec::new(), cfg);
    write_activity(&h, true);
    h
}

async fn set_activity(h: &H, enabled: bool) {
    write_activity(h, enabled);
    h.app.wf.reload_config().await.unwrap();
}

#[tokio::test]
async fn activity_backfill_keeps_rebound_workers_but_excludes_notes_before_board_membership() {
    let dir = tempfile::tempdir().unwrap();
    let h = H::build(Vec::new(), activity_config(dir.path(), false));
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("testing")]).await;
    h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    h.wf("w0", "join", json!({"parent": BOSS, "label": "worker", "role": "worker"})).await;
    h.wf("w0", "send", json!({"kind": "note", "body": "Testing before joining"})).await;
    join_board(&h, BOSS, "widgets#40").await;
    h.wf("w0", "send", json!({"kind": "note", "body": "Testing after membership"})).await;
    join_board(&h, TICKET, "widgets#41").await;
    let own = h.app.store.msg_new(TICKET, BOARD, "note", "Running a ticket test", T0).unwrap();
    h.wf("w2", "join", json!({"parent": TICKET, "label": "finished", "role": "worker"})).await;
    let closed = h.app.store.msg_new("w2", TICKET, "note", "Running the worker test", T0).unwrap();
    h.wf("w2", "send", json!({"kind": "handoff", "body": "Done"})).await;
    assert!(h.app.store.link_get("w2").unwrap().unwrap().closed);
    h.wf(WORKER, "join", json!({"parent": TICKET, "label": "worker", "role": "worker"})).await;
    h.clock.advance_minutes(1);
    h.wf(WORKER, "send", json!({"kind": "note", "body": "Testing after joining"})).await;
    crate::relay::rebind(&h, TICKET, "mcp:ticket-moved", None);
    set_activity(&h, true).await;
    h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 4);
    let key = inspan::activity::active_key(&h.app.config(), inspan::activity::RUBRIC).unwrap().cache_key();
    assert!(h.app.store.activity_label_has(&own, &key).unwrap());
    assert!(h.app.store.activity_label_has(&closed, &key).unwrap());
    assert_eq!(latest_of_label(&h, "widgets#40")["activity"], "testing");
    assert_eq!(latest_of_label(&h, "widgets#41")["activity"], "testing");
}

#[tokio::test]
async fn activity_enable_catches_up_all_retained_notes_and_remembers_abstentions() {
    let dir = tempfile::tempdir().unwrap();
    let h = H::build(Vec::new(), activity_config(dir.path(), false));
    let (mock, base) =
        crate::typesafe::start(vec![clear_activity_reply("unclear"), clear_activity_reply("testing")]).await;
    h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    join_board(&h, "t1", "widgets#12").await;
    h.wf("w1", "join", json!({"parent": "t1", "label": "worker", "role": "worker"})).await;
    let mut handles = Vec::new();
    for i in 0..210 {
        let (from, to) = if i % 2 == 0 { ("t1", "board") } else { ("w1", "t1") };
        handles.push(h.app.store.msg_new(from, to, "note", &format!("Running test {i}"), T0).unwrap());
    }
    for (from, to, kind, body) in [
        ("t1", "board", "event", "PR opened"),
        ("w1", "t1", "note", "[inspan note] automated"),
        ("t1", "board", "note", r#"{"state":"running"}"#),
        ("board", "board", "note", "New ticket"),
        ("inspan", "t1", "note", "Watcher notice"),
        ("github", "t1", "note", "Checks passed"),
        ("w1", "elsewhere", "note", "Unrelated worker note"),
        ("stranger", "t1", "note", "Unrelated sender"),
    ] {
        h.app.store.msg_new(from, to, kind, body, T0).unwrap();
    }
    assert_eq!(mock.requests(), 0);
    set_activity(&h, true).await;
    h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), handles.len());
    let key = inspan::activity::active_key(&h.app.config(), inspan::activity::RUBRIC).unwrap().cache_key();
    for handle in &handles {
        assert!(h.app.store.activity_label_has(handle, &key).unwrap(), "{handle}");
    }
    assert_eq!(h.app.store.activity_labels_for(&handles, &key).unwrap().len(), handles.len() - 1);
    set_activity(&h, false).await;
    set_activity(&h, true).await;
    h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), handles.len(), "cached abstentions also count as complete");
}

#[tokio::test]
async fn activity_server_start_fills_only_missing_history_including_closed_tickets() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = H::build(Vec::new(), activity_config(dir.path(), false));
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("review")]).await;
    join_board(&h, "t1", "widgets#12").await;
    h.wf("t1", "send", json!({"kind": "note", "body": "Reviewing patch with Bearer SYNTH_HISTORICAL_TOKEN"})).await;
    h.wf("t1", "send", json!({"kind": "handoff", "body": "Done"})).await;
    assert!(h.app.store.link_get("t1").unwrap().unwrap().closed);
    h.config.decisions.activity = true;
    h.config.typesafe.model = "jev-latest".into();
    write_activity(&h, true);
    for _ in 0..2 {
        h.reopen();
        h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
        let mut s = start(h).await;
        let _ = s.get("/api/state").await;
        s.h.app.wf.wait_activity_idle().await;
        let feed = s.h.app.wf.feed(50).unwrap();
        let note = feed.iter().find(|r| r["kind"] == "note").unwrap();
        assert_eq!(note["activity"], "review");
        assert_eq!(mock.requests(), 1);
        assert!(!mock.first().1.to_string().contains("SYNTH_HISTORICAL_TOKEN"));
        s.stop.take().unwrap().send(()).unwrap();
        h = std::mem::replace(&mut s.h, H::new());
    }
}

#[tokio::test]
async fn activity_backfill_and_a_second_server_share_completed_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = H::build(Vec::new(), activity_config(dir.path(), false));
    join_board(&h, "t1", "widgets#12").await;
    for i in 0..8 {
        h.app.store.msg_new("t1", "board", "note", &format!("Running test {i}"), T0).unwrap();
    }
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("testing")]).await;
    h.config.decisions.activity = true;
    write_activity(&h, true);
    h.reopen();
    let peer = h.peer();
    for app in [&h.app, &peer] {
        app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    }
    let (listener, addr) = server::bind(0).await.unwrap();
    let (stop, done) = tokio::sync::oneshot::channel();
    let app = peer.clone();
    let serving = tokio::spawn(server::serve(app, listener, async move {
        let _ = done.await;
    }));
    let s = start(h).await;
    let _ = s.get("/api/state").await;
    s.http.get(format!("http://{addr}/api/state")).send().await.unwrap().error_for_status().unwrap();
    tokio::join!(s.h.app.wf.wait_activity_idle(), peer.wf.wait_activity_idle());
    assert_eq!(mock.requests(), 8);
    assert!(s.h.app.wf.feed(50).unwrap().iter().all(|row| row["activity"] == "testing"));
    stop.send(()).unwrap();
    serving.await.unwrap().unwrap();
}

#[tokio::test]
async fn activity_labels_same_message_in_activity_and_issue_row_transitions_and_ignores_polls() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    let (mock, base) =
        crate::typesafe::start(vec![clear_activity_reply("implementation"), clear_activity_reply("review")]).await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#12", role: "ticket" });
            return wf.send({ kind: "note", body: "Implementing the new parser module" });
        }"#,
    )
    .await;
    s.h.app.wf.wait_activity_idle().await;

    let first = s.get("/api/state").await;
    assert_eq!(first["feed"][0]["activity"], "implementation");
    assert_eq!(first["tree"][0]["latest"]["activity"], "implementation");
    assert_eq!(first["feed"][0]["handle"], first["tree"][0]["latest"]["handle"]);
    assert_eq!(first["feed"][0]["head"], "Implementing the new parser module");

    s.h.clock.advance_minutes(1);
    s.h.exec_as(
        "w1",
        r#"async () => {
            await wf.join({ parent: "t1", label: "widgets#12 PR 1/1", role: "worker" });
            return wf.send({ kind: "note", body: "Tests passed, now reading review comments" });
        }"#,
    )
    .await;
    s.h.app.wf.wait_activity_idle().await;

    let after = s.get("/api/state").await;
    assert_eq!(after["feed"][0]["head"], "Tests passed, now reading review comments");
    assert_eq!(after["feed"][0]["activity"], "review");
    assert_eq!(after["tree"][0]["latest"]["head"], "Tests passed, now reading review comments");
    assert_eq!(after["tree"][0]["latest"]["activity"], "review");
    assert_eq!(after["feed"][0]["handle"], after["tree"][0]["latest"]["handle"]);

    // Polls, refreshes, and a second browser create no new calls.
    let second_browser = reqwest::Client::new();
    for _ in 0..3 {
        let _ = s.get("/api/state").await;
        let _ = s.h.app.wf.feed(50).unwrap();
        let _ = s.h.app.wf.tree().unwrap();
        let resp = second_browser.get(format!("{}/api/state", s.base)).send().await.unwrap();
        assert_eq!(resp.status(), 200);
    }
    s.h.app.wf.wait_activity_idle().await;

    assert_eq!(mock.requests(), 2, "exactly one call per eligible note");
    let (_, req) = mock.first();
    let choices = req["questions"]["activity"]["criteria"].as_object().unwrap();
    for key in ["implementation", "testing", "review", "waiting for CI", "addressing feedback", "unclear"] {
        assert!(choices.contains_key(key), "missing choice {key}");
    }
    let metrics = s.h.app.wf.activity_metrics();
    assert_eq!(metrics.eligible_notes, 2);
    assert_eq!(metrics.calls, 2);
    assert_eq!(metrics.labeled, 2);
    assert_eq!(metrics.abstained, 0);
}

#[tokio::test]
async fn activity_abstains_on_unclear_ambiguity_timeout_and_provider_error() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    s.h.app.wf.set_activity_deadline(Some(std::time::Duration::from_millis(80)));
    let (mock, base) = crate::typesafe::start(vec![
        clear_activity_reply("unclear"),
        choice_reply(
            "jev-1.16.0",
            "review",
            0.70,
            &[
                ("implementation", 0.02),
                ("testing", 0.44),
                ("review", 0.50),
                ("waiting for CI", 0.01),
                ("addressing feedback", 0.02),
                ("unclear", 0.01),
            ],
        ),
        crate::typesafe::Reply::Stall,
        crate::typesafe::status(500, json!({ "error": "boom" })),
    ])
    .await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as("t1", r#"async () => { await wf.join({ parent: "board", label: "widgets#20", role: "ticket" }); }"#)
        .await;

    for (i, body) in [
        "Still thinking through next steps",
        "Checking test output and review thread",
        "Running integration suite slowly",
        "Waiting on checks after rebase",
    ]
    .iter()
    .enumerate()
    {
        s.h.clock.advance_minutes(1);
        s.h.exec_as("t1", &format!(r#"async () => wf.send({{ kind: "note", body: {body:?} }})"#)).await;
        s.h.app.wf.wait_activity_idle().await;
        let state = s.get("/api/state").await;
        assert_eq!(state["feed"][0]["head"], *body, "case {i} keeps note visible");
        assert!(state["feed"][0].get("activity").is_none(), "case {i} omits label in feed");
        assert!(state["tree"][0]["latest"].get("activity").is_none(), "case {i} omits label in issue row");
    }

    assert_eq!(mock.requests(), 4);
    let metrics = s.h.app.wf.activity_metrics();
    assert_eq!(metrics.eligible_notes, 4);
    assert_eq!(metrics.calls, 4);
    assert_eq!(metrics.labeled, 0);
    assert_eq!(metrics.abstained, 2);
    assert_eq!(metrics.timeouts, 1);
    assert_eq!(metrics.errors, 1);
}

#[tokio::test]
async fn activity_keeps_late_feed_labels_without_changing_the_latest_note() {
    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::routing::post;
    use std::sync::Arc;
    use tokio::sync::Notify;

    struct Gate {
        first_started: Notify,
        release_first: Notify,
        count: std::sync::atomic::AtomicUsize,
    }

    async fn gated_answer(State(gate): State<Arc<Gate>>, _body: Bytes) -> Response {
        let n = gate.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let choice = if n == 0 {
            gate.first_started.notify_one();
            gate.release_first.notified().await;
            "implementation"
        } else {
            "testing"
        };
        let all = ["implementation", "testing", "review", "waiting for CI", "addressing feedback", "unclear"];
        let probs: serde_json::Map<String, Value> =
            all.iter().map(|&k| (k.to_string(), json!(if k == choice { 0.90 } else { 0.02 }))).collect();
        let body = json!({
            "model": "jev-1.16.0",
            "answers": { "activity": { "type": "choice", "choice": choice, "confidence": 0.90, "probabilities": probs } },
            "usage": { "input_tokens": 50, "output_tokens": 5 }
        });
        (StatusCode::OK, [("content-type", "application/json")], body.to_string()).into_response()
    }

    let gate = Arc::new(Gate { first_started: Notify::new(), release_first: Notify::new(), count: Default::default() });
    let app = Router::new().route("/v1/systemone", post(gated_answer)).with_state(gate.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#30", role: "ticket" });
            return wf.send({ kind: "note", body: "Implementing the first step" });
        }"#,
    )
    .await;
    // Wait until the first request is in flight inside the mock server.
    gate.first_started.notified().await;

    // While the first request is blocked on the network, wf.send and /api/state do not wait on any workflow lock.
    s.h.clock.advance_minutes(1);
    let sent2 = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        s.h.exec_as("t1", r#"async () => wf.send({ kind: "note", body: "Running cargo test now" })"#),
    )
    .await
    .expect("wf.send must not block on in-flight Jev call");
    let h2 = result(&sent2)["handle"].as_str().unwrap().to_string();

    gate.release_first.notify_one();
    s.h.app.wf.wait_activity_idle().await;

    let state = s.get("/api/state").await;
    assert_eq!(state["tree"][0]["latest"]["handle"], h2);
    assert_eq!(state["tree"][0]["latest"]["activity"], "testing");
    assert_eq!(state["feed"][0]["handle"], h2);
    assert_eq!(state["feed"][0]["activity"], "testing");
    assert_eq!(state["feed"][1]["activity"], "implementation");
    let metrics = s.h.app.wf.activity_metrics();
    assert_eq!(metrics.labeled, 2);
    assert_eq!(metrics.stale_discarded, 0);
}

#[tokio::test]
async fn activity_skips_ineligible_text_redacts_secrets_and_deduplicates_by_handle_model_and_rubric() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    let (mock, base) = crate::typesafe::start(vec![
        clear_activity_reply("addressing feedback"),
        clear_activity_reply("addressing feedback"),
        clear_activity_reply_model("jev-1.17.0", "addressing feedback"),
    ])
    .await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    // Out-of-scope: non-board overseer link.
    s.h.exec_as("boss", r#"async () => wf.init({ role: "overseer" })"#).await;
    s.h.exec_as(
        "side",
        r#"async () => {
            await wf.join({ parent: "boss", label: "side-worker", role: "worker" });
            return wf.send({ kind: "note", body: "Implementing something outside the board" });
        }"#,
    )
    .await;

    // On-board ticket: structured events, generated notices, and JSON payloads are skipped.
    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#40", role: "ticket" });
            await wf.send({ kind: "event", body: "PR opened #99" });
            await wf.send({ kind: "note", body: "[inspan note from=watcher] generated notice" });
            await wf.send({ kind: "note", body: "{\"event\":\"ci_running\"}" });
            return wf.send({ kind: "note", body: "Addressing PR feedback with ghp_1234567890abcdef, Bearer secretToken99999, https://hooks.example.com/cb?%74oken=SYNTH_ENC_TOK_99&api_key=SYNTH_Q_TOK_99#frag=SYNTH_FRAG_88, https://[::1]:8080/cb?token=SYNTH_IPV6_TOK#frag=SYNTH_IPV6_FRAG, 'https://example.com/cb?a=x';token=SYNTH_APOS_TOK', {\"apiKey\":\"SYNTH_JSON_KEY\"}\nAuthorization:Bearer SYNTH_NOSPACE_BEARER\nCookie: a=1; session=SYNTH_COOKIE_1; csrf=SYNTH_COOKIE_2" });
        }"#,
    )
    .await;
    s.h.app.wf.wait_activity_idle().await;

    assert_eq!(mock.requests(), 1, "only the eligible note calls Jev");
    let (_, first_req) = mock.first();
    let submitted = first_req["state"].as_str().unwrap();
    let wire_body = first_req.to_string();
    assert!(submitted.contains("Addressing PR feedback"), "{submitted}");
    for leaked in [
        "ghp_1234567890abcdef",
        "secretToken99999",
        "SYNTH_ENC_TOK_99",
        "SYNTH_Q_TOK_99",
        "SYNTH_FRAG_88",
        "SYNTH_IPV6_TOK",
        "SYNTH_IPV6_FRAG",
        "SYNTH_APOS_TOK",
        "SYNTH_NOSPACE_BEARER",
        "SYNTH_COOKIE_1",
        "SYNTH_COOKIE_2",
        "SYNTH_JSON_KEY",
    ] {
        assert!(!wire_body.contains(leaked), "credential {leaked} must be redacted from wire body: {wire_body}");
    }

    let state = s.get("/api/state").await;
    let handle = state["tree"][0]["latest"]["handle"].as_str().unwrap().to_string();
    assert_eq!(state["tree"][0]["latest"]["activity"], "addressing_feedback");
    assert_eq!(state["feed"][0]["activity"], "addressing_feedback");

    // Re-submitting the same (handle, model, rubric) hits the dedup cache and makes no new call.
    s.h.app.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    s.h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 1);
    assert_eq!(s.h.app.wf.activity_metrics().dedup_hits, 1);

    // Different rubric version triggers a new call.
    s.h.app.wf.classify_activity_for_test(&handle, "activity-v2");
    s.h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 2);

    // Different model version triggers a new call for the original rubric.
    let cfg_path = s.h.dir.path().join("inspan-config.json");
    std::fs::write(
        &cfg_path,
        json!({
            "typesafe": { "enabled": true, "apiKey": crate::typesafe::key_file(dir.path()), "model": "jev-1.17.0" },
            "decisions": { "activity": true }
        })
        .to_string(),
    )
    .unwrap();
    s.h.app.wf.reload_config().await.unwrap();
    s.h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 3);
}

#[tokio::test]
async fn activity_cancels_retry_backoff_when_opt_in_is_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    let (mock, base) = crate::typesafe::start(vec![
        crate::typesafe::Reply::Json(429, json!({}), vec![("retry-after", "5".into())]),
        clear_activity_reply("review"),
    ])
    .await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#41", role: "ticket" });
            return wf.send({ kind: "note", body: "Reading review comments after tests passed" });
        }"#,
    )
    .await;

    // Wait for the first attempt to hit the mock and enter the 5s Retry-After backoff.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    while mock.requests() == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(mock.requests(), 1, "first attempt should have reached mock");

    // Revoke decisions.activity during retry backoff; the worker must cancel promptly with no retry.
    let cfg_path = s.h.dir.path().join("inspan-config.json");
    std::fs::write(
        &cfg_path,
        json!({
            "typesafe": { "enabled": true, "apiKey": crate::typesafe::key_file(dir.path()), "model": "jev-1.16.0" },
            "decisions": { "activity": false }
        })
        .to_string(),
    )
    .unwrap();
    s.h.app.wf.reload_config().await.unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(1), s.h.app.wf.wait_activity_idle())
        .await
        .expect("activity worker must cancel retry backoff immediately after opt-in revocation");
    assert_eq!(mock.requests(), 1, "no retry may be sent after decisions.activity is turned off");
    let state = s.get("/api/state").await;
    assert!(state["feed"][0].get("activity").is_none());
    assert!(state["tree"][0]["latest"].get("activity").is_none());
    assert!(s.h.app.wf.activity_metrics().stale_discarded >= 1);
}

#[tokio::test]
async fn activity_peers_recheck_opt_in_before_retries_and_new_dispatches() {
    let dir = tempfile::tempdir().unwrap();
    let h = activity_board(activity_config(dir.path(), true));
    join_board(&h, "t1", "widgets#41").await;
    let peer = h.peer();
    let (mock, base) = crate::typesafe::start(vec![
        crate::typesafe::Reply::Json(429, json!({}), vec![("retry-after", "1".into())]),
        clear_activity_reply("review"),
    ])
    .await;
    peer.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    let send = |body| {
        let handle = h.app.store.msg_new("t1", "board", "note", body, T0).unwrap();
        peer.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    };
    send("Reviewing code");
    tokio::time::timeout(Duration::from_secs(3), async {
        while mock.requests() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    set_activity(&h, false).await;
    send("Checking the review");
    peer.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn activity_uses_the_store_lock_with_a_read_only_config_directory() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let h = activity_board(activity_config(dir.path(), true));
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("config.json");
    std::fs::copy(h.dir.path().join("inspan-config.json"), &path).unwrap();
    h.app.wf.set_config_path(path);
    std::fs::set_permissions(other.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("testing")]).await;
    h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    join_board(&h, "t1", "widgets#41").await;
    let lock = std::fs::File::create(h.app.store.path().with_extension("activity-settings.lock")).unwrap();
    lock.lock().unwrap();
    h.wf("t1", "send", json!({"kind":"note", "body":"Testing the parser"})).await;
    assert!(tokio::time::timeout(Duration::from_millis(100), h.app.wf.wait_activity_idle()).await.is_err());
    assert_eq!(mock.requests(), 0);
    drop(lock);
    h.app.wf.wait_activity_idle().await;
    std::fs::set_permissions(other.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(mock.requests(), 1);
    assert_eq!(h.app.wf.feed(10).unwrap()[0]["activity"], "testing");
}

#[tokio::test]
async fn activity_retries_failed_history_after_managed_key_replacement() {
    use inspan::typesafe_key::TypesafeKeyBody;

    let dir = tempfile::tempdir().unwrap();
    let mut cfg = activity_config(dir.path(), true);
    cfg.typesafe.api_key = None;
    let h = activity_board(cfg);
    let wf = &h.app.wf;
    wf.set_typesafe_key(TypesafeKeyBody { key: crate::typesafe::MARKER.into() }).await.unwrap();
    wf.wait_activity_idle().await;
    let (mock, base) = crate::typesafe::start(vec![
        crate::typesafe::Reply::Json(401, json!({}), vec![]),
        clear_activity_reply("review"),
    ])
    .await;
    wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    join_board(&h, "t1", "widgets#41").await;
    h.wf("t1", "send", json!({"kind":"note", "body":"Reviewing the tests"})).await;
    wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 1);
    assert!(wf.feed(10).unwrap()[0]["activity"].is_null());
    let reference = h.app.config().typesafe.api_key.clone();
    wf.set_typesafe_key(TypesafeKeyBody { key: "tsk-SECOND-SYNTHETIC-1216".into() }).await.unwrap();
    wf.wait_activity_idle().await;
    assert_eq!(h.app.config().typesafe.api_key, reference);
    assert_eq!(mock.requests(), 2);
    assert_eq!(wf.feed(10).unwrap()[0]["activity"], "review");
}

#[tokio::test]
async fn activity_alias_dispatch_waits_for_settings_and_ignores_agent_access() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = activity_config(dir.path(), true);
    cfg.typesafe.model = "jev-latest".into();
    let mut h = activity_board(cfg);
    join_board(&h, "t1", "widgets#41").await;
    let peer = h.peer();
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("review")]).await;
    peer.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    let handle = h.app.store.msg_new("t1", BOARD, "note", "Reading the test results", T0).unwrap();
    let lock = std::fs::File::create(h.dir.path().join(".inspan-config.json.inspan-lock")).unwrap();
    lock.lock().unwrap();
    peer.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    tokio::time::timeout(Duration::from_secs(3), async {
        while peer.wf.activity_metrics().calls == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(50), peer.wf.wait_activity_idle()).await.is_err());
    assert!(h.app.store.meta_get("activity_attempt").unwrap().is_none());
    write_activity(&h, false);
    drop(lock);
    peer.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 0);
    h.config.typesafe.sandbox = true;
    write_activity(&h, true);
    peer.wf.classify_activity_for_test(&handle, inspan::activity::RUBRIC);
    peer.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 1);
}

#[tokio::test]
async fn activity_moving_alias_invalidates_prior_model_version() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = activity_config(dir.path(), true);
    cfg.typesafe.model = "jev-latest".into();
    let s = start(activity_board(cfg)).await;
    let (mock, base) = crate::typesafe::start(vec![
        clear_activity_reply_model("jev-1.16.0", "implementation"),
        clear_activity_reply_model("jev-1.17.0", "review"),
    ])
    .await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#42", role: "ticket" });
            return wf.send({ kind: "note", body: "Implementing the first step" });
        }"#,
    )
    .await;
    s.h.app.wf.wait_activity_idle().await;
    let first = s.get("/api/state").await;
    assert_eq!(first["feed"][0]["activity"], "implementation");
    assert_eq!(first["tree"][0]["latest"]["activity"], "implementation");

    // When jev-latest resolves to jev-1.17.0, the older jev-1.16.0 cache entry is no longer served.
    s.h.clock.advance_minutes(1);
    s.h.exec_as("t1", r#"async () => wf.send({ kind: "note", body: "Tests passed, now reading review comments" })"#)
        .await;
    s.h.app.wf.wait_activity_idle().await;
    let after = s.get("/api/state").await;
    assert_eq!(after["feed"][0]["activity"], "review");
    assert_eq!(after["tree"][0]["latest"]["activity"], "review");
    assert_eq!(after["feed"][1]["activity"], "review");
    assert_eq!(mock.requests(), 3, "the previous note was reclassified on the new version");
}

#[tokio::test]
async fn activity_pins_follow_up_requests_and_fills_history_on_alias_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = activity_config(dir.path(), true);
    cfg.typesafe.model = "jev-latest".into();
    let h = activity_board(cfg);
    let (mock, base) = crate::typesafe::start(vec![
        clear_activity_reply_model("jev-1.16.0", "testing"),
        clear_activity_reply_model("jev-1.17.0", "review"),
        clear_activity_reply_model("jev-1.17.0", "testing"),
        clear_activity_reply_model("jev-1.16.0", "implementation"),
        clear_activity_reply_model("jev-1.16.0", "review"),
    ])
    .await;
    h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    join_board(&h, "t1", "widgets#42").await;
    for body in ["Running tests", "Reviewing the fixes"] {
        h.wf("t1", "send", json!({"kind": "note", "body": body})).await;
        tokio::time::timeout(Duration::from_secs(3), h.app.wf.wait_activity_idle()).await.unwrap();
    }
    assert_eq!(mock.requests(), 3);
    assert_eq!(mock.seen_model(2), "jev-1.17.0");
    let feed = h.app.wf.feed(10).unwrap();
    assert_eq!(feed[0]["activity"], "review");
    assert_eq!(feed[1]["activity"], "testing");

    h.wf("t1", "send", json!({"kind": "note", "body": "Writing code"})).await;
    tokio::time::timeout(Duration::from_secs(3), h.app.wf.wait_activity_idle()).await.unwrap();
    assert_eq!(mock.requests(), 5);
    assert_eq!(mock.seen_model(3), "jev-latest");
    assert_eq!(mock.seen_model(4), "jev-1.16.0");
    let feed = h.app.wf.feed(10).unwrap();
    assert_eq!(feed[0]["activity"], "implementation");
    assert_eq!(feed[1]["activity"], "review");
    assert_eq!(feed[2]["activity"], "testing");
}

#[tokio::test]
async fn activity_cancels_retry_backoff_when_region_changes_with_same_model() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    let (mock, base) = crate::typesafe::start(vec![
        crate::typesafe::Reply::Json(429, json!({}), vec![("retry-after", "5".into())]),
        clear_activity_reply("review"),
    ])
    .await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#43", role: "ticket" });
            return wf.send({ kind: "note", body: "Reading review comments after tests passed" });
        }"#,
    )
    .await;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    while mock.requests() == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(mock.requests(), 1);

    let cfg_path = s.h.dir.path().join("inspan-config.json");
    std::fs::write(
        &cfg_path,
        json!({
            "typesafe": {
                "enabled": true,
                "apiKey": crate::typesafe::key_file(dir.path()),
                "model": "jev-1.16.0",
                "baseUrl": inspan::typesafe::US_BASE_URL
            },
            "decisions": { "activity": true }
        })
        .to_string(),
    )
    .unwrap();
    s.h.app.wf.reload_config().await.unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(1), s.h.app.wf.wait_activity_idle())
        .await
        .expect("activity worker must cancel retry backoff when TypeSafe region changes");
    assert_eq!(mock.requests(), 2, "the new region gets one fresh attempt");
    assert_eq!(s.h.app.wf.activity_metrics().labeled, 1);
    assert!(s.h.app.wf.activity_metrics().stale_discarded >= 1);
}

#[tokio::test]
async fn activity_out_of_order_alias_responses_do_not_regress_model_version() {
    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::routing::post;
    use std::sync::Arc;
    use tokio::sync::Notify;

    struct AliasGate {
        first_started: Notify,
        second_finished: Notify,
        count: std::sync::atomic::AtomicUsize,
    }

    async fn alias_answer(State(gate): State<Arc<AliasGate>>, _body: Bytes) -> Response {
        let n = gate.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (model, choice) = if n == 0 {
            gate.first_started.notify_one();
            gate.second_finished.notified().await;
            ("jev-1.16.0", "implementation")
        } else {
            ("jev-1.17.0", "review")
        };
        let all = ["implementation", "testing", "review", "waiting for CI", "addressing feedback", "unclear"];
        let probs: serde_json::Map<String, Value> =
            all.iter().map(|&k| (k.to_string(), json!(if k == choice { 0.90 } else { 0.02 }))).collect();
        let body = json!({
            "model": model,
            "answers": { "activity": { "type": "choice", "choice": choice, "confidence": 0.90, "probabilities": probs } },
            "usage": { "input_tokens": 50, "output_tokens": 5 }
        });
        (StatusCode::OK, [("content-type", "application/json")], body.to_string()).into_response()
    }

    let gate =
        Arc::new(AliasGate { first_started: Notify::new(), second_finished: Notify::new(), count: Default::default() });
    let app = Router::new().route("/v1/systemone", post(alias_answer)).with_state(gate.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = tempfile::tempdir().unwrap();
    let mut cfg = activity_config(dir.path(), true);
    cfg.typesafe.model = "jev-latest".into();
    let s = start(activity_board(cfg)).await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#44", role: "ticket" });
            return wf.send({ kind: "note", body: "Implementing feature on ticket one" });
        }"#,
    )
    .await;
    gate.first_started.notified().await;

    s.h.clock.advance_minutes(1);
    let peer = s.h.peer();
    peer.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    join_board(&s.h, "t2", "widgets#45").await;
    let second = peer.store.msg_new("t2", "board", "note", "Reading review comments", &at(2)).unwrap();
    peer.wf.classify_activity_for_test(&second, inspan::activity::RUBRIC);

    // Wait until ticket 2's jev-1.17.0 label is visible before releasing ticket 1's older jev-1.16.0 reply.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let state = s.get("/api/state").await;
        let t2 = state["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#45").cloned();
        if t2.and_then(|t| t["latest"]["activity"].as_str().map(str::to_string)).as_deref() == Some("review") {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for ticket 2 jev-1.17.0 label");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    gate.second_finished.notify_one();
    s.h.app.wf.wait_activity_idle().await;

    s.h.app.wf.classify_activity_for_test(&second, inspan::activity::RUBRIC);
    s.h.app.wf.wait_activity_idle().await;
    assert_eq!(gate.count.load(std::sync::atomic::Ordering::SeqCst), 3);
    assert!(peer.wf.feed(10).unwrap().iter().any(|m| m["handle"] == second && m["activity"] == "review"));
    let state = s.get("/api/state").await;
    let t2 = state["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#45").unwrap();
    let t1 = state["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#44").unwrap();
    assert_eq!(t2["latest"]["activity"], "review", "newer jev-1.17.0 label must stay active");
    assert_eq!(t1["latest"]["activity"], "review", "the delayed note needs a decision under the shared version");
}

#[tokio::test]
async fn activity_classifies_committed_waking_note_even_if_wake_delivery_fails() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    let (mock, base) = crate::typesafe::start(vec![clear_activity_reply("review")]).await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as("t1", r#"async () => wf.join({ parent: "board", label: "widgets#46", role: "ticket" })"#).await;
    s.h.exec_as("w1", r#"async () => wf.join({ parent: "t1", label: "widgets#46 PR 1/1", role: "worker" })"#).await;

    // Stall parent wake delivery and cancel wf.send mid-wake after the note has committed.
    s.h.fake.set_delay(std::time::Duration::from_secs(5));
    let cancelled = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        s.h.exec_as(
            "w1",
            r#"async () => wf.send({ kind: "note", wake: true, body: "Tests passed, now reading review comments" })"#,
        ),
    )
    .await;
    assert!(cancelled.is_err(), "expected wf.send to stall in wake delivery and be cancelled");

    s.h.app.wf.wait_activity_idle().await;
    assert_eq!(mock.requests(), 1, "committed note must still be classified despite cancelled wake");
    let state = s.get("/api/state").await;
    assert_eq!(state["feed"][0]["activity"], "review");
    assert_eq!(state["tree"][0]["latest"]["activity"], "review");
}

#[tokio::test]
async fn activity_cancels_retry_backoff_on_aba_opt_in_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let s = start(activity_board(activity_config(dir.path(), true))).await;
    let (mock, base) = crate::typesafe::start(vec![
        crate::typesafe::Reply::Json(429, json!({}), vec![("retry-after", "5".into())]),
        clear_activity_reply("review"),
    ])
    .await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#47", role: "ticket" });
            return wf.send({ kind: "note", body: "Reading review comments after tests passed" });
        }"#,
    )
    .await;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    while mock.requests() == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(mock.requests(), 1);

    // Toggle activity off then immediately back on (A -> B -> A) while the first job is in backoff.
    let cfg_path = s.h.dir.path().join("inspan-config.json");
    for activity in [false, true] {
        std::fs::write(
            &cfg_path,
            json!({
                "typesafe": { "enabled": true, "apiKey": crate::typesafe::key_file(dir.path()), "model": "jev-1.16.0" },
                "decisions": { "activity": activity }
            })
            .to_string(),
        )
        .unwrap();
        s.h.app.wf.reload_config().await.unwrap();
    }

    tokio::time::timeout(std::time::Duration::from_secs(1), s.h.app.wf.wait_activity_idle())
        .await
        .expect("ABA toggle must cancel the earlier-generation retry immediately");
    assert_eq!(mock.requests(), 2, "re-enabling must pick up the interrupted note once");
    assert_eq!(s.h.app.wf.activity_metrics().labeled, 1);
    assert!(s.h.app.wf.activity_metrics().stale_discarded >= 1);
}

#[tokio::test]
async fn activity_retry_attempt_updates_alias_and_stale_ticket_completion_does_not_move_alias() {
    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::{IntoResponse, Response};
    use axum::routing::post;
    use std::sync::Arc;
    use tokio::sync::Notify;

    struct Gate {
        first_429_sent: Notify,
        stale_started: Notify,
        release_stale: Notify,
        count: std::sync::atomic::AtomicUsize,
    }

    async fn answer(State(gate): State<Arc<Gate>>, _body: Bytes) -> Response {
        let n = gate.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mk = |model: &str, choice: &str| {
            let all = ["implementation", "testing", "review", "waiting for CI", "addressing feedback", "unclear"];
            let probs: serde_json::Map<String, Value> =
                all.iter().map(|&k| (k.to_string(), json!(if k == choice { 0.90 } else { 0.02 }))).collect();
            let body = json!({
                "model": model,
                "answers": { "activity": { "type": "choice", "choice": choice, "confidence": 0.90, "probabilities": probs } },
                "usage": { "input_tokens": 50, "output_tokens": 5 }
            });
            (StatusCode::OK, [("content-type", "application/json")], body.to_string()).into_response()
        };
        match n {
            // Attempt 1 (ticket 1): 429 with 1s Retry-After so ticket 2 completes attempt 2 before ticket 1 retries.
            0 => {
                gate.first_429_sent.notify_one();
                (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")], "{}").into_response()
            }
            // Attempt 2 (ticket 2): old model jev-1.16.0.
            1 => mk("jev-1.16.0", "testing"),
            // Attempt 3 (ticket 1 retry): newer model jev-1.17.0 must win over attempt 2.
            2 => mk("jev-1.17.0", "review"),
            3 => mk("jev-1.17.0", "testing"),
            4 => {
                gate.stale_started.notify_one();
                gate.release_stale.notified().await;
                mk("jev-1.18.0", "implementation")
            }
            5 => mk("jev-1.17.0", "addressing feedback"),
            6 => mk("jev-1.17.0", "review"),
            7 => {
                gate.stale_started.notify_one();
                gate.release_stale.notified().await;
                mk("jev-1.17.0", "testing")
            }
            _ => mk("jev-1.18.0", "implementation"),
        }
    }

    let gate = Arc::new(Gate {
        first_429_sent: Notify::new(),
        stale_started: Notify::new(),
        release_stale: Notify::new(),
        count: Default::default(),
    });
    let app = Router::new().route("/v1/systemone", post(answer)).with_state(gate.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = tempfile::tempdir().unwrap();
    let mut cfg = activity_config(dir.path(), true);
    cfg.typesafe.model = "jev-latest".into();
    let s = start(activity_board(cfg)).await;
    s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));

    // Part A (S5): Job 1 hits 429 (attempt 1), Job 2 gets jev-1.16.0 (attempt 2), Job 1 retries and gets jev-1.17.0 (attempt 3).
    s.h.exec_as(
        "t1",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#48", role: "ticket" });
            return wf.send({ kind: "note", body: "Tests passed, now reading review comments" });
        }"#,
    )
    .await;
    gate.first_429_sent.notified().await;
    s.h.exec_as(
        "t2",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#49", role: "ticket" });
            return wf.send({ kind: "note", body: "Running unit tests" });
        }"#,
    )
    .await;
    s.h.app.wf.wait_activity_idle().await;
    let state = s.get("/api/state").await;
    let t1 = state["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#48").unwrap();
    assert_eq!(t1["latest"]["activity"], "review", "retry attempt 3 with jev-1.17.0 must not be discarded: {t1}");

    // Part B (S14): Ticket 3's stale completion reporting jev-1.18.0 must NOT move the alias and hide ticket 1's jev-1.17.0 label.
    s.h.clock.advance_minutes(1);
    s.h.exec_as(
        "t3",
        r#"async () => {
            await wf.join({ parent: "board", label: "widgets#50", role: "ticket" });
            return wf.send({ kind: "note", body: "Implementing first draft" });
        }"#,
    )
    .await;
    gate.stale_started.notified().await;
    s.h.clock.advance_minutes(1);
    s.h.exec_as("t3", r#"async () => wf.send({ kind: "note", body: "Addressing PR review comments" })"#).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let cur = s.get("/api/state").await;
        let t3 = cur["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#50").cloned();
        if t3.and_then(|t| t["latest"]["activity"].as_str().map(str::to_string)).as_deref()
            == Some("addressing_feedback")
        {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for ticket 3 newer note label");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    gate.release_stale.notify_one();
    s.h.app.wf.wait_activity_idle().await;

    let after = s.get("/api/state").await;
    let t1_after = after["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#48").unwrap();
    let t3_after = after["tree"].as_array().unwrap().iter().find(|t| t["label"] == "widgets#50").unwrap();
    assert_eq!(
        t1_after["latest"]["activity"], "review",
        "stale completion must not hide valid labels on other tickets"
    );
    assert_eq!(t3_after["latest"]["activity"], "addressing_feedback");

    s.h.wf("t1", "send", json!({"kind":"note", "body":"Running earlier tests"})).await;
    tokio::time::timeout(Duration::from_secs(3), gate.stale_started.notified()).await.unwrap();
    s.h.wf("t2", "send", json!({"kind":"note", "body":"Writing more code"})).await;
    tokio::time::timeout(Duration::from_secs(3), async {
        while latest_of_label(&s.h, "widgets#49")["activity"] != "implementation" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    gate.release_stale.notify_one();
    s.h.app.wf.wait_activity_idle().await;
    assert_eq!(latest_of_label(&s.h, "widgets#48")["activity"], "implementation");
}
