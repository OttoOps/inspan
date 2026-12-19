use std::sync::Arc;

use crate::board::{Srv, start};
use crate::common::*;
use crate::typesafe::{Logs, Mock, Reply, enabled, ok, status};
use inspan::config::Config;
use inspan::fake::project;
use serde_json::{Map, Value, json};

const MOBILE: &str = "the mobile client one, issue 380";

struct Board {
    s: Srv,
    mock: Arc<Mock>,
    client: Arc<inspan::typesafe::Client>,
    _dir: tempfile::TempDir,
}

async fn board(launch: bool, trackers: Value, replies: Vec<Reply>) -> Board {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::from_value(json!({ "trackers": trackers, "maxTicketsTotal": 3 })).unwrap();
    config.typesafe = enabled(dir.path());
    config.typesafe.timeout_secs = 1;
    config.decisions.launch = launch;
    let s = start(H::build(Vec::new(), config)).await;
    s.h.fake.set_projects(projects());
    s.h.remotes.set("/src/mobile", "git@github.com:acme/mobile.git");
    s.h.remotes.set("/src/mobile-web", "git@github.com:acme/mobile-web.git");
    s.h.remotes.set("/src/widgets", "git@github.com:acme/widgets.git");
    let (mock, base) = crate::typesafe::start(replies).await;
    let client = s.h.app.wf.set_typesafe_client(inspan::typesafe::Client::with_endpoint(&base));
    Board { s, mock, client, _dir: dir }
}

fn projects() -> Vec<Value> {
    [
        ("p-mobile", "/src/mobile", "Mobile Client"),
        ("p-mobile-web", "/src/mobile-web", "Mobile Web"),
        ("p-widgets", "/src/widgets", "Widget Shop"),
        ("p-scratch", "/src/scratch", "Scratch Pad"),
    ]
    .into_iter()
    .map(|(id, root, title)| {
        let mut p = project(id, root);
        p["title"] = json!(title);
        p
    })
    .collect()
}

fn choice(pick: &str, confidence: f64, options: usize) -> Value {
    let mut keys: Vec<String> = (1..=options).map(|i| format!("c{i}")).collect();
    keys.push("none".into());
    let rest = (1.0 - confidence) / (keys.len() - 1) as f64;
    let probabilities: Map<String, Value> =
        keys.into_iter().map(|k| (k.clone(), json!(if k == pick { confidence } else { rest }))).collect();
    json!({ "type": "choice", "choice": pick, "confidence": confidence, "probabilities": probabilities })
}

fn picks(answers: &[(&str, &str, f64)]) -> Reply {
    picks_of(3, answers)
}

fn picks_of(options: usize, answers: &[(&str, &str, f64)]) -> Reply {
    let answers: Map<String, Value> =
        answers.iter().map(|(line, pick, confidence)| (line.to_string(), choice(pick, *confidence, options))).collect();
    ok(Value::Object(answers))
}

