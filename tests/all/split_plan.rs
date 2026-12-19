use std::sync::Arc;

use inspan::config::Config;
use inspan::fake::{FakeUsage, project, provider, thread};
use serde_json::{Value, json};

use crate::board::{Srv, install_skills, join_board, start};
use crate::common::*;

const ONE_OFF: &str = "one-off request (this launch only)";
const ASK: &str = "**ACTION NEEDED:** reply \"approve\" to approve this PR split, or reply with changes";

fn home(h: &H) -> std::path::PathBuf {
    h.dir.path().join("home")
}

async fn board(cfg: Value, providers: Vec<Value>, workflow: Value, repo_cfg: Value) -> Srv {
    let s = start(H::build(Vec::new(), Config::from_value(cfg).unwrap())).await;
    let repo = s.h.dir.path().join("widgets");
    std::fs::create_dir_all(&repo).unwrap();
    s.h.fake.set_projects(vec![project("p", &repo.to_string_lossy())]);
    s.h.remotes.set(&repo.to_string_lossy(), "git@github.com:acme/widgets.git");
    s.h.fake.set_providers(providers);
    install_skills(&home(&s.h), env!("CARGO_PKG_VERSION"));
    let user = inspan::platform::config_dir_under(&home(&s.h), None).join("workflow.json");
    std::fs::create_dir_all(user.parent().unwrap()).unwrap();
    std::fs::write(user, workflow.to_string()).unwrap();
    std::fs::write(repo.join(".inspan.json"), repo_cfg.to_string()).unwrap();
    s
}

async fn ticket_on(s: &Srv, id: &str, label: &str, instance: &str, model: &str, effort: &str) {
    let mut t = thread(id, "running", T0);
    t["projectId"] = json!("p");
    t["providerInstanceId"] = json!(instance);
    t["model"] = json!(model);
    t["modelOptions"] = json!([{"id": "effort", "value": effort}]);
    s.h.fake.put(t);
    join_board(&s.h, id, label).await;
}

fn settings(tracker: &str) -> Value {
    json!({
        "tracker": {"value": tracker, "inferred": true},
        "mergeMethod": "rebase",
        "checks": "cargo test --locked",
        "commits": "Conventional Commits, DCO signoff, Github-Issue trailer",
    })
}

fn one_pr(title: &str) -> Value {
    json!({"title": title, "branch": "feat/12-one", "scope": "Add the thing.", "acceptance": "The thing works."})
}

async fn split(s: &Srv, thread: &str, args: Value) -> Value {
    let code = format!("async () => wf.split({args})");
    let mut out = result(&s.h.exec_as(thread, &code).await);
    assert_eq!(out.as_object().unwrap().keys().collect::<Vec<_>>(), ["id", "markdown", "profiles"], "{out}");
    out["plan"] = s.get(&format!("/api/plans/{}", out["id"].as_str().unwrap())).await;
    out
}

async fn split_err(s: &Srv, thread: &str, args: Value) -> String {
    let code = format!("async () => wf.split({args})");
    err_text(&s.h.exec_as(thread, &code).await).to_string()
}

async fn send_split(s: &Srv, thread: &str, plan: &str) -> Value {
    let args = json!({"kind": "gate", "gate": "split", "body": ASK, "options": ["approve"], "plan": plan});
    result(&s.h.exec_as(thread, &format!("async () => wf.send({args})")).await)
}

async fn refused(s: &Srv, code: String) -> String {
    err_text(&s.h.exec_as("t:pool", &code).await).to_string()
}

fn card_with_plan<'a>(state: &'a Value, plan: &str) -> &'a Value {
    state["cards"].as_array().unwrap().iter().find(|c| c["plan"]["id"] == plan).unwrap_or_else(|| panic!("{state}"))
}

