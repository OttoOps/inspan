use crate::common::*;
use crate::flow::{capped, issue};
use inspan::config::Config;
use inspan::fake::{Failure, Gate, Rule};
use serde_json::{Value, json};

const REPO: &str = "acme/widgets";
const FLOW: &str = "flow";

async fn bulk(s: &crate::board::Srv, body: Value) -> (u16, Value) {
    let r = s.post("/api/flow/bulk", body, Some(&s.csrf()), None).await;
    let status = r.status().as_u16();
    (status, r.json().await.unwrap())
}

fn gh_labels(h: &H, number: u64) -> Vec<String> {
    h.github.issue(REPO, number).unwrap()["labels"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap().to_string())
        .collect()
}

fn refs(range: std::ops::RangeInclusive<u64>) -> Vec<String> {
    range.map(|n| format!("{REPO}#{n}")).collect()
}

fn failures(res: &Value) -> Vec<(String, String)> {
    res["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["ok"] == false)
        .map(|r| (r["issue"].as_str().unwrap().to_string(), r["error"].as_str().unwrap_or_default().to_string()))
        .collect()
}

#[tokio::test]
async fn graph_only_issues_expose_the_node_and_opened_date() {
    let h = capped(8, 4, "ask");
    issue(&h, REPO, 1, &[], 1);
    issue(&h, "acme/other", 2, &[], 2);
    issue(&h, "acme/other", 3, &[], 3);
    h.github.set_body(REPO, 1, "## Flow\n- Blocked by: acme/other#3\n");
    let mut first = h.github.issue(REPO, 1).unwrap();
    first["blockers"] = json!([["acme/other", 2]]);
    h.github.set_issue(REPO, first);
    let s = crate::board::start(h).await;
    let view = s.get("/api/flow").await;
    assert_eq!(view["queue"], json!([]));
    let nodes = view["graph"]["nodes"].as_array().unwrap();
    for (repo, number) in [(REPO, 1), ("acme/other", 2), ("acme/other", 3)] {
        let pick = nodes.iter().find(|n| n["repo"] == repo && n["number"] == number).unwrap();
        let source = s.h.github.issue(repo, number).unwrap();
        assert_eq!(pick["node"], source["id"]);
        assert_eq!(pick["createdAt"], source["createdAt"]);
    }
}

#[tokio::test]
async fn bulk_writes_refuse_a_reused_reference_and_continue_with_the_matching_node() {
    for mut body in [
        json!({"action": "addToFlow"}),
        json!({"action": "removeFromFlow"}),
        json!({"action": "setTrack", "track": "beta"}),
        json!({"action": "setPriority", "priority": null}),
        json!({"action": "launch"}),
    ] {
        let h = capped(8, 4, "ask");
        let labels: &[&str] = if body["action"] == "addToFlow" { &[] } else { &[FLOW, "priority: low"] };
        for n in 1..=2 {
            issue(&h, REPO, n, labels, n as u32);
        }
        body["issues"] = json!([
            {"issue": "acme/widgets#1", "node": h.github.issue(REPO, 1).unwrap()["id"]},
            {"issue": "acme/widgets#2", "node": h.github.issue(REPO, 2).unwrap()["id"]},
        ]);
        let mut replacement = h.github.issue(REPO, 1).unwrap();
        replacement["id"] = json!("I_replacement");
        h.github.set_issue(REPO, replacement);
        let s = crate::board::start(h).await;
        let (st, res) = bulk(&s, body.clone()).await;
        assert_eq!(st, 200, "{body}: {res}");
        let failed = failures(&res);
        assert_eq!(failed.len(), 1, "{body}: {res}");
        assert_eq!(failed[0].0, "acme/widgets#1");
        assert!(failed[0].1.contains("another issue"), "{body}: {failed:?}");
        assert_eq!(res["results"][1]["ok"], true, "{body}: {res}");
        assert_eq!(gh_labels(&s.h, 1), labels, "{body}");
        if body["action"] == "launch" {
            let launched = s.h.fake.launched();
            assert_eq!(launched.len(), 1);
            assert!(launched[0]["title"].as_str().unwrap().starts_with("widgets#2: "));
        }
    }
}

#[tokio::test]
async fn bulk_launch_rejects_a_replaced_issue_before_project_routing() {
    let h = capped(8, 4, "ask");
    issue(&h, "acme/tools", 1, &[], 1);
    let s = crate::board::start(h).await;
    let body = json!({"action": "launch", "issues": [{"issue": "acme/tools#1", "node": "I_original"}]});
    let (st, res) = bulk(&s, body).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["results"][0]["ok"], false);
    assert!(res["results"][0]["error"].as_str().unwrap().contains("another issue"), "{res}");
    assert!(s.h.app.wf.cards().unwrap().is_empty());
    assert!(s.h.fake.launched().is_empty());
}

