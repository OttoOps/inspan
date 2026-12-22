use std::collections::BTreeMap;

use inspan::config::Config;
use inspan::decide::{Decide, DecideError, DecisionProvider, DecisionsConfig, Query, Verdict};
use inspan::field;
use inspan::typesafe::{Ask, Client, Question};
use serde_json::json;

use crate::common::H;
use crate::typesafe::{MARKER, enabled, key_file, noul_answer, ok, start};

const ALL: [DecisionProvider; 3] = [DecisionProvider::Off, DecisionProvider::Typesafe, DecisionProvider::Unridden];

fn ask() -> Decide {
    let query = Query::Noul { instructions: Some(json!("Is it billing?")), yes: None, no: None };
    Decide {
        state: json!("private state text"),
        questions: BTreeMap::from([("private_question".to_string(), query)]),
        rubric: "activity-1".into(),
        deadline: None,
    }
}

fn with(dir: &std::path::Path, provider: Option<DecisionProvider>) -> Config {
    Config {
        typesafe: enabled(dir),
        decisions: DecisionsConfig { provider, ..DecisionsConfig::default() },
        ..Config::default()
    }
}

#[test]
fn a_fresh_config_is_off_and_an_upgrade_follows_the_typesafe_switch() {
    assert_eq!(Config::default().decisions.provider, None);
    assert_eq!(Config::default().decision_provider(), DecisionProvider::Off);
    let upgraded = Config::from_value(json!({ "typesafe": { "enabled": true } })).unwrap();
    assert_eq!(upgraded.decisions.provider, None);
    assert_eq!(upgraded.decision_provider(), DecisionProvider::Typesafe);
    let off = Config::from_value(json!({ "typesafe": { "enabled": false, "sandbox": true } })).unwrap();
    assert_eq!(off.decision_provider(), DecisionProvider::Off);
}

#[test]
fn the_config_file_round_trips_every_provider() {
    for provider in ALL {
        let name = provider.as_str();
        let typesafe = json!({ "enabled": true, "sandbox": true });
        let config = Config::from_value(json!({ "decisions": { "provider": name }, "typesafe": typesafe })).unwrap();
        assert_eq!(config.decisions.provider, Some(provider));
        assert_eq!(config.decision_provider(), provider);
        assert!(config.typesafe.enabled && config.typesafe.sandbox, "the TypeSafe switches stay as they were");
        let shown = serde_json::to_value(&config).unwrap();
        assert_eq!(
            shown["decisions"],
            json!({ "provider": name, "activity": false, "replies": false, "ask": false, "launch": false, "glance": false })
        );
        assert_eq!(Config::from_value(shown).unwrap().decisions, config.decisions);
    }
    let null = Config::from_value(json!({ "decisions": { "provider": null }, "typesafe": { "enabled": true } }));
    assert_eq!(null.unwrap().decision_provider(), DecisionProvider::Typesafe, "null follows TypeSafe like unset");
    let unset = serde_json::to_value(Config::default()).unwrap();
    assert_eq!(
        unset["decisions"],
        json!({ "activity": false, "replies": false, "ask": false, "launch": false, "glance": false }),
        "an unset provider stays unset"
    );
    assert!(!Config::default().decisions.activity, "activity labeling defaults to off");
    assert!(!Config::default().decisions.replies, "the card reply check defaults to off");
    assert!(!Config::default().decisions.ask, "local Ask answers default to off");
    assert!(!Config::default().decisions.launch, "Launch suggestions default to off");
    assert!(!Config::default().decisions.glance, "Glance judgments default to off");
    let older = json!({ "decisions": { "provider": "typesafe", "activity": true, "launch": true } });
    let older = Config::from_value(older).unwrap().decisions;
    assert!(older.activity && older.launch && !older.glance, "a config from before the setting still loads");
    let run = json!({ "server": "python", "device": "GPU-1a2b", "launcher": ["lane", "--"], "timeoutSecs": 5 });
    let config = Config::from_value(json!({ "decisions": { "provider": "unridden", "unridden": run } })).unwrap();
    assert_eq!(config.decisions.unridden.server, Some(inspan::unridden_run::UnriddenServer::Python));
    assert_eq!(config.decisions.unridden.effective_server(), inspan::unridden_run::UnriddenServer::Python);
    assert_eq!(config.decisions.unridden.device, "GPU-1a2b");
    assert_eq!(config.decisions.unridden.startup_timeout_secs, 600, "an unset field keeps its default");
    let shown = serde_json::to_value(&config).unwrap();
    assert_eq!(shown["decisions"]["unridden"]["server"], json!("python"));
    assert_eq!(shown["decisions"]["unridden"]["launcher"], json!(["lane", "--"]));
    assert_eq!(Config::from_value(shown).unwrap().decisions, config.decisions);
    let linked =
        Config::from_value(json!({ "decisions": { "provider": "unridden", "unridden": { "server": "linked" } } }))
            .unwrap();
    assert_eq!(linked.decisions.unridden.server, Some(inspan::unridden_run::UnriddenServer::Linked));
    assert_eq!(
        linked.decisions.unridden.effective_server(),
        if inspan::unridden_run::UnriddenServer::linked_available() {
            inspan::unridden_run::UnriddenServer::Linked
        } else {
            inspan::unridden_run::UnriddenServer::Python
        }
    );
}