fn labels(plan: &Value) -> Vec<&str> {
    plan["settings"].as_array().unwrap().iter().map(|s| s["label"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_one_pr_one_off_worker_beats_different_defaults_and_the_card_keeps_its_plan() {
    let spec = |model: &str| json!({"provider": "first", "model": model});
    let s = board(
        json!({}),
        vec![
            provider("first", "claudeAgent", &["saved", "repo", "profile", "special"]),
            provider("second", "claudeAgent", &["special"]),
        ],
        json!({"models": {"ticket": spec("saved"), "worker": spec("saved"), "reviewer": spec("saved")}}),
        json!({"models": {"ticket": spec("repo"), "worker": spec("repo")}}),
    )
    .await;
    let choice = json!({"mode": "model", "provider": "second", "model": "special", "effort": "high"});
    let r = s
        .post(
            "/api/launch",
            json!({"issues": ["acme/widgets#12"], "modelOverrides": {"worker": choice}}),
            Some(&s.csrf()),
            None,
        )
        .await;
    let launched = r.json::<Value>().await.unwrap()["results"][0].take();
    assert_eq!(launched["ok"], true, "{launched}");
    let ticket = launched["thread"].as_str().unwrap().to_string();
    join_board(&s.h, &ticket, launched["label"].as_str().unwrap()).await;

    let out = split(
        &s,
        &ticket,
        json!({
            "prs": [one_pr("feat: one")],
            "settings": settings("github-issues"),
            "approval": ["posts the split as a comment on acme/widgets#12"],
        }),
    )
    .await;
    let id = out["id"].as_str().unwrap().to_string();
    let plan = &out["plan"];
    let worker = &plan["prs"][0]["worker"];
    assert_eq!(worker["state"], "planned", "{plan}");
    assert_eq!((worker["model"].as_str(), worker["effort"].as_str()), (Some("special"), Some("high")));
    assert_eq!(worker["instance"], "second");
    assert_eq!(worker["source"], ONE_OFF);
    assert!(
        worker["detail"].as_str().unwrap().contains("replaces repo from the repo setting (.inspan.json)"),
        "{worker}"
    );
    assert_eq!(plan["worker"], *worker);
    let lead = &plan["lead"];
    assert_eq!((lead["state"].as_str(), lead["model"].as_str()), (Some("running"), Some("repo")), "{lead}");
    assert_eq!(lead["source"], "repo setting (.inspan.json)");
    assert_eq!(lead["fallback"], Value::Null);
    assert_eq!(plan["prs"][0]["reviewer"]["model"], "saved");
    assert_eq!(plan["prs"][0]["reviewer"]["source"], "user setting");
    assert_eq!(
        labels(plan),
        ["Tracker", "Merge method", "Delivery and gates", "Checks", "Passes", "Review", "Commits"]
    );
    assert_eq!(plan["settings"][0]["how"], "inferred");
    assert_eq!(plan["settings"][1]["how"], "explicit");
    assert_eq!(plan["approval"].as_array().unwrap().last().unwrap(), "starts PR 1 of 1: feat: one");
    let md = out["markdown"].as_str().unwrap();
    assert!(md.starts_with(&format!("**Split plan {id}** for widgets#12: 1 PR, in merge order")), "{md}");
    assert!(md.contains("1. **feat: one**\n   - **Branch:** `feat/12-one`"), "{md}");
    assert!(md.contains("- **Worker (planned):** special, effort high on `second`"), "{md}");
    assert!(md.contains(&format!("selected by {ONE_OFF}")), "{md}");
    assert!(md.contains("- **Tracker:** github-issues (inferred)"), "{md}");

    let sent = send_split(&s, &ticket, &id).await;
    assert_eq!(sent["delivery"], "board", "{sent}");
    let state = s.get("/api/state").await;
    let card = card_with_plan(&state, &id);
    assert_eq!(card["text"], "reply \"approve\" to approve this PR split, or reply with changes");
    assert_eq!(card["plan"]["prs"][0]["worker"]["source"], ONE_OFF);
    let tree_ticket = state["tree"].as_array().unwrap().iter().find(|t| t["thread"] == ticket.as_str()).unwrap();
    assert_eq!(tree_ticket["plan"]["id"], id.as_str());
    assert_eq!(tree_ticket["plan"]["prs"], 1);

    s.h.wf(&ticket, "send", json!({"kind": "note", "body": "reading the code while you decide"})).await;
    s.h.fake.set_items(&ticket, vec![json!({"type": "assistant_message", "position": 9, "text": "Something newer."})]);
    let later = s.get("/api/state").await;
    assert_eq!(card_with_plan(&later, &id)["plan"], card["plan"]);
    let stored = s.get(&format!("/api/plans/{id}")).await;
    assert_eq!(stored, card["plan"]);
    let path = format!("/api/cards/{}/answer", card["id"].as_str().unwrap());
    let r = s.post(&path, json!({"text": "approve", "token": card["token"]}), Some(&s.csrf()), None).await;
    assert_eq!(r.status(), 200);
    let reply = s.h.fake.sent().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(reply.contains(&format!("(its card shows **Split plan {id}**)")), "{reply}");
}

#[tokio::test]
async fn a_multi_pr_split_resolves_each_profile_and_marks_what_differs() {
    let s = board(
        json!({"pools": {"team": {"driver": "claudeAgent", "model": "special", "effort": "high",
            "members": [{"instanceId": "second"}]}}}),
        vec![provider("first", "claudeAgent", &["saved", "profile"]), provider("second", "claudeAgent", &["special"])],
        json!({
            "models": {
                "worker": {"provider": "first", "model": "saved", "effort": "high"},
                "reviewer": {"provider": "second", "model": "special"},
            },
            "profiles": {
                "docs": {"models": {"worker": {"provider": "first", "model": "profile", "effort": "medium"}},
                         "review": {"args": "rounds=2"}},
                "security": {"models": {"reviewer": {"pool": "team"}}},
            },
            "routes": [{"paths": ["docs/**"], "profile": "docs"}],
        }),
        json!({"delivery": {"steps": [
            {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
            {"id": "docs", "skill": "publish", "gate": "chain", "scope": "pr", "paths": ["docs/**"]},
        ]}}),
    )
    .await;
    ticket_on(&s, "t:multi", "widgets#20", "first", "saved", "high").await;
    let pr = |n: u32, extra: Value| {
        let mut p = json!({"title": format!("feat: part {n}"), "branch": format!("feat/20-part-{n}"),
            "scope": format!("Part {n}."), "acceptance": format!("Part {n} passes.")});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    let out = split(
        &s,
        "t:multi",
        json!({
            "prs": [
                pr(1, json!({"profile": "security", "subIssue": "acme/widgets#21"})),
                pr(2, json!({"profile": "docs", "dependsOn": ["PR 1"], "passes": ["content-audit"]})),
                pr(3, json!({"files": ["docs/guide.md"]})),
                pr(4, json!({"profile": "nope"})),
            ],
            "settings": settings("github-issues"),
            "approval": ["assigns acme/widgets#20 to you"],
        }),
    )
    .await;
    let plan = &out["plan"];
    let prs = plan["prs"].as_array().unwrap();
    assert_eq!(prs.iter().map(|p| p["n"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2, 3, 4]);
    assert_eq!(prs[0]["reviewer"]["pool"], "team", "{}", prs[0]);
    assert_eq!(prs[0]["reviewer"]["model"], "special");
    assert_eq!(prs[0]["reviewer"]["source"], "profile security (named for this PR)");
    assert!(prs[0]["reviewer"]["detail"].as_str().unwrap().contains("when the PR's worker runs its review"));
    assert!(prs[0]["reviewer"]["warning"].as_str().unwrap().contains("independent"), "{}", prs[0]);
    assert_eq!(prs[0]["subIssue"], "acme/widgets#21");
    assert_eq!(
        (prs[1]["worker"]["model"].as_str(), prs[1]["worker"]["effort"].as_str()),
        (Some("profile"), Some("medium"))
    );
    assert_eq!(prs[1]["worker"]["source"], "profile docs (named for this PR)");
    assert_eq!(prs[1]["review"], "review-loop, args `rounds=2`", "{}", prs[1]);
    assert_eq!(prs[1]["dependsOn"], json!(["PR 1"]));
    assert_eq!(prs[2]["profile"]["name"], "docs");
    assert_eq!(prs[2]["profile"]["source"], "route: docs/guide.md");
    assert_eq!(prs[2]["worker"]["model"], "profile");
    assert_eq!(prs[3]["profile"], Value::Null);
    assert_eq!(prs[3]["worker"]["model"], "saved");
    assert!(
        prs[3]["worker"]["fallback"]
            .as_str()
            .unwrap()
            .contains("profile \"nope\" is not configured, so PR 4 uses the base slots")
    );
    for p in prs {
        assert_eq!(p["differs"], json!(["worker", "reviewer", "review"]), "{p}");
    }
    assert_eq!(plan["worker"], Value::Null);
    assert_eq!(plan["reviewer"], Value::Null);
    assert_eq!(plan["warnings"].as_array().unwrap().len(), 1);
    let lead = &plan["lead"];
    assert_eq!(
        (lead["model"].as_str(), lead["effort"].as_str(), lead["instance"].as_str()),
        (Some("saved"), Some("high"), Some("first"))
    );
    assert_eq!(out["profiles"], json!(["security", "docs", "docs", null]));
    let setting = |label: &str| {
        plan["settings"].as_array().unwrap().iter().find(|x| x["label"] == label).unwrap()["value"].as_str().unwrap()
    };
    assert!(setting("Passes").ends_with("; PR 2 also runs content-audit"), "{}", plan["settings"]);
    let review = setting("Review");
    assert!(
        review.starts_with("differs by PR: PR 1: review-loop (default); PR 2: review-loop, args `rounds=2`"),
        "{review}"
    );
    let delivery = setting("Delivery and gates");
    assert!(
        delivery.starts_with("merge (pr scope, gate always) -> docs via publish (pr scope, gate chain, "),
        "{delivery}"
    );
    assert!(
        delivery.contains("only for docs/**: PR 3; PR 1, PR 2, PR 4 list no files, so it is decided when they deliver"),
        "{delivery}"
    );
    let md = out["markdown"].as_str().unwrap();
    assert!(md.contains("2. **feat: part 2**"), "{md}");
    assert!(md.contains("   - **Worker (planned):** profile, effort medium on `first` · selected by profile docs (named for this PR)"), "{md}");
    assert!(md.contains("- **Worker:** differs by PR, listed under each PR"), "{md}");
    assert!(md.contains("   - **Depends on:** PR 1"), "{md}");
}

#[tokio::test]
async fn a_launch_report_names_the_reserve_skip_and_any_difference_from_the_plan() {
    let s = board(
        json!({"pools": {"opus": {"driver": "claudeAgent", "model": "special", "effort": "high",
            "members": [{"instanceId": "second", "reserve": 30}, {"instanceId": "third"}]}}}),
        vec![
            provider("first", "claudeAgent", &["saved"]),
            provider("second", "claudeAgent", &["special"]),
            provider("third", "claudeAgent", &["special"]),
        ],
        json!({"models": {"worker": {"pool": "opus"}, "reviewer": {"model": "saved"}}}),
        json!({}),
    )
    .await;
    let usage = Arc::new(FakeUsage::default());
    s.h.app.wf.set_usage_source(Some(usage.clone()));
    usage.set("second", 20.0, None);
    ticket_on(&s, "t:pool", "widgets#30", "first", "saved", "high").await;
    let out = split(
        &s,
        "t:pool",
        json!({
            "prs": [one_pr("feat: pooled")], "settings": settings("github-issues"), "approval": ["starts the work"],
        }),
    )
    .await;
    let id = out["id"].as_str().unwrap().to_string();
    let worker = &out["plan"]["prs"][0]["worker"];
    assert_eq!((worker["pool"].as_str(), worker["model"].as_str()), (Some("opus"), Some("special")), "{worker}");
    assert_eq!(worker["instance"], Value::Null);
    assert!(
        worker["detail"]
            .as_str()
            .unwrap()
            .contains("inspan picks the account from pool `opus` when the PR's worker launches")
    );
    assert!(s.h.app.store.picks("opus", 10).unwrap().is_empty(), "the plan must not pick an account early");
    let reviewer = &out["plan"]["prs"][0]["reviewer"];
    assert_eq!((reviewer["model"].as_str(), reviewer["instance"].as_str()), (Some("saved"), None), "{reviewer}");
    assert!(
        reviewer["detail"]
            .as_str()
            .unwrap()
            .ends_with("its account is chosen from the PR's worker when its review starts"),
        "{reviewer}"
    );

    let code = format!(
        r#"async () => {{
        const p = await wf.pick({{ pool: "opus" }});
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#30 PR 1/1", part: "1/1", plan: "{id}" }});
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "w", message: brief, modelSelection: p.modelSelection, workspaceStrategy: {{ type: "worktree", branch: "feat/12-one" }} }});
        await wf.picked({{ pick: p.pick, thread: r.threadId }});
        return wf.split.launched({{ plan: "{id}", pr: 1, thread: r.threadId, pick: p.pick }});
    }}"#
    );
    let report = result(&s.h.exec_as("t:pool", &code).await);
    assert_eq!(
        report.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["differences", "asPlanned", "verified", "line"]
    );
    assert_eq!(report["differences"], json!([]));
    assert_eq!(report["asPlanned"], true);
    assert_eq!(report["verified"], false);
    let first = s.get(&format!("/api/plans/{id}")).await["launches"][0].take();
    assert_eq!(first["instance"], "third", "{first}");
    assert_eq!((first["model"].as_str(), first["effort"].as_str()), (Some("special"), Some("high")));
    assert_eq!(first["pool"], "opus");
    assert_eq!(first["skipped"], json!(["`second`: held at its 30% reserve with 20% left"]));
    let line = report["line"].as_str().unwrap();
    assert!(
        line.starts_with("**PR 1 worker launched:** special, effort high on `third`, picked from pool `opus`"),
        "{line}"
    );
    assert!(line.contains("skipped `second`: held at its 30% reserve with 20% left. As planned."), "{line}");
    assert!(
        line.contains("unverified: T3 has not reported the model its launch run `run:launch:1:1` executed"),
        "{line}"
    );
    let pick = s.h.app.store.pick_by_thread(first["thread"].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(pick.effort, Some(Some("high".to_string())));

    let code = format!(
        r#"async () => {{
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#30 PR 1/1 again", part: "1/1", plan: "{id}" }});
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "w2", message: brief, modelSelection: {{ instanceId: "first", model: "saved" }}, workspaceStrategy: {{ type: "worktree", branch: "feat/12-one" }} }});
        return wf.split.launched({{ plan: "{id}", pr: 1, thread: r.threadId }});
    }}"#
    );
    let off = result(&s.h.exec_as("t:pool", &code).await);
    assert_eq!(off["asPlanned"], false, "{off}");
    assert_eq!(
        off["differences"],
        json!([
            "planned pool `opus`, but no pool pick was reported for this launch",
            "runs saved, planned special",
            "T3 did not report the thread's effort; planned high"
        ])
    );
    assert!(off["line"].as_str().unwrap().contains("**Differs from the plan:**"));
    let stored = s.get(&format!("/api/plans/{id}")).await;
    assert_eq!(stored["launches"].as_array().unwrap().len(), 2, "{stored}");
    let w2 = stored["launches"][1]["thread"].as_str().unwrap().to_string();
    let reported = stored["launches"][1]["at"].clone();
    s.h.clock.advance_minutes(1);
    let same = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{w2}\" }})");
    result(&s.h.exec_as("t:pool", &same).await);
    let stored = s.get(&format!("/api/plans/{id}")).await;
    assert_eq!(stored["launches"][1]["at"], reported, "an identical retry keeps when the reading was first reported");
    let state = s.get("/api/state").await;
    let t = state["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "t:pool").unwrap();
    assert_eq!(t["plan"]["launches"], 2);
    assert_eq!(t["plan"]["rev"], 3);

    let mut fixed = s.h.fake.thread(&w2).unwrap();
    fixed["model"] = json!("special");
    fixed["modelOptions"] = json!([{"id": "effort", "value": "high"}]);
    s.h.fake.put(fixed);
    let again = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{w2}\" }})");
    let again = result(&s.h.exec_as("t:pool", &again).await);
    assert_eq!(again["differences"], json!(["planned pool `opus`, but no pool pick was reported for this launch"]));
    let stored = s.get(&format!("/api/plans/{id}")).await;
    assert_eq!(stored["launches"].as_array().unwrap().len(), 2, "{stored}");
    let notes = stored["launches"][1]["notes"].to_string();
    let first_local = stored["launches"][0]["atLocal"].as_str().unwrap();
    assert!(notes.contains(&format!("first reported at {first_local} as saved on `first`")), "{notes}");
    let retry = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{w2}\" }})");
    result(&s.h.exec_as("t:pool", &retry).await);
    let stored = s.get(&format!("/api/plans/{id}")).await;
    assert_eq!(stored["launches"][1]["notes"].to_string(), notes, "a retry keeps the first reading");
    let state = s.get("/api/state").await;
    let t = state["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "t:pool").unwrap();
    assert_eq!(t["plan"]["rev"], 5);

    let stray = refused(
        &s,
        format!(
            r#"async () => {{
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "stray", message: "go" }});
        return wf.split.launched({{ plan: "{id}", pr: 1, thread: r.threadId }});
    }}"#
        ),
    )
    .await;
    assert!(stray.contains("has no link to this ticket yet"), "{stray}");
    ticket_on(&s, "t:other", "widgets#31", "first", "saved", "high").await;
    let code = r#"async () => {
        const { brief } = await wf.openChild({ role: "worker", label: "widgets#31 PR 1/1" });
        return (await t3.call("t3_thread_launch", { projectId: "p", title: "o", message: brief, modelSelection: { instanceId: "first", model: "saved" } })).threadId;
    }"#;
    let theirs = result(&s.h.exec_as("t:other", code).await);
    let borrowed = format!(
        "async () => wf.openChild({{ role: \"worker\", label: \"widgets#31 PR 1/1 b\", part: \"1/1\", plan: \"{id}\" }})"
    );
    let borrowed = err_text(&s.h.exec_as("t:other", &borrowed).await).to_string();
    assert!(borrowed.contains("belongs to another ticket"), "{borrowed}");
    let theirs = theirs.as_str().unwrap();
    let other =
        refused(&s, format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{theirs}\" }})")).await;
    assert!(other.contains("is not a worker this ticket launched"), "{other}");
    let unbound = refused(
        &s,
        format!(
            r#"async () => {{
        const p = await wf.pick({{ pool: "opus" }});
        return wf.split.launched({{ plan: "{id}", pr: 1, thread: "{w2}", pick: p.pick }});
    }}"#
        ),
    )
    .await;
    assert!(unbound.contains("report it with wf.picked first"), "{unbound}");
    let code = format!(
        r#"async () => {{
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#30 PR 1/1 elsewhere", part: "1/1", plan: "{id}" }});
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "e", message: brief, modelSelection: {{ instanceId: "third", model: "special", options: [{{ id: "effort", value: "high" }}] }}, workspaceStrategy: {{ type: "worktree", branch: "feat/12-one-docs" }} }});
        return {{ thread: r.threadId, report: await wf.split.launched({{ plan: "{id}", pr: 1, thread: r.threadId }}) }};
    }}"#
    );
    let elsewhere = result(&s.h.exec_as("t:pool", &code).await);
    let w3 = elsewhere["thread"].as_str().unwrap().to_string();
    assert_eq!(
        elsewhere["report"]["differences"],
        json!([
            "planned pool `opus`, but no pool pick was reported for this launch",
            "works on branch feat/12-one-docs, planned feat/12-one"
        ])
    );
    let run = |id: &str, executed: Option<&str>, on: &str| {
        json!({"runId": id, "ordinal": 1, "status": "running", "providerInstanceId": on,
               "model": "special", "executedModel": executed, "requestedAt": T0})
    };
    let report = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{w3}\" }})");
    let mut th = s.h.fake.thread(&w3).unwrap();
    th["latestRunId"] = json!("run:e:2");
    s.h.fake.put(th);
    let first_run = format!("run:{w3}:1");
    s.h.fake.set_runs(&w3, vec![run(&first_run, None, "third"), run("run:e:2", Some("special"), "third")]);
    let later = result(&s.h.exec_as("t:pool", &report).await);
    assert_eq!(later["verified"], false, "a later run does not verify the launch's own run: {later}");
    s.h.fake.set_runs(&w3, vec![run("run:e:2", Some("special"), "third")]);
    let gone = result(&s.h.exec_as("t:pool", &report).await);
    assert_eq!(gone["verified"], false, "{gone}");
    assert!(gone["line"].as_str().unwrap().contains(&format!("its launch run `{first_run}`")), "{gone}");
    s.h.fake.set_runs(&w3, vec![run(&first_run, Some("special-20261201"), "third")]);
    let dated = result(&s.h.exec_as("t:pool", &report).await);
    assert_eq!(dated["verified"], true, "{dated}");
    assert_eq!(dated["differences"].as_array().unwrap().len(), 2, "{dated}");
    assert!(!dated["line"].as_str().unwrap().contains("unverified"), "{dated}");
    assert!(dated["line"].as_str().unwrap().contains("effort as configured"), "{dated}");
    s.h.fake.set_runs(&w3, vec![run(&first_run, Some("other-model"), "second")]);
    let swapped = result(&s.h.exec_as("t:pool", &report).await);
    let diff = swapped["differences"].to_string();
    assert!(diff.contains("configured for special, but T3 reports its run executed other-model"), "{swapped}");
    assert!(diff.contains("configured on `third`, but its run ran on `second`"), "{swapped}");
    let partless = refused(
        &s,
        format!(
            r#"async () => {{
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#30 fix" }});
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "f", message: brief, modelSelection: {{ instanceId: "third", model: "special" }} }});
        return wf.split.launched({{ plan: "{id}", pr: 1, thread: r.threadId }});
    }}"#
        ),
    )
    .await;
    assert!(
        partless.contains(&format!("was not launched for plan {id}; pass plan: \"{id}\" and part: \"1/1\"")),
        "{partless}"
    );
    let unparted = format!("async () => wf.openChild({{ role: \"worker\", label: \"widgets#30 x\", plan: \"{id}\" }})");
    let unparted = err_text(&s.h.exec_as("t:pool", &unparted).await).to_string();
    assert!(unparted.contains("has 1 PRs, so part must be n/1"), "{unparted}");
    s.h.clock.advance_minutes(1);
    let later = split(
        &s,
        "t:pool",
        json!({"prs": [one_pr("feat: pooled")], "settings": settings("github-issues"), "approval": ["starts the work"]}),
    )
    .await;
    let later = later["id"].as_str().unwrap();
    let earlier =
        refused(&s, format!("async () => wf.split.launched({{ plan: \"{later}\", pr: 1, thread: \"{w2}\" }})")).await;
    assert!(earlier.contains(&format!("was not launched for plan {later}")), "{earlier}");
    let mut quiet = thread("w:quiet", "running", T0);
    quiet["projectId"] = json!("p");
    s.h.fake.put(quiet);
    let code = format!(
        r#"async () => {{
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#30 PR 1/1 quiet", part: "1/1", plan: "{id}" }});
        return brief;
    }}"#
    );
    let brief = result(&s.h.exec_as("t:pool", &code).await);
    let target = inspan::wf::join_target(brief.as_str().unwrap()).unwrap();
    s.h.app.wf.note_launch(&target.0, &target.1, &json!({"threadId": "w:quiet"})).await.unwrap();
    let unread =
        refused(&s, format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"w:quiet\" }})")).await;
    assert!(unread.contains("does not report thread w:quiet's model yet"), "{unread}");
    assert_eq!(s.get(&format!("/api/plans/{id}")).await["launches"].as_array().unwrap().len(), 3);
    let code = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 2, thread: \"x\" }})");
    let wrong = err_text(&s.h.exec_as("t:pool", &code).await).to_string();
    assert!(wrong.contains("has PRs 1 to 1, not 2"), "{wrong}");
}