#[tokio::test]
async fn bulk_launch_rechecks_the_node_after_project_routing() {
    for repo in [REPO, "acme/tools"] {
        let h = capped(8, 4, "ask");
        issue(&h, repo, 1, &[], 1);
        let mut replacement = h.github.issue(repo, 1).unwrap();
        let body = json!({"action": "launch", "issues": [{"issue": format!("{repo}#1"), "node": replacement["id"]}]});
        replacement["id"] = json!("I_replacement");
        let gate = Gate::new();
        h.github.fault(Rule::on("issueNode").call(1).gate_after_effect(&gate));
        let s = crate::board::start(h).await;
        let ((st, res), ()) = within("the gated bulk launch", async {
            tokio::join!(bulk(&s, body), async {
                gate.arrived().await;
                s.h.github.set_issue(repo, replacement);
                gate.release();
            })
        })
        .await;
        assert_eq!(st, 200, "{res}");
        assert_eq!(res["results"][0]["ok"], false);
        assert!(res["results"][0]["error"].as_str().unwrap().contains("another issue"), "{res}");
        assert!(s.h.fake.launched().is_empty());
        assert!(s.h.app.wf.cards().unwrap().is_empty());
    }
}

#[tokio::test]
async fn bulk_opt_in_checks_replacements_missing_from_the_open_issues() {
    let h = capped(8, 4, "ask");
    issue(&h, REPO, 1, &[], 1);
    h.github.close_issue(REPO, 1);
    let s = crate::board::start(h).await;
    for action in ["addToFlow", "removeFromFlow"] {
        let body = json!({"action": action, "issues": [{"issue": "acme/widgets#1", "node": "I_original"}]});
        let (st, res) = bulk(&s, body).await;
        assert_eq!(st, 200, "{res}");
        assert_eq!(res["results"][0]["ok"], false);
        assert!(res["results"][0]["error"].as_str().unwrap().contains("another issue"), "{res}");
    }
    assert!(gh_labels(&s.h, 1).is_empty());
}

#[tokio::test]
async fn a_bulk_add_to_flow_of_ten_applies_nine_when_one_fails_and_names_the_failure() {
    let h = capped(8, 4, "ask");
    for n in 1..=10 {
        issue(&h, REPO, n, &[], n as u32);
    }
    h.github.fault(
        Rule::on("addLabelsToLabelable")
            .pr(REPO, 7)
            .fail(Failure::typed("FORBIDDEN", "Resource not accessible by integration")),
    );
    let s = crate::board::start(h).await;

    let (st, res) = bulk(&s, json!({"action": "addToFlow", "issues": refs(1..=10)})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], false, "{res}");
    assert_eq!(res["action"], "addToFlow");
    let results = res["results"].as_array().unwrap();
    assert_eq!(results.len(), 10, "{res}");
    let order: Vec<&str> = results.iter().map(|r| r["issue"].as_str().unwrap()).collect();
    assert_eq!(order, refs(1..=10), "results keep the request order");
    assert_eq!(
        failures(&res),
        [("acme/widgets#7".to_string(), "Resource not accessible by integration".to_string())],
        "{res}"
    );
    assert_eq!(results[6]["status"], "error");
    assert_eq!(results[6]["permission"], true);
    for n in (1..=10).filter(|n| *n != 7) {
        assert!(gh_labels(&s.h, n).contains(&FLOW.to_string()), "#{n} was applied");
        assert_eq!(results[n as usize - 1]["status"], "added", "{res}");
    }
    assert!(!gh_labels(&s.h, 7).contains(&FLOW.to_string()));
    assert!(res["flow"]["graph"].is_object(), "one refresh after the batch: {res}");
}