async fn launch(s: &Srv, issues: Value) -> Vec<Value> {
    let r = s.post("/api/launch", json!({ "issues": issues }), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    body["results"].as_array().unwrap().clone()
}

fn scratches(s: &Srv) -> Vec<Value> {
    s.h.fake.launched().into_iter().filter(|l| l["scratch"] == true).collect()
}

fn tickets(s: &Srv) -> Vec<Value> {
    s.h.fake.launched().into_iter().filter(|l| l["scratch"] != true).collect()
}

fn suggested(r: &Value, line: &str, project: &str, title: &str, issue: &str) {
    assert_eq!(
        (&r["ok"], &r["issue"], &r["resolution"], &r["suggested"]),
        (&json!(false), &json!(line), &json!("clarify"), &json!("jev")),
        "{r}"
    );
    assert_eq!(r["options"], json!([{ "project": project, "title": title, "issue": issue }]), "{r}");
    assert!(r["question"].as_str().unwrap().starts_with(&format!("Jev suggests {title} for issue ")), "{r}");
    assert!(r["suggestion"].as_str().is_some_and(|t| !t.is_empty()), "{r}");
}

fn confirm(r: &Value) -> Value {
    let o = &r["options"][0];
    json!([{ "issue": o["issue"], "project": o["project"], "suggestion": r["suggestion"] }])
}

#[tokio::test]
async fn launch_suggestions_are_off_by_default() {
    assert!(!Config::default().decisions.launch);
    let b = board(false, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    assert_eq!((&got[0]["pending"], &got[0]["resolve"]), (&json!(true), &json!("l1")), "{got:?}");
    assert_eq!((b.client.asked(), b.mock.requests()), (0, 0));
    assert_eq!(scratches(&b.s).len(), 1);
    assert_eq!(b.s.h.app.wf.launch_suggest_metrics(), Default::default());
}

#[tokio::test]
async fn a_fully_suggested_batch_starts_no_resolver_thread_and_keeps_the_number() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    let lines = [MOBILE, "issue 7 in the mobile-web repo"];
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9), ("line2", "c2", 0.8)])]).await;
    let got = launch(&b.s, json!(lines)).await;
    suggested(&got[0], lines[0], "p-mobile", "Mobile Client", "acme/mobile#380");
    suggested(&got[1], lines[1], "p-mobile-web", "Mobile Web", "acme/mobile-web#7");
    assert!(b.s.h.fake.launched().is_empty(), "no resolver thread and no ticket before confirmation");
    assert_eq!(b.mock.requests(), 1, "one call for the whole batch");

    let (_, sent) = b.mock.first();
    let wire = sent.to_string();
    assert_eq!(sent["state"]["line1"], "the mobile client one, issue <number>", "{sent}");
    assert_eq!(sent["state"]["line2"], "issue <number> in the mobile-web repo", "{sent}");
    for local in ["380", "acme/", "github.com", "p-mobile", "p-widgets", "/src/"] {
        assert!(!wire.contains(local), "{local} left the machine: {wire}");
    }
    let criteria = &sent["questions"]["line1"]["criteria"];
    assert_eq!(criteria["c1"], json!({ "aliases": ["Mobile Client", "mobile"], "tracker": "github" }));
    assert_eq!(criteria["c2"], json!({ "aliases": ["Mobile Web", "mobile-web"], "tracker": "github" }));
    assert_eq!(criteria["c3"], json!({ "aliases": ["Widget Shop", "widgets"], "tracker": "github" }));
    assert!(criteria.get("c4").is_none(), "a project with no remote takes no issue number: {criteria}");

    let m = b.s.h.app.wf.launch_suggest_metrics();
    assert_eq!((m.batches, m.batches_spared, m.calls, m.suggested, m.confirmed), (1, 1, 1, 2, 0));

    let done = launch(&b.s, confirm(&got[0])).await;
    assert_eq!((&done[0]["ok"], &done[0]["label"]), (&json!(true), &json!("mobile#380")), "{done:?}");
    assert_eq!(tickets(&b.s).len(), 1);
    assert!(scratches(&b.s).is_empty());
    let m = b.s.h.app.wf.launch_suggest_metrics();
    assert_eq!(m.confirmed, 1);
    assert!(m.confirm_ms_max >= m.confirm_ms_total / m.confirmed.max(1));

    let again = launch(&b.s, confirm(&got[0])).await;
    assert_eq!(again[0]["ok"], false, "{again:?}");
    assert!(again[0]["error"].as_str().unwrap().contains("mobile#380 was launched"), "{again:?}");
    assert_eq!(tickets(&b.s).len(), 1, "a duplicate confirmation launches nothing");
    assert_eq!(b.s.h.app.wf.launch_suggest_metrics().confirmed, 1, "a suggestion is confirmed once");

    let written = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    for text in ["mobile client one", "mobile-web repo"] {
        assert!(!written.contains(text), "the logs hold submitted text {text:?}: {written}");
    }
}