#[tokio::test]
async fn the_plan_names_each_providers_running_lead_and_a_deferred_reviewer() {
    let s = board(
        json!({"pools": {"mix": {"mixed": true, "members": [
            {"instanceId": "claude", "model": "claude-opus-5-5", "effort": "high"},
            {"instanceId": "codex", "model": "gpt-6.2-sol", "effort": "high"},
        ]}}}),
        vec![
            provider("claude", "claudeAgent", &["claude-opus-5-5"]),
            provider("codex", "codex", &["gpt-6.2-sol"]),
        ],
        json!({"profiles": {"mixed": {"models": {
            "worker": {"pool": "mix"},
            "reviewer": [{"provider": "claude", "model": "claude-opus-5-5"}, {"provider": "codex", "model": "gpt-6.2-sol"}],
        }}}}),
        json!({}),
    )
    .await;
    ticket_on(&s, "t:claude", "widgets#40", "claude", "claude-opus-5-5", "high").await;
    ticket_on(&s, "t:codex", "PROJ-7", "codex", "gpt-6.2-sol", "xhigh").await;
    let mut plans = Vec::new();
    for (t, tracker) in [("t:claude", "github-issues"), ("t:codex", "jira")] {
        let out = split(
            &s,
            t,
            json!({
                "prs": [one_pr("feat: plain"), {"title": "feat: mixed", "branch": "feat/x-mixed", "scope": "Mixed.",
                    "acceptance": "Mixed works.", "profile": "mixed"}],
                "settings": settings(tracker), "approval": ["starts the work"],
            }),
        )
        .await;
        plans.push(out);
    }
    let (claude, codex) = (&plans[0]["plan"], &plans[1]["plan"]);
    assert_eq!(
        (claude["lead"]["model"].as_str(), claude["lead"]["instance"].as_str()),
        (Some("claude-opus-5-5"), Some("claude"))
    );
    assert_eq!(
        (codex["lead"]["model"].as_str(), codex["lead"]["effort"].as_str()),
        (Some("gpt-6.2-sol"), Some("xhigh"))
    );
    assert_eq!(codex["lead"]["instance"], "codex");
    assert_eq!(codex["lead"]["source"], "unavailable: inspan has no launch record for this ticket");
    let plain = &codex["prs"][0]["worker"];
    assert_eq!(
        (plain["model"].as_str(), plain["instance"].as_str(), plain["source"].as_str()),
        (Some("claude-opus-5-5"), Some("claude"), Some("default")),
        "{plain}"
    );
    assert_eq!(claude["settings"][0]["value"], "github-issues");
    assert_eq!(codex["settings"][0]["value"], "jira");
    for plan in [claude, codex] {
        let plain = &plan["prs"][0]["reviewer"];
        assert_eq!(plain["state"], "deferred", "{plain}");
        assert_eq!(plain["model"], Value::Null);
        assert_eq!(
            plain["detail"],
            "the review skill's own default: review-loop picks it when the PR's worker runs its review"
        );
        let mixed = &plan["prs"][1]["reviewer"];
        assert_eq!(mixed["state"], "deferred", "{mixed}");
        assert!(
            mixed["detail"]
                .as_str()
                .unwrap()
                .contains("the PR's worker takes the first of claude-opus-5-5, gpt-6.2-sol")
        );
        assert_eq!(plan["prs"][1]["worker"]["pool"], "mix");
        assert!(
            plan["prs"][1]["worker"]["detail"]
                .as_str()
                .unwrap()
                .starts_with("mixed pool: claude-opus-5-5 high, gpt-6.2-sol high")
        );
    }
    let md = plans[1]["markdown"].as_str().unwrap();
    assert!(md.contains("- **Ticket lead (running):** gpt-6.2-sol, effort xhigh on `codex`"), "{md}");
    assert!(md.contains("- **Reviewer:** differs by PR, listed under each PR"), "{md}");
    assert!(md.contains("   - **Reviewer (deferred):** the review skill's own default: review-loop picks it"), "{md}");

    let id = plans[0]["id"].as_str().unwrap();
    let code = format!(
        r#"async () => {{
        const p = await wf.pick({{ pool: "mix" }});
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#40 PR 2/2", part: "2/2", plan: "{id}" }});
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "m", message: brief, modelSelection: p.modelSelection, workspaceStrategy: {{ type: "worktree", branch: "feat/x-mixed" }} }});
        await wf.picked({{ pick: p.pick, thread: r.threadId }});
        return {{ thread: r.threadId, pick: p.pick, model: p.modelSelection.model, instance: p.instanceId }};
    }}"#
    );
    let launched = result(&s.h.exec_as("t:claude", &code).await);
    let thread = launched["thread"].as_str().unwrap();
    let as_first = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{thread}\" }})");
    let as_first = err_text(&s.h.exec_as("t:claude", &as_first).await).to_string();
    assert!(as_first.contains(&format!("was launched for PR 2 of plan {id}, not PR 1")), "{as_first}");
    let mut th = s.h.fake.thread(thread).unwrap();
    th["model"] = json!("something-else");
    th["modelOptions"] = json!([]);
    th.as_object_mut().unwrap().remove("providerInstanceId");
    s.h.fake.put(th);
    let code = format!(
        "async () => wf.split.launched({{ plan: \"{id}\", pr: 2, thread: \"{thread}\", pick: {} }})",
        launched["pick"]
    );
    let report = result(&s.h.exec_as("t:claude", &code).await);
    let diff = report["differences"].to_string();
    assert!(
        diff.contains(&format!(
            "inspan picked {} from pool `mix`, but the thread runs something-else",
            launched["model"].as_str().unwrap()
        )),
        "{diff}"
    );
    assert!(
        diff.contains("inspan picked effort high from pool `mix`, but the thread runs an unreported effort"),
        "{diff}"
    );
    assert!(
        diff.contains(&format!(
            "T3 did not report the thread's instance; inspan picked `{}`",
            launched["instance"].as_str().unwrap()
        )),
        "{diff}"
    );
    assert_eq!(report["asPlanned"], false);
}

