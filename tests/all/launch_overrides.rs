use inspan::config::Config;
use inspan::fake::{FakeUsage, project, provider};
use serde_json::{Value, json};

use crate::board::{Srv, git_origin, read_workflow_config, start, write_workflow_config};
use crate::common::*;

const OPUS: &str = "claude-opus-5-5";
const HAIKU: &str = "claude-haiku-5-5";
const SONNET: &str = "claude-sonnet-5-5";

fn titled(id: &str, root: &str, title: &str) -> Value {
    let mut p = project(id, root);
    p["title"] = json!(title);
    p
}

async fn fixture() -> Option<Srv> {
    let cfg = Config::from_value(json!({
        "pools": {
            "opus": {
                "driver": "claudeAgent",
                "model": OPUS,
                "effort": "high",
                "members": [{"instanceId": "claudeAgent"}, {"instanceId": "claude-2"}]
            }
        }
    }))
    .unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    let dir = s.h.dir.path().to_path_buf();
    let (widgets, second, gitlab, loose) =
        (dir.join("widgets"), dir.join("widgets-second"), dir.join("widgets-lab"), dir.join("loose"));
    std::fs::create_dir_all(&loose).unwrap();
    let github = "git@github.com:acme/widgets.git";
    let lab = "git@gitlab.acme.example:acme/widgets.git";
    if !git_origin(&widgets, github) || !git_origin(&second, github) || !git_origin(&gitlab, lab) {
        return None;
    }
    for (root, url) in [(&widgets, github), (&second, github), (&gitlab, lab)] {
        s.h.remotes.set(&root.to_string_lossy(), url);
    }
    s.h.remotes.set(&loose.to_string_lossy(), "/srv/git/tools.git");
    s.h.fake.set_projects(vec![
        titled("p-widgets", &widgets.to_string_lossy(), "widgets"),
        titled("p-second", &second.to_string_lossy(), "widgets-second"),
        titled("p-lab", &gitlab.to_string_lossy(), "widgets"),
        {
            let mut p = titled("p-loose", &loose.to_string_lossy(), "loose");
            p["repositoryIdentity"] = json!({"canonicalKey": "github.com/acme/tools"});
            p
        },
        {
            let mut p = titled("p-rootless", "", "rootless");
            p["workspaceRoot"] = Value::Null;
            p["repositoryIdentity"] = json!({"canonicalKey": "github.com/acme/tools"});
            p
        },
    ]);
    let mut plain = provider("claude-2", "claudeAgent", &[OPUS, HAIKU]);
    plain["models"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": SONNET, "options": [{"id": "effort", "values": ["low", "high"]}]}));
    s.h.fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &[OPUS, HAIKU]), plain]);
    std::fs::write(
        widgets.join(".inspan.json"),
        json!({"models": {"ticket": {"provider": "claudeAgent", "model": OPUS, "effort": "low"}}}).to_string(),
    )
    .unwrap();
    Some(s)
}

fn spec(provider: &str, model: &str) -> Value {
    json!({"provider": provider, "model": model})
}

fn target<'a>(view: &'a Value, id: &str) -> &'a Value {
    view["launchOverrides"]["targets"]
        .as_array()
        .unwrap_or_else(|| panic!("no launchOverrides: {view}"))
        .iter()
        .find(|t| t["id"] == id)
        .unwrap_or_else(|| panic!("no target {id}: {}", view["launchOverrides"]))
}

fn said(choice: &Value) -> (Option<&str>, Option<&str>, Option<&str>) {
    (choice["source"].as_str(), choice["instanceId"].as_str(), choice["model"].as_str())
}

fn rev(view: &Value) -> u64 {
    view["modelsRev"].as_u64().unwrap_or_else(|| panic!("no modelsRev: {view}"))
}

fn inspan_config(s: &Srv) -> Option<String> {
    std::fs::read_to_string(s.h.dir.path().join("inspan-config.json")).ok()
}