#[tokio::test]
async fn deterministic_lines_and_answered_lines_never_ask_jev() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!(["acme/widgets#1", "widgets issue 2", "issue 380", "p-scratch#2"])).await;
    let kinds: Vec<(&Value, &Value)> = got.iter().map(|r| (&r["ok"], &r["resolution"])).collect();
    assert_eq!(
        kinds,
        [
            (&json!(true), &json!("ref")),
            (&json!(true), &json!("shorthand")),
            (&json!(false), &json!("clarify")),
            (&json!(false), &json!("unresolved")),
        ],
        "{got:?}"
    );
    assert!(got[2].get("suggested").is_none(), "a bare number keeps its own question: {got:?}");
    let answered = launch(&b.s, json!([{ "issue": MOBILE, "answer": "the phone one" }])).await;
    assert_eq!(answered[0]["pending"], true, "{answered:?}");
    assert_eq!((b.client.asked(), b.mock.requests()), (0, 0));
    assert_eq!(scratches(&b.s).len(), 1);
}

#[tokio::test]
async fn a_mixed_batch_sends_only_its_unsuggested_lines_to_one_resolver_thread() {
    let lines = ["acme/widgets#1", MOBILE, "the login bug", "the phone app, issue 9"];
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9), ("line3", "none", 0.7)])]).await;
    let got = launch(&b.s, json!(lines)).await;
    assert_eq!((&got[0]["ok"], &got[0]["resolution"]), (&json!(true), &json!("ref")), "{got:?}");
    suggested(&got[1], lines[1], "p-mobile", "Mobile Client", "acme/mobile#380");
    for (r, (line, slot)) in got[2..].iter().zip([(lines[2], 0), (lines[3], 1)]) {
        assert_eq!(
            r,
            &json!({"ok": false, "pending": true, "issue": line, "resolution": "model", "resolve": "l1", "slot": slot})
        );
    }
    assert_eq!(scratches(&b.s).len(), 1);
    let (_, sent) = b.mock.first();
    assert_eq!(sent["questions"].as_object().unwrap().keys().collect::<Vec<_>>(), ["line1", "line3"], "{sent}");
    assert!(sent.to_string().find("login").is_none(), "a line with no issue number is not sent: {sent}");
    let brief = b.s.h.fake.sent()[0]["message"].as_str().unwrap().to_string();
    assert!(brief.contains("1. \"the login bug\"") && brief.contains("2. \"the phone app, issue 9\""), "{brief}");
    assert!(!brief.contains("mobile client one"), "{brief}");
    let m = b.s.h.app.wf.launch_suggest_metrics();
    assert_eq!((m.batches, m.batches_spared, m.suggested, m.declined), (1, 0, 1, 1));
}

type Counted = fn(&inspan::launch_suggest::LaunchSuggestMetrics) -> u64;

#[tokio::test]
async fn a_failed_or_unsure_answer_keeps_the_resolver_path() {
    let wrong = ok(json!({ "line1": { "type": "choice", "choice": "c1", "confidence": 0.9,
                                       "probabilities": { "c1": 0.9, "none": 0.1 } } }));
    let cases: [(&str, Reply, Counted); 4] = [
        ("unsure", picks(&[("line1", "c1", 0.4)]), |m| m.declined),
        ("invalid", wrong, |m| m.invalid),
        ("refused", status(400, json!({ "detail": "bad request" })), |m| m.errors),
        ("timeout", Reply::Stall, |m| m.timeouts),
    ];
    for (case, reply, counted) in cases {
        let b = board(true, json!({}), vec![reply]).await;
        let got = launch(&b.s, json!([MOBILE, "the login bug"])).await;
        for (slot, r) in got.iter().enumerate() {
            assert_eq!(
                (&r["pending"], &r["resolve"], &r["slot"]),
                (&json!(true), &json!("l1"), &json!(slot)),
                "{case}"
            );
        }
        assert_eq!(scratches(&b.s).len(), 1, "{case}");
        assert!(tickets(&b.s).is_empty(), "{case}");
        let m = b.s.h.app.wf.launch_suggest_metrics();
        assert_eq!((m.calls, counted(&m), m.suggested, m.batches_spared), (1, 1, 0, 0), "{case}");
    }
}