#[tokio::test]
async fn a_worker_with_no_model_to_pass_is_planned_on_the_tickets_own_model() {
    let s = board(json!({}), vec![provider("codex", "codex", &["gpt-6.2-sol"])], json!({}), json!({})).await;
    ticket_on(&s, "t:solo", "PROJ-9", "codex", "gpt-6.2-sol", "xhigh").await;
    let out = split(
        &s,
        "t:solo",
        json!({"prs": [one_pr("feat: solo")], "settings": settings("jira"), "approval": ["starts the work"]}),
    )
    .await;
    let worker = &out["plan"]["prs"][0]["worker"];
    assert_eq!(
        (worker["model"].as_str(), worker["effort"].as_str(), worker["instance"].as_str()),
        (Some("gpt-6.2-sol"), Some("xhigh"), Some("codex")),
        "{worker}"
    );
    assert_eq!(worker["source"], "default");
    assert_eq!(worker["detail"], "no worker model is set, so the ticket passes its own model at launch");
    assert_eq!(out["plan"]["warnings"], json!([]));

    let repo_cfg = s.h.dir.path().join("widgets/.inspan.json");
    let user_cfg = inspan::platform::config_dir_under(&home(&s.h), None).join("workflow.json");
    let two = || {
        json!({"prs": [one_pr("feat: solo"), {"title": "feat: two", "branch": "feat/9-two", "scope": "More.",
            "acceptance": "It works."}], "settings": settings("jira"), "approval": ["starts the work"]})
    };
    for (broken_file, whole) in [(&repo_cfg, "{}"), (&user_cfg, "{}")] {
        std::fs::write(broken_file, "{ not json").unwrap();
        let broken = split(&s, "t:solo", two()).await;
        let warned = broken["plan"]["warnings"].as_array().unwrap();
        assert_eq!(warned.len(), 1, "one warning across both PRs and every slot: {warned:?}");
        let w = warned[0].as_str().unwrap();
        assert!(w.starts_with("config problem (ignored): "), "{w}");
        let id = broken["id"].as_str().unwrap();
        assert_eq!(s.get(&format!("/api/plans/{id}")).await["warnings"], json!([w]));
        let md = broken["markdown"].as_str().unwrap();
        assert!(
            md.contains(&format!("### Warnings\n- {}\n", w.split_whitespace().collect::<Vec<_>>().join(" "))),
            "{md}"
        );
        std::fs::write(broken_file, whole).unwrap();
    }

    let wide = "字".repeat(2000);
    let prs: Vec<Value> = (1..=3)
        .map(|n| {
            json!({"title": format!("feat: wide {n}"), "branch": format!("feat/9-wide-{n}"), "scope": wide,
                "acceptance": wide})
        })
        .collect();
    let e = split_err(&s, "t:solo", json!({"prs": prs, "settings": settings("jira"), "approval": ["starts it"]})).await;
    assert!(e.contains("bytes, over 16000; shorten the scopes and acceptance checks"), "{e}");

    let mut gone = thread("t:gone", "running", T0);
    gone["projectId"] = json!("p");
    gone["providerInstanceId"] = json!("codex");
    gone["model"] = json!("gpt-6.2-sol");
    s.h.fake.put(gone);
    s.h.wf("t:gone", "join", json!({"parent": "board", "label": "PROJ-10", "role": "ticket", "profile": "removed"}))
        .await;
    let out = split(
        &s,
        "t:gone",
        json!({"prs": [one_pr("feat: gone")], "settings": settings("jira"), "approval": ["starts the work"]}),
    )
    .await;
    let fallback = out["plan"]["prs"][0]["worker"]["fallback"].as_str().unwrap_or_default().to_string();
    assert!(fallback.contains("profile \"removed\" is no longer configured"), "{}", out["plan"]);
    assert!(fallback.contains("PR 1 uses the base slots"), "{fallback}");
    assert_eq!(out["plan"]["warnings"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_worker_model_inspan_cannot_resolve_is_planned_on_the_tickets_own_model() {
    let s = board(
        json!({}),
        vec![provider("codex", "codex", &["gpt-6.2-sol"])],
        json!({"models": {"worker": {"provider": "codex", "model": "gpt-6.2-sol", "effort": "high"},
            "reviewer": {"provider": "codex", "model": "gpt-6.2-sol"}}}),
        json!({}),
    )
    .await;
    ticket_on(&s, "t:blind", "PROJ-11", "codex", "gpt-6.2-sol", "xhigh").await;
    s.h.fake.fail_tool("orchestrator_capabilities");
    let out = split(
        &s,
        "t:blind",
        json!({"prs": [one_pr("feat: blind")], "settings": settings("jira"), "approval": ["starts the work"]}),
    )
    .await;
    let worker = &out["plan"]["prs"][0]["worker"];
    assert_eq!((worker["state"].as_str(), worker["effort"].as_str()), (Some("planned"), Some("xhigh")), "{worker}");
    assert!(
        worker["fallback"].as_str().unwrap().starts_with(
            "inspan could not match gpt-6.2-sol, effort high to a model T3 offers, so the ticket passes its own \
             model at launch"
        ),
        "{worker}"
    );
    let reviewer = &out["plan"]["prs"][0]["reviewer"];
    assert_eq!(reviewer["state"], "unavailable", "{reviewer}");
    assert!(
        reviewer["fallback"].as_str().unwrap().contains("so the reviewer cannot run; the worker asks you"),
        "{reviewer}"
    );
}

#[tokio::test]
async fn review_arguments_that_name_a_model_plan_the_reviewer_from_them() {
    let s = board(
        json!({}),
        vec![provider("codex", "codex", &["gpt-6.2-sol"])],
        json!({"review": {"skill": "review-loop", "args": "provider=codex model=gpt-6.2-sol effort=high rounds=2"}}),
        json!({}),
    )
    .await;
    ticket_on(&s, "t:args", "PROJ-12", "codex", "gpt-6.2-sol", "xhigh").await;
    let out = split(
        &s,
        "t:args",
        json!({"prs": [one_pr("feat: args")], "settings": settings("jira"), "approval": ["starts the work"]}),
    )
    .await;
    let reviewer = &out["plan"]["prs"][0]["reviewer"];
    assert_eq!(
        (reviewer["state"].as_str(), reviewer["model"].as_str(), reviewer["effort"].as_str()),
        (Some("planned"), Some("gpt-6.2-sol"), Some("high")),
        "{reviewer}"
    );
    assert_eq!(reviewer["instance"], "codex");
    assert_eq!(reviewer["source"], "review arguments (user setting)");
}

#[tokio::test]
async fn a_ticket_launched_from_a_model_list_names_the_entries_it_skipped() {
    let s = board(
        json!({}),
        vec![provider("first", "claudeAgent", &["saved"])],
        json!({"models": {"ticket": [{"provider": "gone", "model": "lost"}, {"provider": "first", "model": "saved"}]}}),
        json!({}),
    )
    .await;
    let r = s.post("/api/launch", json!({"issues": ["acme/widgets#14"]}), Some(&s.csrf()), None).await;
    let launched = r.json::<Value>().await.unwrap()["results"][0].take();
    assert_eq!(launched["ok"], true, "{launched}");
    let ticket = launched["thread"].as_str().unwrap().to_string();
    join_board(&s.h, &ticket, launched["label"].as_str().unwrap()).await;
    let out = split(
        &s,
        &ticket,
        json!({"prs": [one_pr("feat: listed")], "settings": settings("github-issues"), "approval": ["starts it"]}),
    )
    .await;
    let lead = &out["plan"]["lead"];
    assert_eq!(lead["source"], "user setting", "{lead}");
    let detail = lead["detail"].as_str().unwrap_or_default();
    assert!(detail.starts_with("its model list chose "), "{lead}");
    assert!(detail.contains("skipped"), "{lead}");
}

#[tokio::test]
async fn a_split_plan_is_checked_and_bound_only_to_its_own_tickets_gate() {
    let s = board(json!({}), vec![provider("first", "claudeAgent", &["saved"])], json!({}), json!({})).await;
    ticket_on(&s, "t:a", "widgets#50", "first", "saved", "high").await;
    ticket_on(&s, "t:b", "widgets#51", "first", "saved", "high").await;
    let base = || json!({"prs": [one_pr("feat: a")], "settings": settings("github-issues"), "approval": ["starts it"]});
    let mut no_prs = base();
    no_prs["prs"] = json!([]);
    assert!(split_err(&s, "t:a", no_prs).await.contains("prs is empty"));
    let mut no_commits = base();
    no_commits["settings"].as_object_mut().unwrap().remove("commits");
    assert!(split_err(&s, "t:a", no_commits).await.contains("missing field `commits`"));
    let mut no_approval = base();
    no_approval["approval"] = json!([]);
    assert!(split_err(&s, "t:a", no_approval).await.contains("approval is empty"));
    let mut spaced = base();
    spaced["prs"][0]["branch"] = json!("feat/a b");
    assert!(split_err(&s, "t:a", spaced).await.contains("has a space"));
    let mut extra = base();
    extra["prs"][0]["model"] = json!("x");
    assert!(split_err(&s, "t:a", extra).await.contains("unknown field `model`"));

    let first = split(&s, "t:a", base()).await;
    let id = first["id"].as_str().unwrap().to_string();
    for (who, kind, want) in
        [("t:b", "gate", "belongs to another ticket"), ("t:a", "note", "plan applies only to kind gate")]
    {
        let args = json!({"kind": kind, "gate": "split", "body": ASK, "plan": id});
        let e = err_text(&s.h.exec_as(who, &format!("async () => wf.send({args})")).await).to_string();
        assert!(e.contains(want), "{e}");
    }
    let bad = s.h.exec_as("t:a", "async () => wf.send({kind: 'gate', body: 'x', plan: 'p0'})").await;
    assert!(err_text(&bad).contains("is not a plan id"), "{}", bad.text);

    let mut over = thread("o:1", "idle", T0);
    over["projectId"] = json!("p");
    s.h.fake.put(over);
    let mut kid = thread("t:kid", "running", T0);
    kid["projectId"] = json!("p");
    kid["providerInstanceId"] = json!("first");
    kid["model"] = json!("saved");
    s.h.fake.put(kid);
    s.h.wf("o:1", "init", json!({"role": "overseer"})).await;
    s.h.wf("t:kid", "join", json!({"parent": "o:1", "label": "widgets#52", "role": "ticket"})).await;
    let kid = split(&s, "t:kid", base()).await;
    let kid_plan = kid["id"].as_str().unwrap().to_string();
    let sent = send_split(&s, "t:kid", &kid_plan).await;
    let handle = sent["handle"].as_str().unwrap();
    let shown = s.h.wf("o:1", "show", json!({"handle": handle})).await;
    let body = shown["body"].as_str().unwrap();
    assert!(body.starts_with(ASK), "{body}");
    assert!(body.contains(&format!("**Split plan {kid_plan}** for widgets#52: 1 PR")), "{body}");
    let woke: Vec<String> =
        s.h.sent()
            .into_iter()
            .filter(|m| m["threadId"] == "o:1")
            .filter_map(|m| m["message"].as_str().map(String::from))
            .collect();
    let wake = woke.iter().find(|m| m.contains(handle)).unwrap_or_else(|| panic!("{woke:?}"));
    assert!(wake.contains(&format!("**Split plan {kid_plan}** for widgets#52: 1 PR")), "{wake}");
    assert!(wake.ends_with(body.strip_prefix(ASK).unwrap()), "{wake}");
    let full = s.get(&format!("/api/msg/{handle}")).await;
    let plan_text = full["planText"].as_str().unwrap();
    assert!(plan_text.starts_with(&format!("\n\n**Split plan {kid_plan}**")), "{full}");
    assert!(full["body"].as_str().unwrap().contains(plan_text));
    let mut mentions = base();
    mentions["prs"][0]["scope"] = json!(format!("Replaces **Split plan {kid_plan}**."));
    let newer = split(&s, "t:kid", mentions).await["id"].as_str().unwrap().to_string();
    let quoted = kid["markdown"].as_str().unwrap();
    let args = json!({"kind": "gate", "gate": "split", "options": ["approve"], "plan": newer,
        "body": format!("{ASK}\n\nThis replaces:\n\n{quoted}")});
    let resent = result(&s.h.exec_as("t:kid", &format!("async () => wf.send({args})")).await);
    let full = s.get(&format!("/api/msg/{}", resent["handle"].as_str().unwrap())).await;
    assert!(full["planText"].as_str().unwrap().starts_with(&format!("\n\n**Split plan {newer}**")), "{full}");
    assert!(
        s.get("/api/state").await["cards"].as_array().unwrap().iter().all(|c| c["plan"]["id"] != kid_plan.as_str())
    );
    assert_eq!(s.http.get(format!("{}/api/plans/p999", s.base)).send().await.unwrap().status(), 404);
    let quoted = first["markdown"].as_str().unwrap();
    let args = json!({"kind": "gate", "gate": "split", "options": ["approve"], "plan": id,
        "body": format!("{ASK}\n\nAs before:\n\n{quoted}")});
    let direct = result(&s.h.exec_as("t:a", &format!("async () => wf.send({args})")).await);
    let full = s.get(&format!("/api/msg/{}", direct["handle"].as_str().unwrap())).await;
    assert_eq!(full["planText"], Value::Null, "{full}");
}

fn without_skill(dir: &std::path::Path, name: &str) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if !path.is_dir() || path.is_symlink() {
            continue;
        }
        if path.file_name().is_some_and(|f| f == name) {
            std::fs::remove_dir_all(&path).unwrap();
        } else {
            without_skill(&path, name);
        }
    }
}

#[tokio::test]
async fn review_arguments_follow_the_review_skills_rules_and_an_absent_default_is_deferred() {
    let s = board(
        json!({"pools": {"opus": {"driver": "claudeAgent", "model": "special", "effort": "high",
            "members": [{"instanceId": "second"}]}}}),
        vec![provider("codex", "codex", &["gpt-6.2-sol"]), provider("second", "claudeAgent", &["special"])],
        json!({"models": {"worker": {"pool": "opus"}}, "profiles": {
            "pinned": {"review": {"skill": "review-loop", "args": "provider=codex model=gpt-6.2-sol"}},
            "half": {"review": {"skill": "review-loop", "args": "provider=codex rounds=2"}},
            "focus": {"review": {"skill": "review-loop", "args": "rounds=2 focus=check whether model=unrelated is discussed"}},
            "custom": {"review": {"skill": "my-review", "args": "provider=codex"}},
            "argsonly": {"review": {"args": "rounds=2"}},
        }}),
        json!({}),
    )
    .await;
    let custom = home(&s.h).join(".claude/skills/my-review");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(custom.join("SKILL.md"), "---\nname: my-review\ndescription: Review.\n---\n\nBody.\n").unwrap();
    ticket_on(&s, "t:rules", "PROJ-13", "codex", "gpt-6.2-sol", "xhigh").await;
    let pr = |n: u32, profile: &str| {
        json!({"title": format!("feat: rule {n}"), "branch": format!("feat/13-rule-{n}"), "scope": "Do it.",
            "acceptance": "It works.", "profile": profile})
    };
    let out = split(
        &s,
        "t:rules",
        json!({"prs": [pr(1, "pinned"), pr(2, "half"), pr(3, "focus"), pr(4, "custom")], "settings": settings("jira"),
            "approval": ["starts the work"]}),
    )
    .await;
    let reviewer = |n: usize| out["plan"]["prs"][n]["reviewer"].clone();
    let pinned = reviewer(0);
    assert_eq!(
        (pinned["model"].as_str(), pinned["instance"].as_str()),
        (Some("gpt-6.2-sol"), Some("codex")),
        "{pinned}"
    );
    let half = reviewer(1);
    assert_eq!(half["state"], "unavailable", "{half}");
    assert!(half["fallback"].as_str().unwrap().contains("name provider `codex` but no model"), "{half}");
    let focus = reviewer(2);
    assert_eq!((focus["state"].as_str(), focus["model"].as_str()), (Some("deferred"), None), "{focus}");
    let custom = reviewer(3);
    assert_eq!((custom["state"].as_str(), custom["instance"].as_str()), (Some("deferred"), None), "{custom}");

    without_skill(&home(&s.h), "review-loop");
    let out = split(
        &s,
        "t:rules",
        json!({"prs": [one_pr("feat: plain"), pr(5, "argsonly")], "settings": settings("jira"),
            "approval": ["starts the work"]}),
    )
    .await;
    let argsonly = &out["plan"]["prs"][1]["reviewer"];
    assert_eq!(argsonly["state"], "deferred", "{argsonly}");
    let plain = &out["plan"]["prs"][0]["reviewer"];
    assert_eq!(plain["state"], "deferred", "{plain}");
    assert!(
        plain["detail"].as_str().unwrap().starts_with("review-loop is not installed for this ticket's account"),
        "{plain}"
    );
    assert_eq!(out["plan"]["prs"][0]["review"], "review-loop (not installed for this ticket's account)");
}

#[tokio::test]
async fn a_launch_report_keeps_the_list_decision_from_launch_and_the_runs_account() {
    let workflow = |worker: Value| json!({"models": {"worker": worker}});
    let s = board(
        json!({"pools": {"plain": {"mixed": true, "members": [{"instanceId": "second", "model": "special"}]}}}),
        vec![provider("first", "claudeAgent", &["saved"]), provider("second", "claudeAgent", &["special"])],
        workflow(json!([{"provider": "gone", "model": "lost"}, {"provider": "first", "model": "saved"}])),
        json!({}),
    )
    .await;
    let user = inspan::platform::config_dir_under(&home(&s.h), None).join("workflow.json");
    ticket_on(&s, "t:list", "widgets#60", "first", "saved", "high").await;
    let mut t = s.h.fake.thread("t:list").unwrap();
    t["latestRunId"] = json!("run:list:1");
    s.h.fake.put(t);
    s.h.fake.set_runs(
        "t:list",
        vec![json!({"runId": "run:list:1", "ordinal": 1, "status": "running", "providerInstanceId": "second",
            "model": "saved", "executedModel": "saved", "requestedAt": T0})],
    );
    let base = || json!({"prs": [one_pr("feat: listed")], "settings": settings("github-issues"), "approval": ["go"]});
    let out = split(&s, "t:list", base()).await;
    let lead = &out["plan"]["lead"];
    assert_eq!(lead["instance"], "second", "{lead}");
    assert!(
        lead["fallback"].as_str().unwrap().contains("configured on `first`, but T3 reports its run ran on `second`"),
        "{lead}"
    );
    let id = out["id"].as_str().unwrap().to_string();
    assert!(out["plan"]["prs"][0]["worker"]["fallback"].as_str().unwrap().contains("lost"), "{}", out["plan"]);

    std::fs::write(
        &user,
        workflow(json!([{"provider": "elsewhere", "model": "lost2"}, {"provider": "first", "model": "saved"}]))
            .to_string(),
    )
    .unwrap();
    let looked = result(&s.h.exec_as("t:list", "async () => (await wf.slot('models')).worker.reason").await);
    assert!(looked.as_str().unwrap().contains("lost2"), "{looked}");
    std::fs::write(
        &user,
        workflow(json!([{"provider": "later", "model": "lost3"}, {"provider": "first", "model": "saved"}])).to_string(),
    )
    .unwrap();
    let code = format!(
        r#"async () => {{
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#60 PR 1/1", part: "1/1", plan: "{id}" }});
        return (await t3.call("t3_thread_launch", {{ projectId: "p", title: "l", message: brief, modelSelection: {{ instanceId: "first", model: "saved" }}, workspaceStrategy: {{ type: "worktree", branch: "feat/12-one" }} }})).threadId;
    }}"#
    );
    let w = result(&s.h.exec_as("t:list", &code).await).as_str().unwrap().to_string();
    std::fs::write(&user, workflow(json!({"provider": "first", "model": "saved"})).to_string()).unwrap();
    let report = format!("async () => wf.split.launched({{ plan: \"{id}\", pr: 1, thread: \"{w}\" }})");
    let line = result(&s.h.exec_as("t:list", &report).await)["line"].as_str().unwrap().to_string();
    assert!(line.contains("at launch, the worker list "), "{line}");
    assert!(line.contains("lost2") && !line.contains("lost3"), "{line}");

    std::fs::write(&user, workflow(json!({"pool": "plain"})).to_string()).unwrap();
    let id = split(&s, "t:list", base()).await["id"].as_str().unwrap().to_string();
    let code = format!(
        r#"async () => {{
        const p = await wf.pick({{ pool: "plain" }});
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#60 PR 1/1 pooled", part: "1/1", plan: "{id}" }});
        const r = await t3.call("t3_thread_launch", {{ projectId: "p", title: "d", message: brief, modelSelection: {{ ...p.modelSelection, options: [{{ id: "effort", value: "high" }}] }}, workspaceStrategy: {{ type: "worktree", branch: "feat/12-one" }} }});
        await wf.picked({{ pick: p.pick, thread: r.threadId }});
        return wf.split.launched({{ plan: "{id}", pr: 1, thread: r.threadId, pick: p.pick }});
    }}"#
    );
    let report = result(&s.h.exec_as("t:list", &code).await);
    assert!(
        report["differences"]
            .to_string()
            .contains("inspan picked the provider's default effort from pool `plain`, but the thread runs effort high"),
        "{report}"
    );

    std::fs::write(&user, json!({"models": {}}).to_string()).unwrap();
    let plain = split(&s, "t:list", base()).await;
    let worker = &plain["plan"]["prs"][0]["worker"];
    assert_eq!((worker["model"].as_str(), worker["instance"].as_str()), (Some("saved"), Some("first")), "{worker}");
}