#[tokio::test]
async fn a_bulk_request_holds_at_most_four_github_writes_in_flight() {
    let h = capped(8, 4, "ask");
    for n in 1..=12 {
        issue(&h, REPO, n, &[], n as u32);
    }
    let gate = Gate::new();
    h.github.fault(Rule::on("addLabelsToLabelable").gate(&gate));
    let s = crate::board::start(h).await;

    let (res, seen) = within("the gated bulk request", async {
        tokio::join!(bulk(&s, json!({"action": "addToFlow", "issues": refs(1..=12)})), async {
            let arrived = tokio::time::timeout(std::time::Duration::from_secs(5), gate.arrivals(4)).await;
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let seen = (arrived.is_ok(), gate.count());
            gate.release();
            seen
        })
    })
    .await;
    assert_eq!(seen, (true, 4), "four writes start and the fifth waits for a slot");
    assert_eq!(res.0, 200, "{}", res.1);
    assert_eq!(res.1["ok"], true, "{}", res.1);
    assert_eq!(gate.count(), 12);
}

#[tokio::test]
async fn bulk_set_track_and_priority_apply_per_issue_and_keep_going_past_a_failure() {
    let h = capped(8, 4, "ask");
    for n in 1..=4 {
        issue(&h, REPO, n, &[FLOW, "priority: low"], n as u32);
    }
    let s = crate::board::start(h).await;

    let (st, res) = bulk(&s, json!({"action": "setTrack", "issues": refs(1..=4), "track": "alpha"})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], true, "{res}");
    for n in 1..=4 {
        assert!(gh_labels(&s.h, n).contains(&"track: alpha".to_string()), "#{n}: {:?}", gh_labels(&s.h, n));
    }

    s.h.github.fault(Rule::on("removeLabelsFromLabelable").pr(REPO, 2).fail(Failure::refused("label removal refused")));
    let (st, res) = bulk(&s, json!({"action": "setPriority", "issues": refs(1..=4), "priority": "high"})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], false, "{res}");
    assert_eq!(failures(&res), [("acme/widgets#2".to_string(), "label removal refused".to_string())], "{res}");
    for n in [1, 3, 4] {
        let labels = gh_labels(&s.h, n);
        assert!(labels.contains(&"priority: high".to_string()) && !labels.contains(&"priority: low".to_string()));
        assert_eq!(res["results"][n as usize - 1]["status"], "updated", "{res}");
    }
    s.h.github.clear_faults();

    let (_, res) = bulk(&s, json!({"action": "setTrack", "issues": refs(1..=2), "track": null})).await;
    assert_eq!(res["ok"], true, "{res}");
    assert!(gh_labels(&s.h, 1).iter().all(|l| !l.starts_with("track:")), "null clears the track");

    let (_, res) = bulk(&s, json!({"action": "removeFromFlow", "issues": refs(1..=3)})).await;
    assert_eq!(res["ok"], true, "{res}");
    for n in 1..=3 {
        assert!(!gh_labels(&s.h, n).contains(&FLOW.to_string()), "#{n}");
    }
    assert!(gh_labels(&s.h, 4).contains(&FLOW.to_string()));
}

async fn within<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(20), f).await.unwrap_or_else(|_| panic!("{what} hung"))
}