#[tokio::test]
async fn a_retried_batch_follows_its_resolver_without_asking_again() {
    let b = board(true, json!({}), vec![status(400, json!({ "detail": "bad request" }))]).await;
    let first = launch(&b.s, json!([MOBILE])).await;
    assert_eq!(first[0]["resolve"], "l1", "{first:?}");
    let again = launch(&b.s, json!([MOBILE])).await;
    assert_eq!(again, first, "the retry follows the first batch");
    assert_eq!(b.mock.requests(), 1);
    assert_eq!(scratches(&b.s).len(), 1);
}

#[tokio::test]
async fn a_retried_mixed_batch_keeps_its_split_and_its_resolver() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let first = launch(&b.s, json!([MOBILE, "the login bug"])).await;
    suggested(&first[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    assert_eq!((&first[1]["resolve"], &first[1]["slot"]), (&json!("l1"), &json!(0)), "{first:?}");
    let again = launch(&b.s, json!([MOBILE, "the login bug"])).await;
    assert_eq!(again, first, "the retry gets the same split back");
    assert_eq!(b.mock.requests(), 1, "with no second question");
    assert_eq!(scratches(&b.s).len(), 1, "and no second resolver");
}

#[tokio::test]
async fn a_suggestion_names_no_secret_and_expires_unknown() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    for line in ["the corp.example one, issue 3", "the acme/mobile-ish one, issue 3", "the p-mobile one, issue 3"] {
        let got = launch(&b.s, json!([line])).await;
        assert_eq!(got[0]["pending"], true, "{line} goes to the resolver: {got:?}");
    }
    assert_eq!(b.mock.requests(), 0, "a line naming a path, host or project id is never sent");
    let forged = json!([{ "issue": "acme/mobile#380", "project": "p-mobile", "suggestion": "s-unknown" }]);
    let refused = launch(&b.s, forged).await;
    assert_eq!((&refused[0]["ok"], &refused[0]["resolution"]), (&json!(false), &json!("suggested")), "{refused:?}");
    assert!(refused[0]["error"].as_str().unwrap().contains("expired"), "{refused:?}");
    assert!(tickets(&b.s).is_empty());
}

#[tokio::test]
async fn a_jira_suggestion_whose_site_changed_launches_nothing() {
    let ops = |site: &str| json!({ "jira": { "OPS": { "project": "p-scratch", "site": site } } });
    let b = board(true, ops("https://jira-a.example"), vec![picks_of(4, &[("line1", "c4", 0.9)])]).await;
    let line = "the scratch pad one, issue 380";
    let got = launch(&b.s, json!([line])).await;
    suggested(&got[0], line, "p-scratch", "Scratch Pad", "OPS-380");
    let config = json!({ "typesafe": b.s.h.config.typesafe, "decisions": { "launch": true },
                         "trackers": ops("https://jira-b.example"), "maxTicketsTotal": 3 });
    std::fs::write(b.s.h.dir.path().join("inspan-config.json"), config.to_string()).unwrap();
    b.s.h.app.wf.reload_config().await.unwrap();
    let moved = launch(&b.s, confirm(&got[0])).await;
    assert_eq!((&moved[0]["ok"], &moved[0]["resolution"]), (&json!(false), &json!("suggested")), "{moved:?}");
    assert!(tickets(&b.s).is_empty());
}