#[tokio::test]
async fn identical_prs_share_one_worker_and_reviewer_and_the_plan_follows_a_moved_ticket() {
    let s = board(
        json!({"pools": {"opus": {"driver": "claudeAgent", "model": "special", "effort": "high",
            "members": [{"instanceId": "second"}]}}}),
        vec![provider("first", "claudeAgent", &["saved"]), provider("second", "claudeAgent", &["special"])],
        json!({"models": {"worker": {"pool": "opus"}, "reviewer": {"model": "saved"}}}),
        json!({}),
    )
    .await;
    ticket_on(&s, "t:share", "widgets#40", "first", "saved", "high").await;
    let pr = |n: u32| {
        json!({"title": format!("feat: part {n}"), "branch": format!("feat/40-part-{n}"),
            "scope": format!("Part {n}."), "acceptance": format!("Part {n} passes.")})
    };
    let out = split(
        &s,
        "t:share",
        json!({"prs": [pr(1), pr(2)], "settings": settings("github-issues"), "approval": ["starts the work"]}),
    )
    .await;
    let id = out["id"].as_str().unwrap().to_string();
    let plan = &out["plan"];
    for p in plan["prs"].as_array().unwrap() {
        assert_eq!(p["differs"], json!([]), "{p}");
    }
    assert_eq!(plan["worker"]["pool"], "opus", "{plan}");
    assert!(plan["worker"]["detail"].as_str().unwrap().ends_with("when the PR's worker launches"), "{plan}");
    assert_eq!(plan["reviewer"]["model"], "saved", "{plan}");
    let md = out["markdown"].as_str().unwrap();
    assert!(!md.contains("differs by PR"), "{md}");

    s.h.fake.put(thread("t:moved", "running", T0));
    let mv = inspan::store::Rebind {
        old: "t:share",
        new: "t:moved",
        link: None,
        board: inspan::board::BOARD,
        card: None,
        pick: 0,
        summary: "moved",
        at: T0,
    };
    assert!(s.h.app.store.rebind(&mv).unwrap());
    let stored = s.get(&format!("/api/plans/{id}")).await;
    assert_eq!(stored["ticket"], "t:moved", "{stored}");
    let code = format!(
        r#"async () => {{
        const {{ brief }} = await wf.openChild({{ role: "worker", label: "widgets#40 PR 1/2", part: "1/2", plan: "{id}" }});
        return brief.length > 0;
    }}"#
    );
    assert_eq!(result(&s.h.exec_as("t:moved", &code).await), json!(true));
    join_board(&s.h, "t:share", "widgets#40 old").await;
    let stale = err_text(&s.h.exec_as("t:share", &code).await).to_string();
    assert!(stale.contains(&format!("plan {id} belongs to another ticket")), "{stale}");
    let state = s.get("/api/state").await;
    let t = state["tree"].as_array().unwrap().iter().find(|t| t["thread"] == "t:moved").unwrap();
    assert_eq!(t["plan"]["id"], id.as_str(), "{t}");
}