#[tokio::test]
async fn a_lane_of_a_hundred_and_fifty_issues_goes_in_one_request() {
    let h = capped(8, 4, "ask");
    for n in 1..=150 {
        issue(&h, REPO, n, &[], (n % 28 + 1) as u32);
    }
    let s = crate::board::start(h).await;
    let (st, res) = bulk(&s, json!({"action": "setPriority", "issues": refs(1..=150), "priority": "medium"})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], true, "{}", res["results"]);
    assert_eq!(res["results"].as_array().unwrap().len(), 150);
    assert!(gh_labels(&s.h, 150).contains(&"priority: medium".to_string()));
}

#[tokio::test]
async fn a_bulk_launch_stops_launching_once_the_ticket_cap_is_full() {
    let h = capped(2, 2, "ask");
    for n in 1..=5 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    let s = crate::board::start(h).await;
    let mut issues = json!(refs(1..=5));
    issues[4] = json!({"issue": "acme/widgets#5", "node": "I_original"});
    let (st, res) = bulk(&s, json!({"action": "launch", "issues": issues})).await;
    assert_eq!(st, 200, "{res}");
    let statuses: Vec<&str> =
        res["results"].as_array().unwrap().iter().map(|r| r["status"].as_str().unwrap()).collect();
    assert_eq!(statuses, ["launched", "launched", "error", "error", "error"], "{res}");
    assert_eq!(res["results"][2]["launch"]["atCap"], true, "the third reaches the launch path: {res}");
    for r in &res["results"].as_array().unwrap()[3..] {
        assert!(r.get("launch").is_none(), "{r}");
    }
    assert!(res["results"][3]["error"].as_str().unwrap().contains("maxTicketsTotal cap"), "{res}");
    assert!(res["results"][4]["error"].as_str().unwrap().contains("another issue"), "{res}");
    assert_eq!(s.h.fake.launched().len(), 2);
}

#[tokio::test]
async fn a_ticket_that_joins_mid_batch_holds_its_issue_out_of_the_toggle() {
    let h = capped(8, 4, "ask");
    for n in 1..=6 {
        issue(&h, REPO, n, &[], n as u32);
    }
    h.github.add_repo("acme/other");
    issue(&h, "acme/other", 9, &[], 9);
    let gate = Gate::new();
    h.github.fault(Rule::on("addLabelsToLabelable").gate(&gate));
    let s = crate::board::start(h).await;

    let mut issues = refs(1..=6);
    issues.push("acme/other#9".into());
    let (res, ()) = within("the gated bulk request", async {
        tokio::join!(bulk(&s, json!({"action": "addToFlow", "issues": issues})), async {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(5), gate.arrivals(4)).await;
            s.h.fake.put(inspan::fake::thread("t-6", "running", T0));
            s.h.wf("t-6", "join", json!({"parent": inspan::board::BOARD, "label": "widgets#6", "role": "ticket", "issue": "acme/widgets#6"}))
                .await;
            gate.release();
        })
    })
    .await;
    assert_eq!(res.0, 200, "{}", res.1);
    let r = &res.1["results"];
    assert_eq!(r[4]["status"], "added", "{r}");
    assert_eq!(
        (r[5]["status"].clone(), r[5]["error"].clone()),
        (json!("refused"), json!("A ticket is running for this issue")),
        "{r}"
    );
    assert!(!gh_labels(&s.h, 6).contains(&FLOW.to_string()));
    assert_eq!(
        (r[6]["status"].clone(), r[6]["error"].clone()),
        (json!("refused"), json!("The flow does not cover this repository")),
        "{r}"
    );
}

#[tokio::test]
async fn a_bad_issue_ref_fails_alone() {
    let h = capped(8, 4, "ask");
    issue(&h, REPO, 1, &[], 1);
    let s = crate::board::start(h).await;
    let (st, res) = bulk(&s, json!({"action": "addToFlow", "issues": ["not an issue", "acme/widgets#1"]})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["results"][0]["ok"], false, "{res}");
    assert_eq!(res["results"][0]["status"], "invalid", "{res}");
    assert!(res["results"][0]["error"].as_str().unwrap().contains("is not a GitHub issue"), "{res}");
    assert_eq!(res["results"][1]["status"], "added", "{res}");
}