#[tokio::test]
async fn aliases_another_project_shares_are_not_offered() {
    let b = board(true, json!({ "jira": { "MOBILE": "p-scratch" } }), vec![picks_of(4, &[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    let (_, sent) = b.mock.first();
    let criteria = &sent["questions"]["line1"]["criteria"];
    assert_eq!(criteria["c1"]["aliases"], json!(["Mobile Client"]), "{criteria}");
    assert_eq!(criteria["c4"], json!({ "aliases": ["Scratch Pad"], "tracker": "jira" }), "{criteria}");
    suggested(&got[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    let shared = launch(&b.s, json!(["the mobile one, issue 5"])).await;
    assert_eq!(shared[0]["pending"], true, "a line naming the shared alias goes to the resolver: {shared:?}");
    assert_eq!(b.mock.requests(), 1);

    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    b.s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets"), project("p-twin", "/src/twin")]);
    b.s.h.remotes.set("/src/twin", "git@github.com:other/widgets.git");
    let got = launch(&b.s, json!(["the widgets one, issue 4"])).await;
    assert_eq!(got[0]["pending"], true, "projects no alias tells apart go to the resolver: {got:?}");
    assert_eq!(b.mock.requests(), 0);
}

#[tokio::test]
async fn a_stale_suggestion_launches_nothing() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    suggested(&got[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    b.s.h.remotes.set("/src/mobile", "git@github.com:other/mobile.git");
    let moved = launch(&b.s, confirm(&got[0])).await;
    assert_eq!((&moved[0]["ok"], &moved[0]["resolution"]), (&json!(false), &json!("suggested")), "{moved:?}");
    assert!(moved[0]["error"].as_str().unwrap().contains("no longer takes acme/mobile#380"), "{moved:?}");
    b.s.h.fake.set_projects(vec![project("p-widgets", "/src/widgets")]);
    let gone = launch(&b.s, confirm(&got[0])).await;
    assert_eq!((&gone[0]["ok"], &gone[0]["resolution"]), (&json!(false), &json!("suggested")), "{gone:?}");
    assert!(b.s.h.fake.launched().is_empty());
    assert_eq!(b.s.h.app.wf.launch_suggest_metrics().confirmed, 0);
}

fn changed_while_launching(r: &Value) {
    assert_eq!((&r["ok"], &r["resolution"]), (&json!(false), &json!("ref")), "{r:?}");
    assert!(r["error"].as_str().unwrap().contains("repository or Jira site changed"), "{r:?}");
}

#[tokio::test]
async fn a_repository_repointed_after_confirmation_launches_nothing_and_is_asked_again() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)]), picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    suggested(&got[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    let remotes = b.s.h.remotes.clone();
    b.s.h.remotes.before_lookup("/src/mobile", 2, move || {
        Box::pin(async move { remotes.set("/src/mobile", "git@github.com:other/mobile.git") })
    });
    let moved = launch(&b.s, confirm(&got[0])).await;
    changed_while_launching(&moved[0]);
    assert!(moved[0]["error"].as_str().unwrap().contains("since it was checked"), "{moved:?}");
    assert!(tickets(&b.s).is_empty());
    let again = launch(&b.s, json!([MOBILE])).await;
    suggested(&again[0], MOBILE, "p-mobile", "Mobile Client", "other/mobile#380");
    assert_eq!(b.mock.requests(), 2, "the stale suggestion is not shown again");
}

#[tokio::test]
async fn a_repository_repointed_while_the_launch_waits_to_reserve_launches_nothing() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)]), picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    let remotes = b.s.h.remotes.clone();
    b.s.h.remotes.before_lookup("/src/mobile", 3, move || {
        Box::pin(async move { remotes.set("/src/mobile", "git@github.com:other/mobile.git") })
    });
    let moved = launch(&b.s, confirm(&got[0])).await;
    changed_while_launching(&moved[0]);
    assert!(moved[0]["error"].as_str().unwrap().contains("since it was picked"), "{moved:?}");
    assert!(tickets(&b.s).is_empty());
    let again = launch(&b.s, json!([MOBILE])).await;
    suggested(&again[0], MOBILE, "p-mobile", "Mobile Client", "other/mobile#380");
}

#[tokio::test]
async fn a_jira_site_changed_during_confirmation_launches_nothing() {
    let ops = |site: &str| json!({ "jira": { "OPS": { "project": "p-scratch", "site": site } } });
    let b = board(true, ops("https://jira-a.example"), vec![picks_of(4, &[("line1", "c4", 0.9)])]).await;
    let line = "the scratch pad one, issue 380";
    let got = launch(&b.s, json!([line])).await;
    suggested(&got[0], line, "p-scratch", "Scratch Pad", "OPS-380");
    let config = json!({ "typesafe": b.s.h.config.typesafe, "decisions": { "launch": true },
                         "trackers": ops("https://jira-b.example"), "maxTicketsTotal": 3 });
    let path = b.s.h.dir.path().join("inspan-config.json");
    let wf = b.s.h.app.wf.clone();
    b.s.h.remotes.before_lookup("/src/scratch", 1, move || {
        Box::pin(async move {
            std::fs::write(path, config.to_string()).unwrap();
            wf.reload_config().await.unwrap();
        })
    });
    let moved = launch(&b.s, confirm(&got[0])).await;
    changed_while_launching(&moved[0]);
    assert!(tickets(&b.s).is_empty());
}

#[tokio::test]
async fn a_jira_key_with_no_site_is_never_suggested() {
    let b = board(true, json!({ "jira": { "OPS": "p-scratch" } }), vec![picks_of(4, &[("line1", "c4", 0.9)])]).await;
    let line = "the scratch pad one, issue 380";
    let got = launch(&b.s, json!([line])).await;
    assert_eq!((&got[0]["pending"], &got[0]["resolution"]), (&json!(true), &json!("model")), "{got:?}");
    assert_eq!(scratches(&b.s).len(), 1);
}

#[tokio::test]
async fn a_stale_suggestion_in_a_mixed_batch_keeps_the_batch_on_its_resolver() {
    let lines = [MOBILE, "the login bug"];
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!(lines)).await;
    suggested(&got[0], lines[0], "p-mobile", "Mobile Client", "acme/mobile#380");
    assert_eq!(got[1]["resolve"], "l1", "{got:?}");
    b.s.h.remotes.set("/src/mobile", "git@github.com:other/mobile.git");
    let moved = launch(&b.s, confirm(&got[0])).await;
    assert_eq!(moved[0]["resolution"], "suggested", "{moved:?}");
    let again = launch(&b.s, json!(lines)).await;
    assert_eq!((&again[0]["ok"], &again[0]["resolution"]), (&json!(false), &json!("suggested")), "{again:?}");
    assert!(again[0]["error"].as_str().unwrap().contains("send this line again on its own"), "{again:?}");
    assert!(again[0].get("suggestion").is_none(), "{again:?}");
    assert_eq!(again[1]["resolve"], "l1", "{again:?}");
    assert_eq!((scratches(&b.s).len(), b.mock.requests()), (1, 1));
}