#[test]
fn an_unknown_provider_or_key_is_refused_at_its_field() {
    for (file, at) in [
        (json!({ "decisions": { "provider": "hosted" } }), "decisions.provider"),
        (json!({ "decisions": { "provider": true } }), "decisions.provider"),
        (json!({ "decisions": { "providers": "off" } }), "decisions.providers"),
        (json!({ "decisions": { "glances": true } }), "decisions.glances"),
        (json!({ "decisions": { "glance": "on" } }), "decisions.glance"),
        (json!({ "decisions": "off" }), "decisions"),
        (json!({ "decisions": ["unridden"] }), "decisions"),
        (json!({ "decisions": { "unridden": { "server": "native" } } }), "decisions.unridden.server"),
        (json!({ "decisions": { "unridden": { "server": null } } }), "decisions.unridden.server"),
        (json!({ "decisions": { "unridden": { "device": "cuda:0" } } }), "decisions.unridden.device"),
        (json!({ "decisions": { "unridden": { "launcher": [""] } } }), "decisions.unridden.launcher"),
        (json!({ "decisions": { "unridden": { "timeoutSecs": 0 } } }), "decisions.unridden.timeoutSecs"),
        (json!({ "decisions": { "unridden": { "gpu": 1 } } }), "decisions.unridden.gpu"),
    ] {
        let e = Config::from_value(file.clone()).expect_err("refused");
        assert_eq!(field::of(&e), at, "{file} {e:#}");
    }
}

#[tokio::test]
async fn settings_save_and_read_back_every_provider() {
    let h = H::new();
    let path = h.dir.path().join("inspan-config.json");
    for provider in ALL {
        let revision = h.app.wf.settings().await.unwrap().revision;
        let file = json!({ "decisions": { "provider": provider.as_str() }, "typesafe": { "enabled": true } });
        let body = json!({ "revision": revision, "file": file });
        let saved = h.app.wf.save_settings(serde_json::from_value(body).unwrap()).await.unwrap();
        assert_eq!(saved.restart, Some(Vec::new()), "a change applies on save");
        let view = h.app.wf.settings().await.unwrap();
        assert_eq!(view.file.unwrap()["decisions"]["provider"], provider.as_str());
        assert_eq!(view.values.unwrap()["decisions"]["provider"], provider.as_str());
        assert_eq!(view.running["decisions"]["provider"], provider.as_str());
        assert_eq!(h.app.wf.config().decision_provider(), provider);
        assert_eq!(Config::load(&path).unwrap().decisions.provider, Some(provider));
    }
    let revision = h.app.wf.settings().await.unwrap().revision;
    let body = json!({ "revision": revision, "file": { "typesafe": { "enabled": true } } });
    h.app.wf.save_settings(serde_json::from_value(body).unwrap()).await.unwrap();
    let view = h.app.wf.settings().await.unwrap();
    assert_eq!(
        view.defaults["decisions"],
        json!({ "activity": false, "replies": false, "ask": false, "launch": false, "glance": false }),
        "the built-in default leaves the provider to follow TypeSafe and keeps activity, replies, local Ask answers and Launch suggestions off"
    );
    assert!(view.file.unwrap().get("decisions").is_none());
    assert_eq!(view.values.unwrap()["decisions"]["provider"], "typesafe", "values match inspan config get");
    assert_eq!(view.running["decisions"]["provider"], "typesafe");
}

#[tokio::test]
async fn settings_refuse_a_decisions_section_that_is_not_an_object() {
    let h = H::new();
    let path = h.dir.path().join("inspan-config.json");
    for decisions in [json!(["unridden"]), json!("unridden"), json!({ "provider": "local" })] {
        let revision = h.app.wf.settings().await.unwrap().revision;
        let file = json!({ "decisions": decisions, "typesafe": { "enabled": true } });
        let body = json!({ "revision": revision, "file": file });
        assert!(h.app.wf.save_settings(serde_json::from_value(body).unwrap()).await.is_err(), "{decisions}");
        assert!(!path.exists(), "nothing was written for {decisions}");
    }
    std::fs::write(&path, json!({ "decisions": ["unridden"], "typesafe": { "enabled": true } }).to_string()).unwrap();
    let view = h.app.wf.settings().await.unwrap();
    assert_eq!(view.errors[0].field, "decisions");
    assert!(view.values.is_none());
}