#[tokio::test]
async fn bulk_launch_launches_each_issue_and_reports_the_one_refused() {
    let h = capped(8, 4, "ask");
    for n in 1..=3 {
        issue(&h, REPO, n, &[FLOW], n as u32);
    }
    h.fake.put(inspan::fake::thread("t-2", "running", T0));
    h.wf("t-2", "join", json!({"parent": inspan::board::BOARD, "label": "widgets#2", "role": "ticket"})).await;
    let s = crate::board::start(h).await;

    let (st, res) = bulk(&s, json!({"action": "launch", "issues": refs(1..=3)})).await;
    assert_eq!(st, 200, "{res}");
    assert_eq!(res["ok"], false, "{res}");
    let failed = failures(&res);
    assert_eq!(failed.len(), 1, "{res}");
    assert_eq!(failed[0].0, "acme/widgets#2");
    assert!(!failed[0].1.is_empty(), "{res}");
    assert_eq!(res["results"][0]["status"], "launched", "{res}");
    assert_eq!(res["results"][2]["status"], "launched", "{res}");
    let launched: Vec<String> = s.h.fake.launched().iter().map(|l| l["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(launched.len(), 2, "{launched:?}");
    assert!(launched[0].starts_with("widgets#1: ") && launched[1].starts_with("widgets#3: "), "{launched:?}");
    assert_eq!(res["results"][0]["launch"]["label"], "widgets#1", "{res}");
}

#[tokio::test]
async fn the_bulk_route_validates_the_request_before_touching_github() {
    let h = capped(8, 4, "ask");
    issue(&h, REPO, 1, &[], 1);
    let s = crate::board::start(h).await;

    let no_csrf = s.post("/api/flow/bulk", json!({"action": "addToFlow", "issues": refs(1..=1)}), None, None).await;
    assert_eq!(no_csrf.status(), 403);

    for (body, why) in [
        (json!({"action": "addToFlow", "issues": []}), "no issues given"),
        (
            json!({"action": "addToFlow", "issues": ["acme/widgets#1", "https://github.com/acme/widgets/issues/1"]}),
            "listed twice",
        ),
        (json!({"action": "setPriority", "issues": ["acme/widgets#1"], "priority": "urgent"}), "priority"),
        (json!({"action": "setTrack", "issues": ["acme/widgets#1"]}), "missing field `track`"),
        (json!({"action": "setPriority", "issues": ["acme/widgets#1"]}), "missing field `priority`"),
        (json!({"action": "addToFlow", "issues": ["acme/widgets#1"], "on": true}), "unknown field"),
        (json!({"action": "close", "issues": ["acme/widgets#1"]}), "unknown variant"),
        (json!({"issues": ["acme/widgets#1"]}), "missing field `action`"),
    ] {
        let (st, res) = bulk(&s, body.clone()).await;
        assert_eq!(st, 400, "{body}: {res}");
        assert!(res["error"].as_str().unwrap().contains(why), "{body}: {res}");
    }
    assert!(
        s.h.github.operations().iter().all(|o| o != "addLabelsToLabelable" && o != "removeLabelsFromLabelable"),
        "a rejected request writes nothing"
    );
}

#[tokio::test]
async fn bulk_flow_membership_needs_an_opt_in_label() {
    let cfg = Config::from_value(json!({"flow": {"repos": [REPO], "optIn": {"milestone": "v1"}, "maxTickets": 2}}));
    let h = H::build(Vec::new(), cfg.unwrap());
    h.github.add_repo(REPO);
    issue(&h, REPO, 1, &[], 1);
    let s = crate::board::start(h).await;
    let (st, res) = bulk(&s, json!({"action": "removeFromFlow", "issues": ["acme/widgets#1"]})).await;
    assert_eq!(st, 400, "{res}");
    assert!(res["error"].as_str().unwrap().contains("flow.optIn.label is not set"), "{res}");
}