#[tokio::test]
async fn a_confirmed_suggestion_obeys_the_ticket_cap() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    for n in 1..=3 {
        let r = launch(&b.s, json!([format!("acme/widgets#{n}")])).await;
        assert_eq!(r[0]["ok"], true, "{r:?}");
    }
    let got = launch(&b.s, json!([MOBILE])).await;
    let capped = launch(&b.s, confirm(&got[0])).await;
    assert_eq!(capped[0]["atCap"], true, "{capped:?}");
    assert_eq!(tickets(&b.s).len(), 3);
}

#[tokio::test]
async fn a_project_whose_origin_cannot_be_read_is_never_suggested() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let mut listed = projects();
    listed[0]["repositoryIdentity"] = json!({ "locator": { "remoteUrl": "git@github.com:acme/mobile.git" } });
    b.s.h.fake.set_projects(listed);
    b.s.h.remotes.set_unavailable("/src/mobile");
    let got = launch(&b.s, json!([MOBILE])).await;
    assert_eq!((&got[0]["pending"], &got[0]["resolve"]), (&json!(true), &json!("l1")), "{got:?}");
    let (_, sent) = b.mock.first();
    assert_eq!(sent["questions"]["line1"]["criteria"]["c1"]["aliases"], json!(["Mobile Client", "mobile"]), "{sent}");
    let m = b.s.h.app.wf.launch_suggest_metrics();
    assert_eq!((m.calls, m.suggested, m.declined), (1, 0, 1));
    assert_eq!(scratches(&b.s).len(), 1);
}