async fn put(s: &Srv, kind: &str, role: &str, body: Value) -> (u16, Value) {
    let r = s.put(&format!("/api/models/{kind}/{role}"), body, Some(&s.csrf())).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn clear(s: &Srv, kind: &str, role: &str, body: Value) -> (u16, Value) {
    let r = s.delete_json(&format!("/api/models/{kind}/{role}"), body, Some(&s.csrf())).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

fn saved(provider: &str, model: &str) -> Value {
    json!({"provider": provider, "model": model, "effort": "medium"})
}

fn pick(provider: &str, model: &str) -> Value {
    json!({"mode": "model", "provider": provider, "model": model})
}

#[tokio::test]
async fn a_profile_only_instance_reports_its_reserve_on_both_sides_of_the_threshold() {
    let cfg = Config::from_value(json!({"instances": {"claude-2": {"reserve": 10}}})).unwrap();
    let s = start(H::build(Vec::new(), cfg)).await;
    s.h.fake.set_projects(vec![project("p", &s.h.dir.path().to_string_lossy())]);
    s.h.fake.set_providers(vec![
        provider("claudeAgent", "claudeAgent", &[OPUS]),
        provider("claude-2", "claudeAgent", &[HAIKU]),
    ]);
    let usage = std::sync::Arc::new(FakeUsage::default());
    s.h.app.wf.set_usage_source(Some(usage.clone()));
    write_workflow_config(
        &s.h,
        json!({
            "version": 1,
            "profiles": {"docs": {"models": {"worker": spec("claude-2", HAIKU)}}}
        }),
    );
    for (left, status) in [(40.0, Value::Null), (6.0, json!("reserve"))] {
        usage.set("claude-2", left, None);
        let view = s.get("/api/models").await;
        let worker = &target(&view, "project:p")["worker"];
        assert_ne!(worker["effective"]["instanceId"], "claude-2");
        let choice = &worker["profiles"][0]["choice"];
        assert_eq!(choice["instanceId"], "claude-2");
        assert_eq!(choice["reserve"], 10.0);
        assert_eq!(choice["usageLeft"], left);
        assert_eq!(choice["status"], status);
    }
}

#[tokio::test]
async fn models_view_reports_each_target_with_its_inherited_choice_and_source() {
    let Some(s) = fixture().await else { return };
    write_workflow_config(
        &s.h,
        json!({
            "version": 1,
            "models": {"worker": {"pool": "opus"}},
            "profiles": {"docs": {"models": {"worker": spec("claude-2", HAIKU)}}, "lean": {"models": {"ticket": null}}},
            "repos": {"acme/widgets": {"models": {"ticket": spec("claude-2", OPUS)}}},
            "projects": {
                "p-second": {"models": {"worker": spec("claudeAgent", HAIKU)}},
                "p-loose": {"models": {"ticket": spec("claude-2", HAIKU)}},
                "p-rootless": {"models": {"ticket": spec("claude-2", "claude-missing")}},
                "p-gone": {"models": {"worker": spec("claudeAgent", HAIKU)}}
            }
        }),
    );
    let view = s.get("/api/models").await;
    let ids: Vec<&str> =
        view["launchOverrides"]["targets"].as_array().unwrap().iter().filter_map(|t| t["id"].as_str()).collect();
    assert_eq!(
        ids,
        [
            "project:p-loose",
            "project:p-rootless",
            "project:p-lab",
            "project:p-widgets",
            "project:p-second",
            "project:p-gone",
            "repo:acme/widgets",
            "repo:gitlab.acme.example/acme/widgets"
        ],
        "every project, a saved entry for a deleted project, and each origin: {}",
        view["launchOverrides"]
    );

    let repo = target(&view, "repo:acme/widgets");
    assert_eq!(repo["label"], "acme/widgets");
    assert_eq!(
        repo["projects"],
        json!([{"id": "p-widgets", "title": "widgets"}, {"id": "p-second", "title": "widgets-second"}])
    );
    assert_eq!(repo["ticket"]["personal"], spec("claude-2", OPUS));
    assert_eq!(said(&repo["ticket"]["effective"]), (Some("user repo override"), Some("claude-2"), Some(OPUS)));
    assert_eq!(said(&repo["ticket"]["inherited"]), (Some(".inspan.json"), Some("claudeAgent"), Some(OPUS)));
    assert_eq!(repo["ticket"]["inherited"]["effort"], "low");
    assert_eq!(said(&repo["ticket"]["checkedIn"]), (Some(".inspan.json"), Some("claudeAgent"), Some(OPUS)));
    assert_eq!(repo["worker"]["personal"], Value::Null);
    assert_eq!(
        (repo["worker"]["effective"]["source"].as_str(), repo["worker"]["effective"]["pool"].as_str()),
        (Some("user"), Some("opus"))
    );
    assert_eq!(repo["worker"]["checkedIn"], Value::Null);
    assert_eq!(repo["overridden"], true);
    assert_eq!(repo["editable"], true);

    let lab = target(&view, "repo:gitlab.acme.example/acme/widgets");
    assert_eq!(
        lab["projects"],
        json!([{"id": "p-lab", "title": "widgets"}]),
        "a same-name repository on another host stays apart"
    );
    assert_eq!(said(&lab["ticket"]["effective"]).0, Some("default"));
    assert_eq!(lab["overridden"], false);

    assert_eq!(target(&view, "project:p-widgets")["label"], "widgets (acme/widgets)");
    assert_eq!(target(&view, "project:p-lab")["label"], "widgets (gitlab.acme.example/acme/widgets)");
    assert_eq!(target(&view, "project:p-second")["label"], "widgets-second");

    let second = target(&view, "project:p-second");
    assert_eq!(second["repo"], "acme/widgets");
    assert_eq!(second["worker"]["personal"], spec("claudeAgent", HAIKU));
    assert_eq!(said(&second["worker"]["effective"]), (Some("user project override"), Some("claudeAgent"), Some(HAIKU)));
    assert_eq!(
        (second["worker"]["inherited"]["source"].as_str(), second["worker"]["inherited"]["pool"].as_str()),
        (Some("user"), Some("opus"))
    );
    assert_eq!(second["ticket"]["personal"], Value::Null);
    assert_eq!(
        said(&second["ticket"]["effective"]),
        (Some("user repo override"), Some("claude-2"), Some(OPUS)),
        "the other role inherits"
    );
    assert_eq!(second["ticket"]["effective"], second["ticket"]["inherited"]);
    assert_eq!(second["overridden"], true);

    let widgets = target(&view, "project:p-widgets");
    assert_eq!(widgets["overridden"], false, "a project sharing the origin has no choice of its own");
    assert_eq!(said(&widgets["worker"]["effective"]).0, Some("user"));
    assert_eq!(said(&widgets["ticket"]["checkedIn"]), (Some(".inspan.json"), Some("claudeAgent"), Some(OPUS)));

    let loose = target(&view, "project:p-loose");
    assert_eq!(loose["repo"], Value::Null);
    assert_eq!(said(&loose["ticket"]["effective"]), (Some("user project override"), Some("claude-2"), Some(HAIKU)));
    assert_eq!(said(&loose["ticket"]["inherited"]).0, Some("default"));

    let rootless = target(&view, "project:p-rootless");
    assert_eq!(rootless["ticket"]["effective"]["source"], "user project override");
    assert!(rootless["ticket"]["effective"]["error"].as_str().unwrap().contains("claude-missing"), "{rootless}");
    assert_eq!(
        rootless["ticket"]["inherited"]["error"],
        Value::Null,
        "an unavailable choice leaves its fallback usable"
    );

    let github: Vec<(&str, &Value)> = view["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p.get("githubRepo").is_some())
        .map(|p| (p["id"].as_str().unwrap(), &p["githubRepo"]))
        .collect();
    assert_eq!(
        github,
        [("p-loose", &json!("acme/tools")), ("p-rootless", &json!("acme/tools"))],
        "only a project whose origin names no forge names its GitHub repository"
    );

    let gone = target(&view, "project:p-gone");
    assert_eq!((gone["missing"].as_bool(), gone["label"].as_str()), (Some(true), Some("p-gone (not a T3 project)")));

    for t in view["launchOverrides"]["targets"].as_array().unwrap() {
        let notes = &t["worker"]["profiles"];
        assert_eq!(notes.as_array().map(Vec::len), Some(1), "{t}");
        assert_eq!((notes[0]["name"].as_str(), notes[0]["source"].as_str()), (Some("docs"), Some("user")));
        assert_eq!(said(&notes[0]["choice"]), (Some("profile docs"), Some("claude-2"), Some(HAIKU)));
        let lean = &t["ticket"]["profiles"];
        assert_eq!(lean.as_array().map(Vec::len), Some(1), "{t}");
        assert_eq!(lean[0]["name"], "lean");
        assert_eq!(
            (lean[0]["choice"]["source"].as_str(), &lean[0]["choice"]["error"]),
            (Some("default"), &Value::Null),
            "a profile that clears the role launches with the default: {t}"
        );
    }

    let worker_overrides = view["workerRepoOverrides"].as_array().unwrap();
    let mine: Vec<&Value> = worker_overrides.iter().filter(|o| o["projectId"] == "p-second").collect();
    assert_eq!(mine.len(), 1, "{view}");
    assert_eq!(
        said(mine[0]),
        (Some("user project override"), Some("claudeAgent"), Some(HAIKU)),
        "launch badges see the project's choice"
    );
    let tickets: Vec<(&str, &str)> = view["repoOverrides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| (o["projectId"].as_str().unwrap(), o["source"].as_str().unwrap()))
        .collect();
    assert!(tickets.contains(&("p-rootless", "user project override")), "{tickets:?}");
    assert!(tickets.contains(&("p-loose", "user project override")), "{tickets:?}");
}

#[tokio::test]
async fn saving_one_role_for_a_project_changes_nothing_else() {
    let Some(s) = fixture().await else { return };
    let s = &s;
    let before = json!({
        "version": 1,
        "passes": ["unslop"],
        "models": {"ticket": spec("claudeAgent", OPUS), "worker": [{"pool": "opus"}, {"model": HAIKU}], "reviewer": [{"model": OPUS}]},
        "repos": {"Acme/Widgets": {"passes": ["pr"], "models": {"reviewer": [{"pool": "opus"}, {"model": HAIKU}]}}},
        "projects": {"p-lab": {"models": {"worker": spec("claude-2", HAIKU)}}}
    });
    write_workflow_config(&s.h, before.clone());
    let pools = inspan_config(s);
    let view = s.get("/api/models").await;
    let pool_view = view["pools"].clone();
    let widgets_before = target(&view, "project:p-widgets").clone();

    let (code, view) = put(
        s,
        "projects",
        "ticket",
        json!({"project": "p-second", "value": pick("claude-2", HAIKU), "rev": rev(&view)}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    let mut want = before.clone();
    want["projects"]["p-second"] = json!({"models": {"ticket": saved("claude-2", HAIKU)}});
    assert_eq!(read_workflow_config(&s.h), want);
    assert_eq!(
        said(&target(&view, "project:p-second")["ticket"]["effective"]),
        (Some("user project override"), Some("claude-2"), Some(HAIKU))
    );
    assert_eq!(target(&view, "project:p-widgets"), &widgets_before, "the project sharing its origin is unchanged");

    let (code, view) = put(
        s,
        "projects",
        "worker",
        json!({"project": "p-second", "value": {"mode": "pool", "pool": "opus"}, "rev": rev(&view), "session": view["modelsSession"]}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    want["projects"]["p-second"]["models"]["worker"] = json!({"pool": "opus"});
    assert_eq!(read_workflow_config(&s.h), want);

    let (code, view) = clear(s, "projects", "ticket", json!({"project": "p-second", "rev": rev(&view)})).await;
    assert_eq!(code, 200, "{view}");
    want["projects"]["p-second"] = json!({"models": {"worker": {"pool": "opus"}}});
    assert_eq!(read_workflow_config(&s.h), want, "clearing one role keeps the other");
    let second = target(&view, "project:p-second");
    assert_eq!(second["ticket"]["personal"], Value::Null);
    assert_eq!(said(&second["ticket"]["effective"]), (Some("user"), Some("claudeAgent"), Some(OPUS)));
    assert_eq!(second["ticket"]["effective"], second["ticket"]["inherited"], "the cleared role shows what it inherits");

    let (code, view) = clear(s, "projects", "worker", json!({"project": "p-second", "rev": rev(&view)})).await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(read_workflow_config(&s.h), before, "the emptied entry is removed and p-lab keeps its own");

    let (code, view) = put(
        s,
        "repos",
        "worker",
        json!({"repo": "acme/widgets", "value": pick("claudeAgent", HAIKU), "rev": rev(&view)}),
    )
    .await;
    assert_eq!(code, 200, "{view}");
    let mut want = before.clone();
    want["repos"]["Acme/Widgets"]["models"]["worker"] = saved("claudeAgent", HAIKU);
    assert_eq!(read_workflow_config(&s.h), want, "the saved key that differs only in case takes the role");
    assert_eq!(
        said(&target(&view, "project:p-widgets")["worker"]["effective"]),
        (Some("user repo override"), Some("claudeAgent"), Some(HAIKU))
    );
    assert_eq!(said(&target(&view, "project:p-lab")["worker"]["effective"]).0, Some("user project override"));

    let (code, view) = clear(s, "repos", "worker", json!({"repo": "ACME/widgets", "rev": rev(&view)})).await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(read_workflow_config(&s.h), before, "the repository entry keeps its reviewer list and passes");
    let (code, again) = clear(s, "repos", "worker", json!({"repo": "acme/widgets", "rev": rev(&view)})).await;
    assert_eq!(code, 200, "clearing an unset role succeeds: {again}");
    assert_eq!(rev(&again), rev(&view), "and writes nothing");

    let widgets = target(&again, "project:p-widgets");
    assert_eq!(widgets["ticket"]["effective"]["effort"], "low", "{widgets}");
    let body = json!({"repo": "acme/widgets", "value": pick("claudeAgent", OPUS), "rev": rev(&again)});
    let (code, view) = put(s, "repos", "ticket", body).await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(read_workflow_config(&s.h)["repos"]["Acme/Widgets"]["models"]["ticket"], saved("claudeAgent", OPUS));
    assert_eq!(
        target(&view, "project:p-widgets")["ticket"]["effective"]["effort"],
        "medium",
        "a choice with no effort saves the model's default, not the checked-in effort below it"
    );
    let (code, view) = clear(s, "repos", "ticket", json!({"repo": "acme/widgets", "rev": rev(&view)})).await;
    assert_eq!(code, 200, "{view}");
    assert_eq!(read_workflow_config(&s.h), before);

    for (project, role) in [("p-loose", "ticket"), ("p-rootless", "worker")] {
        let view = s.get("/api/models").await;
        let (code, view) =
            put(s, "projects", role, json!({"project": project, "value": pick("claude-2", OPUS), "rev": rev(&view)}))
                .await;
        assert_eq!(code, 200, "{project}: {view}");
        assert_eq!(
            said(&target(&view, &format!("project:{project}"))[role]["effective"]),
            (Some("user project override"), Some("claude-2"), Some(OPUS))
        );
    }
    assert_eq!(inspan_config(s), pools, "no save touches the pools");
    assert_eq!(s.get("/api/models").await["pools"], pool_view, "pool membership is unchanged");
}

#[tokio::test]
async fn launch_override_routes_accept_positional_edits() {
    let Some(s) = fixture().await else { return };
    for (kind, key) in [("repos", "acme/widgets"), ("projects", "p-second")] {
        let view = s.get("/api/models").await;
        let body = json!([key, pick("claudeAgent", HAIKU), rev(&view), view["modelsSession"]]);
        let (code, reply) = put(&s, kind, "worker", body).await;
        assert_eq!(code, 200, "{kind}: {reply}");
        assert_eq!(read_workflow_config(&s.h)[kind][key]["models"]["worker"], saved("claudeAgent", HAIKU));
    }
}

#[tokio::test]
async fn launch_override_routes_refuse_bad_input_and_stale_edits() {
    let Some(s) = fixture().await else { return };
    let s = &s;
    let saved = json!({"version": 1, "projects": {"p-second": {"models": {"worker": spec("claudeAgent", HAIKU)}}}});
    write_workflow_config(&s.h, saved.clone());
    let r = rev(&s.get("/api/models").await);

    let refusals = [
        (
            "projects",
            "reviewer",
            json!({"project": "p-second", "value": pick("claudeAgent", OPUS), "rev": r}),
            "is not a launch role",
        ),
        (
            "repos",
            "ticket",
            json!({"repo": "widgets", "value": pick("claudeAgent", OPUS), "rev": r}),
            "is not a repository",
        ),
        (
            "projects",
            "ticket",
            json!({"project": "p second", "value": pick("claudeAgent", OPUS), "rev": r}),
            "is not a T3 project id",
        ),
        (
            "projects",
            "ticket",
            json!({"project": "p-unknown", "value": pick("claudeAgent", OPUS), "rev": r}),
            "is not a T3 project",
        ),
        (
            "projects",
            "ticket",
            json!({"project": "p-second", "value": pick("claudeAgent", "claude-missing"), "rev": r}),
            "claude-missing",
        ),
        ("repos", "worker", json!({"repo": "acme/widgets", "value": pick("claude-off", OPUS), "rev": r}), "claude-off"),
        (
            "repos",
            "worker",
            json!({"repo": "acme/widgets", "value": {"mode": "pool", "pool": "nope"}, "rev": r}),
            "nope",
        ),
        (
            "repos",
            "worker",
            json!({"repo": "acme/widgets", "value": {"mode": "model", "model": OPUS}, "rev": r}),
            "provider instance is required",
        ),
        ("repos", "worker", json!({"repo": "acme/widgets", "value": pick("claudeAgent", OPUS)}), "rev"),
        (
            "repos",
            "worker",
            json!({"repo": "acme/widgets", "value": pick("claudeAgent", OPUS), "rev": r, "role": "x"}),
            "unknown field",
        ),
        ("repos", "worker", json!({"repo": "acme/widgets", "value": {"model": OPUS}, "rev": r}), "mode"),
        (
            "projects",
            "worker",
            json!({"project": "p-second", "value": {"mode": "pool", "pool": "opus", "x": 1}, "rev": r}),
            "unknown field",
        ),
        (
            "repos",
            "ticket",
            json!({"repo": "acme/widgets", "value": pick("claude-2", SONNET), "rev": r}),
            "no default effort",
        ),
    ];
    for (kind, role, body, want) in refusals {
        let (code, reply) = put(s, kind, role, body.clone()).await;
        assert_eq!(code, 400, "{body}: {reply}");
        assert!(reply["error"].as_str().unwrap().contains(want), "{body}: {reply}");
    }
    for (kind, field, key) in [("repos", "repo", "acme/widgets"), ("projects", "project", "p-second")] {
        for (revision, expected) in [(r + 1, 409), (r, 400)] {
            let raw =
                format!(r#"{{"{field}":"{key}","value":{{"$serde_json::private::RawValue":"bad"}},"rev":{revision}}}"#);
            let reply = s.put_raw(&format!("/api/models/{kind}/ticket"), &raw, &s.csrf()).await;
            assert_eq!(reply.status().as_u16(), expected, "{kind} must check the revision before the value");
        }
    }
    let twice = format!(
        r#"{{"repo": "acme/widgets", "value": {{"mode": "model", "provider": "claudeAgent", "model": "claude-missing", "model": "{OPUS}"}}, "rev": {r}}}"#
    );
    let reply = s.put_raw("/api/models/repos/ticket", &twice, &s.csrf()).await;
    assert_eq!(
        reply.status().as_u16(),
        400,
        "a value that names a key twice is refused, as PUT /api/models/ticket does"
    );
    assert_eq!(read_workflow_config(&s.h), saved, "a refused save writes nothing");

    let body = json!({"project": "p-second", "value": pick("claudeAgent", OPUS), "rev": r + 1});
    let (code, reply) = put(s, "projects", "ticket", body).await;
    assert_eq!(code, 409, "{reply}");
    assert!(reply["error"].as_str().unwrap().contains("changed since Settings loaded it"), "{reply}");
    let (code, _) = clear(s, "projects", "worker", json!({"project": "p-second", "rev": r.wrapping_sub(1)})).await;
    assert_eq!(code, 409);
    let body =
        json!({"project": "p-second", "value": pick("claudeAgent", OPUS), "rev": r, "session": "an earlier run"});
    let (code, _) = put(s, "projects", "ticket", body).await;
    assert_eq!(code, 409, "a revision from another service run is stale");
    let body = json!({"project": "p-unknown", "value": pick("claudeAgent", "claude-missing"), "rev": r + 1});
    let (code, _) = put(s, "projects", "ticket", body).await;
    assert_eq!(code, 409, "a stale edit is reported before what is wrong with it");
    assert_eq!(read_workflow_config(&s.h), saved);

    let outside = json!({"version": 1, "projects": {"p-second": {"models": {"worker": spec("claude-2", HAIKU)}}}});
    write_workflow_config(&s.h, outside.clone());
    let body = json!({"project": "p-second", "value": pick("claudeAgent", "claude-missing"), "rev": r});
    let (code, reply) = put(s, "projects", "ticket", body).await;
    assert_eq!(code, 409, "an outside edit is a stale edit before the value is checked: {reply}");
    let body = json!({"repo": "acme/widgets", "value": {"model": OPUS}, "rev": r});
    let (code, reply) = put(s, "repos", "ticket", body).await;
    assert_eq!(code, 409, "and before the value is read: {reply}");
    let (code, reply) = clear(s, "projects", "worker", json!({"project": "p-second", "rev": r})).await;
    assert_eq!(code, 409, "an edit made outside the board makes the revision stale: {reply}");
    assert_eq!(read_workflow_config(&s.h), outside);
    let fresh = s.get("/api/models").await;
    assert!(rev(&fresh) > r, "the view reports a revision that has seen the outside edit");
    let (code, reply) = clear(s, "projects", "worker", json!({"project": "p-second", "rev": rev(&fresh)})).await;
    assert_eq!(code, 200, "{reply}");
    assert_eq!(read_workflow_config(&s.h), json!({"version": 1}));

    write_workflow_config(
        &s.h,
        json!({"version": 1, "projects": {"p-second": {"models": {"ticket": {"model": HAIKU, "note": "private"}}}}}),
    );
    let view = s.get("/api/models").await;
    let second = target(&view, "project:p-second");
    assert_eq!(second["ticket"]["personal"], Value::Null, "a saved value the checks refuse is not served: {second}");
    assert_eq!(
        (second["ticket"]["saved"].as_bool(), second["overridden"].as_bool()),
        (Some(true), Some(true)),
        "but the role still counts as saved, so it can be cleared: {second}"
    );
    assert!(!view["launchOverrides"].to_string().contains("private"), "{}", view["launchOverrides"]);
    assert!(second["problems"][0].as_str().unwrap().contains(r#"projects["p-second"].models.ticket"#), "{second}");

    write_workflow_config(&s.h, json!({"version": 1, "projects": {"p-second": {"models": "haiku"}}}));
    let view = s.get("/api/models").await;
    let problems = target(&view, "project:p-second")["problems"].clone();
    assert!(problems[0].as_str().unwrap().contains(r#"projects["p-second"].models"#), "{problems}");
    let (code, reply) = put(
        s,
        "projects",
        "ticket",
        json!({"project": "p-second", "value": pick("claudeAgent", OPUS), "rev": rev(&view)}),
    )
    .await;
    assert_eq!(code, 400, "{reply}");
    assert!(reply["error"].as_str().unwrap().contains("fix it in the file first"), "{reply}");
    let (code, reply) = put(
        s,
        "repos",
        "ticket",
        json!({"repo": "acme/widgets", "value": pick("claudeAgent", OPUS), "rev": rev(&view)}),
    )
    .await;
    assert_eq!(code, 200, "a broken entry elsewhere does not block another save: {reply}");
}

#[tokio::test]
async fn an_override_on_an_instance_without_efforts_does_not_take_the_lower_effort() {
    let Some(s) = fixture().await else { return };
    let mut plain = provider("plain", "claudeAgent", &[OPUS]);
    plain["models"][0]["options"] = json!([]);
    s.h.fake.set_providers(vec![provider("claudeAgent", "claudeAgent", &[OPUS]), plain]);
    write_workflow_config(
        &s.h,
        json!({"models": {"worker": {"provider": "claudeAgent", "model": OPUS, "effort": "high"}}}),
    );
    let view = s.get("/api/models").await;
    let (code, view) =
        put(&s, "repos", "ticket", json!({"repo": "acme/widgets", "value": pick("plain", OPUS), "rev": rev(&view)}))
            .await;
    assert_eq!(code, 200, "{view}");
    let (code, view) =
        put(&s, "projects", "worker", json!({"project": "p-widgets", "value": pick("plain", OPUS), "rev": rev(&view)}))
            .await;
    assert_eq!(code, 200, "{view}");
    let widgets = target(&view, "project:p-widgets");
    for role in ["ticket", "worker"] {
        let choice = &widgets[role]["effective"];
        assert_eq!(choice["error"], Value::Null, "{choice}");
        assert_eq!(choice["instanceId"], "plain");
        assert_eq!(choice["effort"], Value::Null);
    }
    let launched =
        result(&s.h.exec("async () => wf.launchTicket({issue: 'acme/widgets#1', project: 'p-widgets'})").await);
    assert_eq!(launched["instanceId"], "plain", "{launched}");
    assert_eq!(launched["model"], OPUS);
}