#[tokio::test]
async fn a_typesafe_decision_sends_the_same_request_and_records_its_rubric() {
    for provider in [Some(DecisionProvider::Typesafe), None] {
        let dir = tempfile::tempdir().unwrap();
        let h = H::build(Vec::new(), with(dir.path(), provider));
        let (mock, base) = start(vec![ok(noul_answer())]).await;
        h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
        let before = h.fake.calls();

        let decided = h.app.wf.decide(ask()).await.unwrap();
        assert_eq!(decided.answers["private_question"], Verdict::Noul { noul: 0.98 });
        assert_eq!(decided.key.provider, "typesafe");
        assert_eq!(decided.key.model, "jev-1.16.0");
        assert_eq!((decided.key.weights.as_deref(), decided.key.rubric.as_str()), (None, "activity-1"));
        assert_eq!(mock.requests(), 1);
        let (headers, sent) = mock.first();
        assert_eq!(
            sent,
            json!({
                "model": "jev-1.16.0",
                "state": "private state text",
                "questions": { "private_question": { "type": "noul", "instructions": "Is it billing?" } }
            })
        );
        assert!(headers.get("authorization").is_some_and(|v| v.to_str().unwrap().ends_with(MARKER)));
        assert_eq!(h.fake.calls(), before, "no T3 call");

        let usage = h.app.wf.api_usage("typesafe", None).unwrap();
        assert_eq!(usage.calls, 1);
        assert_eq!(usage.rubrics, [("activity-1".to_string(), 1)].into());
        let calls = h.app.store.api_calls("typesafe", None).unwrap();
        assert_eq!((calls[0].weights.as_deref(), calls[0].rubric.as_deref()), (None, Some("activity-1")));
    }
}

#[tokio::test]
async fn unridden_with_a_hosted_key_reports_unavailable_and_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = with(dir.path(), Some(DecisionProvider::Unridden));
    config.typesafe.sandbox = true;
    let h = H::build(Vec::new(), config);
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    let client = h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    let before = h.fake.calls();

    let e = h.app.wf.decide(ask()).await.unwrap_err();
    assert!(matches!(&e, DecideError::Unavailable { reason } if reason.contains("not installed")), "{e:?}");
    assert_eq!(e.code(), "unavailable");
    assert!(!format!("{e} {e:?}").contains(MARKER));
    assert_eq!(client.asked(), 0, "the hosted client, which alone reads the key, was never asked");
    assert_eq!(mock.requests(), 0, "zero hosted requests");
    assert_eq!(h.app.wf.api_usage("typesafe", None).unwrap().calls, 0);
    assert_eq!(h.fake.calls(), before, "no T3 call");

    let question = Question::Noul { instructions: None, criteria: None };
    let questions = BTreeMap::from([("private_question".to_string(), question)]);
    let explicit = Ask { state: json!("s"), questions, ..Ask::default() };
    h.app.wf.typesafe_ask(explicit).await.unwrap();
    assert_eq!(mock.requests(), 1, "an explicit TypeSafe call still goes to TypeSafe");
}

#[tokio::test]
async fn off_decides_nothing_even_with_typesafe_on() {
    let dir = tempfile::tempdir().unwrap();
    let h = H::build(Vec::new(), with(dir.path(), Some(DecisionProvider::Off)));
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    let client = h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    assert_eq!(h.app.wf.decide(ask()).await, Err(DecideError::Off));
    assert_eq!((client.asked(), mock.requests()), (0, 0));
    assert_eq!(h.app.wf.api_usage("typesafe", None).unwrap().calls, 0);
}

#[tokio::test]
async fn a_rubric_that_could_carry_content_is_refused_before_any_provider() {
    let dir = tempfile::tempdir().unwrap();
    let h = H::build(Vec::new(), with(dir.path(), Some(DecisionProvider::Typesafe)));
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    let e = h.app.wf.decide(Decide { rubric: "Is it billing?".into(), ..ask() }).await.unwrap_err();
    assert_eq!(e.code(), "invalid");
    assert_eq!(mock.requests(), 0);
}

#[tokio::test]
async fn a_reload_switches_the_provider_in_place() {
    let h = H::new();
    let (mock, base) = start(vec![ok(noul_answer())]).await;
    h.app.wf.set_typesafe_client(Client::with_endpoint(&base));
    assert_eq!(h.app.wf.decide(ask()).await, Err(DecideError::Off));
    let path = h.dir.path().join("inspan-config.json");
    let typesafe = json!({ "enabled": true, "apiKey": key_file(h.dir.path()) });
    std::fs::write(&path, json!({ "typesafe": typesafe.clone(), "decisions": { "provider": "unridden" } }).to_string())
        .unwrap();
    h.app.wf.reload_config().await.unwrap();
    assert_eq!(h.app.wf.decide(ask()).await.unwrap_err().code(), "unavailable");
    std::fs::write(&path, json!({ "typesafe": typesafe }).to_string()).unwrap();
    h.app.wf.reload_config().await.unwrap();
    h.app.wf.decide(ask()).await.unwrap();
    assert_eq!(mock.requests(), 1);
}