#[tokio::test]
async fn a_confirmed_jira_suggestion_launches_on_the_site_it_was_checked_against() {
    let ops = json!({ "jira": { "OPS": { "project": "p-scratch", "site": "https://jira-a.example" } } });
    let b = board(true, ops, vec![picks_of(4, &[("line1", "c4", 0.9)])]).await;
    let line = "the scratch pad one, issue 380";
    let got = launch(&b.s, json!([line])).await;
    suggested(&got[0], line, "p-scratch", "Scratch Pad", "OPS-380");
    let done = launch(&b.s, confirm(&got[0])).await;
    assert_eq!((&done[0]["ok"], &done[0]["issue"]), (&json!(true), &json!("OPS-380")), "{done:?}");
    let launched = tickets(&b.s);
    assert_eq!(launched.len(), 1);
    assert!(launched[0].to_string().contains("jira-a.example/browse/OPS-380"), "{launched:?}");
}

#[tokio::test]
async fn overlapping_submissions_of_a_mixed_batch_share_one_split_and_one_resolver() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)]), picks(&[("line1", "c2", 0.9)])]).await;
    let batch = json!([MOBILE, "the login bug"]);
    let (first, second) = tokio::join!(launch(&b.s, batch.clone()), launch(&b.s, batch));
    suggested(&first[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    assert_eq!(second, first, "the overlapping submission gets the same split");
    assert_eq!(b.mock.requests(), 1, "with one question");
    assert_eq!(scratches(&b.s).len(), 1, "and one resolver");
}

#[tokio::test]
async fn overlapping_submissions_of_a_fully_suggested_batch_share_one_answer() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)]), picks(&[("line1", "c2", 0.9)])]).await;
    let (first, second) = tokio::join!(launch(&b.s, json!([MOBILE])), launch(&b.s, json!([MOBILE])));
    suggested(&first[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    assert_eq!(second, first, "the overlapping submission gets the same suggestion");
    assert_eq!(b.mock.requests(), 1, "with one question");
    assert!(scratches(&b.s).is_empty(), "and no resolver");
}

#[tokio::test]
async fn a_rejected_suggestion_is_asked_again_on_resend() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)]), picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    b.s.h.remotes.set("/src/mobile", "git@github.com:acme/mobile-two.git");
    let moved = launch(&b.s, confirm(&got[0])).await;
    assert_eq!(moved[0]["resolution"], "suggested", "{moved:?}");
    let again = launch(&b.s, json!([MOBILE])).await;
    suggested(&again[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile-two#380");
    assert_ne!(again[0]["suggestion"], got[0]["suggestion"], "the resend gets a fresh suggestion");
    assert_eq!(b.mock.requests(), 2);
}

#[tokio::test]
async fn a_resend_after_turning_suggestions_off_goes_to_the_resolver() {
    let b = board(true, json!({}), vec![picks(&[("line1", "c1", 0.9)])]).await;
    let got = launch(&b.s, json!([MOBILE])).await;
    suggested(&got[0], MOBILE, "p-mobile", "Mobile Client", "acme/mobile#380");
    let config = json!({ "typesafe": b.s.h.config.typesafe, "decisions": { "launch": false }, "maxTicketsTotal": 3 });
    std::fs::write(b.s.h.dir.path().join("inspan-config.json"), config.to_string()).unwrap();
    b.s.h.app.wf.reload_config().await.unwrap();
    let again = launch(&b.s, json!([MOBILE])).await;
    assert_eq!((&again[0]["pending"], &again[0]["resolve"]), (&json!(true), &json!("l1")), "{again:?}");
    assert_eq!(b.mock.requests(), 1);
}