#[tokio::test]
async fn a_reviewer_named_by_driver_takes_its_account_from_a_pooled_worker() {
    let s = board(
        json!({"pools": {"opus": {"driver": "claudeAgent", "model": "special", "effort": "high",
            "members": [{"instanceId": "second"}]}}}),
        vec![
            provider("first", "claudeAgent", &["saved"]),
            provider("second", "claudeAgent", &["special"]),
            provider("fourth", "claudeAgent", &["saved"]),
        ],
        json!({
            "models": {"worker": {"pool": "opus"}, "reviewer": {"provider": "claudeAgent", "model": "saved"}},
            "profiles": {"exact": {"models": {"reviewer": {"provider": "fourth", "model": "saved"}}}},
        }),
        json!({}),
    )
    .await;
    ticket_on(&s, "t:driver", "widgets#41", "first", "saved", "high").await;
    let pr = |n: u32, extra: Value| {
        let mut p = json!({"title": format!("feat: part {n}"), "branch": format!("feat/41-part-{n}"),
            "scope": format!("Part {n}."), "acceptance": format!("Part {n} passes.")});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    let out = split(
        &s,
        "t:driver",
        json!({"prs": [pr(1, json!({})), pr(2, json!({"profile": "exact"}))], "settings": settings("github-issues"),
            "approval": ["starts the work"]}),
    )
    .await;
    let by_driver = &out["plan"]["prs"][0]["reviewer"];
    assert_eq!((by_driver["model"].as_str(), by_driver["instance"].as_str()), (Some("saved"), None), "{by_driver}");
    assert!(
        by_driver["detail"]
            .as_str()
            .unwrap()
            .ends_with("its account is chosen from the PR's worker when its review starts"),
        "{by_driver}"
    );
    let exact = &out["plan"]["prs"][1]["reviewer"];
    assert_eq!((exact["model"].as_str(), exact["instance"].as_str()), (Some("saved"), Some("fourth")), "{exact}");
    assert!(!exact["detail"].as_str().unwrap_or_default().contains("its account is chosen"), "{exact}");
}

#[tokio::test]
async fn a_dropped_profile_names_the_profile_the_pr_takes_instead() {
    let s = board(
        json!({}),
        vec![provider("first", "claudeAgent", &["saved", "profile"])],
        json!({
            "models": {"worker": {"provider": "first", "model": "saved"}},
            "profiles": {"docs": {"models": {"worker": {"provider": "first", "model": "profile"}}}},
            "routes": [{"paths": ["docs/**"], "profile": "docs"}],
        }),
        json!({}),
    )
    .await;
    ticket_on(&s, "t:gone", "widgets#42", "first", "saved", "high").await;
    let pr = |n: u32, extra: Value| {
        let mut p = json!({"title": format!("feat: part {n}"), "branch": format!("feat/42-part-{n}"),
            "scope": format!("Part {n}."), "acceptance": format!("Part {n} passes.")});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    let out = split(
        &s,
        "t:gone",
        json!({"prs": [pr(1, json!({"profile": "gone", "files": ["docs/a.md"]})), pr(2, json!({"profile": "gone"}))],
            "settings": settings("github-issues"), "approval": ["starts the work"]}),
    )
    .await;
    assert_eq!(out["profiles"], json!(["docs", null]));
    let prs = out["plan"]["prs"].as_array().unwrap();
    assert_eq!(prs[0]["worker"]["model"], "profile");
    let routed = prs[0]["worker"]["fallback"].as_str().unwrap();
    assert!(
        routed.starts_with("profile \"gone\" is not configured, so PR 1 uses the route profile \"docs\": "),
        "{routed}"
    );
    let base = prs[1]["worker"]["fallback"].as_str().unwrap();
    assert!(base.starts_with("profile \"gone\" is not configured, so PR 2 uses the base slots: "), "{base}");
    let warnings = out["plan"]["warnings"].as_array().unwrap();
    assert_eq!(warnings, &vec![json!(routed), json!(base)]);
    let launch = r#"async () => (await wf.slot("models", { profile: "docs" })).worker.spec.model"#;
    assert_eq!(result(&s.h.exec_as("t:gone", launch).await), prs[0]["worker"]["model"]);

    let mut linked = thread("t:linked", "running", T0);
    linked["projectId"] = json!("p");
    s.h.fake.put(linked);
    s.h.wf("t:linked", "join", json!({"parent": "board", "label": "widgets#43", "role": "ticket", "profile": "docs"}))
        .await;
    let out = split(
        &s,
        "t:linked",
        json!({"prs": [pr(1, json!({"profile": "gone"}))], "settings": settings("github-issues"),
            "approval": ["starts the work"]}),
    )
    .await;
    assert_eq!(out["profiles"], json!(["docs"]));
    let worker = &out["plan"]["prs"][0]["worker"];
    assert_eq!(worker["model"], "profile", "{worker}");
    let linked = worker["fallback"].as_str().unwrap();
    assert!(
        linked.starts_with("profile \"gone\" is not configured, so PR 1 uses the link profile \"docs\": "),
        "{linked}"
    );
}
