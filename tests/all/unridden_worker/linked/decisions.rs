//! Asks a Sidepull release the examples in `tests/fixtures/decision-check.json` through Inspan's own prompts, worker
//! and limits, and compares what Inspan would do with what it did on another release. `docs/src/unridden-checks.md`
//! says how to record a release.

use std::collections::BTreeSet;
use std::fmt::Write;

use inspan::activity;
use inspan::ask_local::{self, Reach};
use inspan::decide::{Decision, FixedRubric, Scores};
use inspan::unridden::{Manager, RealHost};
use inspan::wf::Wf;
use serde::{Deserialize, Serialize};

use super::*;

const PATIENCE: Duration = Duration::from_secs(300);
const NEAR: f64 = 0.1;
const LAUNCHER: &str = r#"shift; exec "$0" "$@""#;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Examples {
    source: String,
    ask: Vec<Example>,
    activity: Vec<Example>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Example {
    id: String,
    text: String,
    allow: Vec<String>,
    #[serde(default)]
    may_abstain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    Fine,
    Missed,
    Wrong,
}

impl Example {
    fn standing(&self, sample: &Sample) -> Standing {
        match &sample.outcome {
            Some(outcome) if self.allow.contains(outcome) => Standing::Fine,
            Some(_) => Standing::Wrong,
            None if self.may_abstain => Standing::Fine,
            None => Standing::Missed,
        }
    }

    fn worst(&self, samples: &[Sample]) -> Standing {
        samples.iter().map(|sample| self.standing(sample)).max().unwrap()
    }

    fn wrong<'s>(&self, samples: &'s [Sample]) -> BTreeSet<&'s str> {
        let wrong = samples.iter().filter(|sample| self.standing(sample) == Standing::Wrong);
        wrong.filter_map(|sample| sample.outcome.as_deref()).collect()
    }
}

/// What one release decided, with the scores behind each decision.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    sidepull: String,
    commit: String,
    recorded: String,
    /// Sidepull before 0.10.0 puts this date in Glimmer's prompt, so it can move a score. It isn't in [`Setup`]
    /// because two releases are rarely recorded with the same one.
    date: String,
    setup: Setup,
    answers: BTreeMap<String, Vec<Sample>>,
}

/// Everything but the release that can move a score. Two records compare only when these are equal.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Setup {
    examples: String,
    questions: String,
    limits: BTreeMap<String, Scores>,
    model: String,
    weights: String,
    flavor: String,
    device: String,
    context_tokens: u32,
    threads: usize,
}

/// One answered example. `outcome` is what Inspan would act on, and `reason` why it wouldn't act.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Sample {
    outcome: Option<String>,
    reason: Option<String>,
    answers: BTreeMap<String, Answer>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    choice: String,
    scores: Scores,
    probabilities: BTreeMap<String, f64>,
}

impl std::fmt::Display for Sample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = self.outcome.as_ref().or(self.reason.as_ref()).unwrap();
        write!(f, "{what}")?;
        for (question, Answer { choice, scores, .. }) in &self.answers {
            let Scores { confidence, top, margin } = scores;
            write!(f, ", {question} {choice} (confidence {confidence:.4}, top {top:.4}, margin {margin:.4})")?;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
struct Report {
    failures: BTreeMap<String, String>,
    changed: BTreeMap<String, String>,
    unchanged_errors: BTreeSet<String>,
    near: BTreeSet<String>,
    largest_move: f64,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (title, lines) in [("FAILED", &self.failures), ("Changed, and allowed to", &self.changed)] {
            writeln!(f, "{title}: {}", lines.len())?;
            lines.iter().try_for_each(|(id, line)| writeln!(f, "  {id}: {line}"))?;
        }
        writeln!(
            f,
            "No better or worse than a baseline that was already wrong or unsure: {:?}",
            self.unchanged_errors
        )?;
        writeln!(f, "Within {NEAR} of a limit: {:?}", self.near)?;
        writeln!(f, "Largest change in a probability: {:.4}", self.largest_move)
    }
}

fn examples() -> Examples {
    serde_json::from_str(include_str!("../../../fixtures/decision-check.json")).unwrap()
}

fn digest_of(value: &impl Serialize) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(serde_json::to_vec(value).unwrap()).iter().map(|b| format!("{b:02x}")).collect()
}

fn questions() -> Value {
    json!([
        ask_local::build_query("", PATIENCE).questions,
        activity::build_query("", activity::RUBRIC, PATIENCE).questions,
        inspan::unridden_prepared::question_for_test(),
    ])
}

fn limits(group: &str) -> Scores {
    if group == "ask" { ask_local::LIMITS } else { activity::LIMITS }
}

fn every_limit() -> BTreeMap<String, Scores> {
    ["ask", "activity"].map(|group| (group.to_string(), limits(group))).into()
}

fn example<'e>(cases: &'e Examples, key: &str) -> Option<&'e Example> {
    let (group, id) = key.split_once('/')?;
    let group = match group {
        "ask" => &cases.ask,
        "activity" | "activity-prepared" => &cases.activity,
        _ => return None,
    };
    group.iter().find(|e| e.id == id)
}

fn compare(cases: &Examples, old: &Record, new: &Record) -> Result<Report, String> {
    if old.setup != new.setup {
        return Err(format!("the records have different setups:\n{:#?}\n{:#?}", old.setup, new.setup));
    }
    let Setup { examples, questions: asked, limits: used, .. } = &old.setup;
    if (examples, asked, used) != (&digest_of(cases), &digest_of(&questions()), &every_limit()) {
        return Err("the records have other examples, questions or limits than this build".into());
    }
    let asked = |r: &Record| r.answers.iter().map(|(key, s)| (key.clone(), s.len())).collect::<BTreeMap<_, _>>();
    if asked(old) != asked(new) || asked(old).values().any(|n| *n == 0) {
        return Err("the records don't answer the same examples the same number of times".into());
    }
    let group = |name: &str, of: &[Example]| of.iter().map(|e| format!("{name}/{}", e.id)).collect::<BTreeSet<_>>();
    let mut every = group("ask", &cases.ask);
    every.extend(group("activity", &cases.activity));
    let answered: BTreeSet<String> = old.answers.keys().cloned().collect();
    if answered != every {
        every.extend(group("activity-prepared", &cases.activity));
        if answered != every {
            return Err("the records don't answer every example".into());
        }
    }

    let mut report = Report::default();
    for (key, after) in &new.answers {
        let (example, before) = (example(cases, key).unwrap(), &old.answers[key]);
        let show = |samples: &[Sample]| {
            let mut said: Vec<String> = samples.iter().map(ToString::to_string).collect();
            said.dedup();
            said.join(" | ")
        };
        let line = || format!("{:?} was {}; now {}", example.text, show(before), show(after));
        let outcomes = |samples: &[Sample]| samples.iter().map(|s| s.outcome.clone()).collect::<Vec<_>>();
        let (was, is) = (example.worst(before), example.worst(after));
        if is > was || !example.wrong(after).is_subset(&example.wrong(before)) {
            report.failures.insert(key.clone(), line());
        } else {
            if outcomes(before) != outcomes(after) {
                report.changed.insert(key.clone(), line());
            }
            if is != Standing::Fine {
                report.unchanged_errors.insert(key.clone());
            }
        }
        let limits = limits(key.split_once('/').unwrap().0);
        for answer in before.iter().chain(after).flat_map(|s| s.answers.values()) {
            let Scores { confidence, top, margin } = answer.scores;
            let room = (confidence - limits.confidence).min(top - limits.top).min(margin - limits.margin);
            if room.abs() <= NEAR {
                report.near.insert(key.clone());
            }
        }
        for (a, b) in before.iter().zip(after) {
            for (question, answer) in &a.answers {
                for (option, p) in &answer.probabilities {
                    let moved = (p - b.answers[question].probabilities[option]).abs();
                    report.largest_move = report.largest_move.max(moved);
                }
            }
        }
    }
    Ok(report)
}

fn sample(decision: &Decision, outcome: Result<String, &str>) -> Sample {
    let answers = decision.answers.iter().map(|(question, verdict)| {
        let Verdict::Choice { probabilities, .. } = verdict else { panic!("{question} got {verdict:?}") };
        let (choice, scores) = verdict.choice().unwrap();
        (question.clone(), Answer { choice: choice.into(), scores, probabilities: probabilities.clone() })
    });
    let (outcome, reason) = match outcome {
        Ok(outcome) => (Some(outcome), None),
        Err(reason) => (None, Some(reason.into())),
    };
    Sample { outcome, reason, answers: answers.collect() }
}

fn ask_sample(decision: &Decision) -> Sample {
    let outcome = match ask_local::classify(decision) {
        Ok((intent, Reach::Board)) => Ok(format!("{}/board", intent.as_str())),
        Ok((intent, Reach::Named)) => Ok(format!("{}/named", intent.as_str())),
        Err(why) => Err(why.as_str()),
    };
    sample(decision, outcome)
}

fn activity_sample(decision: &Decision) -> Sample {
    let label = activity::decide_label(decision).map(|label| label.as_str().to_string());
    sample(decision, label.ok_or("no label"))
}

async fn record(wf: &Wf, commit: &str, cases: &Examples, passes: usize) -> Record {
    let date = local_date();
    let manager = wf.unridden().unwrap();
    let (worker, installed) = (manager.worker(), manager.installed().unwrap());
    let mut answers = BTreeMap::<String, Vec<Sample>>::new();
    let mut keep = |group: &str, example: &Example, sample: Sample| {
        answers.entry(format!("{group}/{}", example.id)).or_default().push(sample);
    };
    for _ in 0..passes {
        for e in &cases.ask {
            let decision = wf.decide_fixed_for_test(FixedRubric::Ask, &e.text, PATIENCE).await.unwrap();
            keep("ask", e, ask_sample(&decision));
        }
        for e in &cases.activity {
            let decision = wf.decide(activity::build_query(&e.text, activity::RUBRIC, PATIENCE)).await.unwrap();
            assert_eq!(decision.key.rubric, activity::RUBRIC);
            keep("activity", e, activity_sample(&decision));
        }
        for e in &cases.activity {
            let decision = wf.decide_fixed_for_test(FixedRubric::Activity, &e.text, PATIENCE).await.unwrap();
            if !decision.key.rubric.starts_with("activity-p1-") {
                break;
            }
            keep("activity-prepared", e, activity_sample(&decision));
        }
    }
    assert_eq!(date, local_date(), "the date changed during the recording, so record again");
    Record {
        sidepull: installed.version,
        commit: commit.into(),
        recorded: jiff::Timestamp::now().to_string(),
        date,
        setup: Setup {
            examples: digest_of(cases),
            questions: digest_of(&questions()),
            limits: every_limit(),
            model: installed.api_model,
            weights: installed.weights,
            flavor: installed.flavor.as_str().into(),
            device: worker.device.unwrap(),
            context_tokens: worker.limits.unwrap().context_tokens,
            threads: wf.unridden_run_config().worker_threads(),
        },
        answers,
    }
}

/// The local date the C library gives a worker started now.
fn local_date() -> String {
    let now = libc::time_t::from(jiff::Timestamp::now().as_second());
    // SAFETY: every field of `tm` is valid when zeroed, and localtime_r writes only to this local variable.
    let day = unsafe {
        let mut day: libc::tm = std::mem::zeroed();
        assert!(!libc::localtime_r(&now, &mut day).is_null());
        day
    };
    format!("{:04}-{:02}-{:02}", day.tm_year + 1900, day.tm_mon + 1, day.tm_mday)
}

fn read(path: &str) -> Record {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}, as docs/src/unridden-checks.md says"))
}

/// Installs the pinned release under a folder of its own, asks it every example and writes the record.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "installs and runs a real model: docs/src/unridden-checks.md says how"]
async fn record_the_pinned_release() {
    let (root, out) = (PathBuf::from(env("INSPAN_DECISIONS_ROOT")), env("INSPAN_DECISIONS_OUT"));
    assert!(
        std::env::var_os("TZ").is_none(),
        "unset TZ: the worker doesn't get it, so the recorded date could be wrong"
    );
    let ours = root.join("decision-check");
    std::fs::create_dir_all(&root).unwrap();
    let empty = std::fs::read_dir(&root).unwrap().next().is_none();
    assert!(empty || ours.exists(), "INSPAN_DECISIONS_ROOT must be a new folder, never the one Inspan's Local uses");
    std::fs::write(ours, "").unwrap();
    let run = UnriddenRunConfig {
        prepared_activity: true,
        device: env("INSPAN_DECISIONS_DEVICE"),
        launcher: vec!["/bin/sh".into(), "-c".into(), LAUNCHER.into(), env!("CARGO_BIN_EXE_inspan").into()],
        timeout_secs: PATIENCE.as_secs(),
        threads: std::env::var("INSPAN_DECISIONS_THREADS").ok().map(|n| {
            let threads = n.parse().ok().filter(|n| (1..=256).contains(n));
            threads.expect("INSPAN_DECISIONS_THREADS must be 1 to 256")
        }),
        ..UnriddenRunConfig::default()
    };
    let keys = tempfile::tempdir().unwrap();
    let h = crate::common::H::build(Vec::new(), local(keys.path(), run.clone(), false));
    let pins = Manifest::pinned();
    let commit = pins.linked.commit.clone();
    h.app.wf.set_unridden(Manager::with(root, pins, Arc::new(RealHost)));
    let manager = h.app.wf.unridden().unwrap();
    manager.install(&env("INSPAN_DECISIONS_MODEL"), Some(&env("INSPAN_DECISIONS_QUANT"))).await.unwrap();
    let job = manager.wait().await.unwrap();
    assert_eq!(job.stage, JobStage::Done, "{:?}", job.error);
    manager.start_worker(&run).await;
    let deadline = Instant::now() + Duration::from_secs(run.startup_timeout_secs);
    while manager.worker().state != WorkerState::Ready {
        let view = manager.worker();
        assert!(view.state != WorkerState::Unavailable && Instant::now() < deadline, "{view:?}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let record = record(&h.app.wf, &commit, &examples(), 2).await;
    manager.shutdown_worker().await;
    std::fs::write(&out, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
    println!("Sidepull {} on {}, dated {}: {out}", record.sidepull, record.setup.device, record.date);
}

#[test]
#[ignore = "compares two records of real releases: docs/src/unridden-checks.md says how"]
fn compare_two_recorded_releases() {
    let (old, new) = (read(&env("INSPAN_DECISIONS_BASELINE")), read(&env("INSPAN_DECISIONS_CANDIDATE")));
    let report = compare(&examples(), &old, &new).unwrap();
    println!("Sidepull {} dated {} to {} dated {}\n{report}", old.sidepull, old.date, new.sidepull, new.date);
    assert!(report.failures.is_empty(), "{} examples got worse", report.failures.len());
}

#[test]
fn the_examples_are_labeled_unique_and_absent_from_the_prompts_and_their_tests() {
    let cases = examples();
    assert!(cases.source.contains("written for this check"));
    let mut seen = BTreeSet::new();
    let known = [
        include_str!("../../../../src/ask_local.rs"),
        include_str!("../../../../src/activity.rs"),
        include_str!("../../../../src/unridden_prepared.rs"),
        include_str!("../../ask_local.rs"),
    ];
    let mut acted = BTreeSet::new();
    for (e, outcomes) in cases
        .ask
        .iter()
        .map(|e| {
            (e, vec!["needsMe/board", "needsMe/named", "failingChecks/board", "failingChecks/named", "capacity/board"])
        })
        .chain(
            cases
                .activity
                .iter()
                .map(|e| (e, vec!["implementation", "testing", "review", "waiting_for_ci", "addressing_feedback"])),
        )
    {
        assert!(seen.insert(&e.id) && seen.insert(&e.text), "{} repeats", e.id);
        assert!(e.allow.iter().all(|o| outcomes.contains(&o.as_str())), "{} allows {:?}", e.id, e.allow);
        assert!(e.may_abstain || !e.allow.is_empty(), "{} allows nothing", e.id);
        assert!(known.iter().all(|source| !source.contains(&e.text)), "{} isn't held out", e.id);
        if !e.may_abstain {
            acted.extend(e.allow.iter().cloned());
        }
    }
    assert_eq!(acted.len(), 10, "every outcome has a clear example: {acted:?}");
    for e in &cases.ask {
        assert!(!ask_local::names_an_action(&e.text), "{} never reaches the model", e.id);
    }
    for e in &cases.activity {
        let sent = activity::prepare_excerpt(&e.text, &|text| text);
        assert_eq!(sent.as_deref(), Some(e.text.as_str()), "{} reaches the model as other text", e.id);
    }
}

type Script = BTreeMap<String, Vec<(&'static str, String, f64)>>;

/// Answers for the fake worker: right on a clear example, right but close to the limits on an unclear one, and
/// "other" or "unclear" where Inspan must not act.
fn script(cases: &Examples) -> Script {
    let mut script = Script::new();
    for e in &cases.ask {
        let sure = if e.may_abstain && !e.allow.is_empty() { 0.84 } else { 0.97 };
        let (intent, scope) = e.allow.first().map_or(("other", "board"), |o| o.split_once('/').unwrap());
        let intent = match intent {
            "needsMe" => "needs_me",
            "failingChecks" => "failing_checks",
            other => other,
        };
        script.insert(e.text.clone(), vec![("intent", intent.into(), sure), ("scope", scope.into(), 0.97)]);
    }
    for e in &cases.activity {
        let sure = if e.may_abstain && !e.allow.is_empty() { 0.65 } else { 0.95 };
        let label =
            e.allow.first().map_or("unclear", |l| activity::ActivityLabel::from_choice(l).unwrap().choice_key());
        script.insert(e.text.clone(), vec![("activity", label.into(), sure)]);
    }
    script
}

fn act_on(dir: &std::path::Path, script: &Script) {
    let mut questions = ask_local::build_query("", PATIENCE).questions;
    questions.extend(activity::build_query("", activity::RUBRIC, PATIENCE).questions);
    let logits = |question: &str, choice: &str, sure: f64| {
        let Query::Choice { criteria, .. } = &questions[question] else { panic!() };
        assert!(criteria.contains_key(choice), "{question} has no {choice}");
        let rest = (1.0 - sure) / (criteria.len() - 1) as f64;
        criteria.keys().map(|option| if option == choice { sure.ln() } else { rest.ln() }).collect::<Vec<_>>()
    };
    let answers: BTreeMap<&str, BTreeMap<&str, Vec<f64>>> = script
        .iter()
        .map(|(text, said)| (text.as_str(), said.iter().map(|(q, choice, p)| (*q, logits(q, choice, *p))).collect()))
        .collect();
    let next = dir.join("control.json.next");
    std::fs::write(&next, json!({ "logits": answers }).to_string()).unwrap();
    std::fs::rename(next, dir.join("control.json")).unwrap();
}

#[tokio::test]
async fn a_release_fails_when_a_decision_crosses_a_limit_it_should_not() {
    let (l, dir) = prepared_with_launcher(LAUNCHER).await;
    ready(&l).await;
    let (cases, wf) = (examples(), &l.f.h.app.wf);
    let text = |key: &str| example(&cases, key).unwrap().text.clone();
    let run = async |changes: &[(&str, &'static str, &str, f64)]| {
        let mut script = script(&cases);
        for (key, question, choice, sure) in changes {
            let said = script.get_mut(&text(key)).unwrap();
            let answer = said.iter_mut().find(|(q, ..)| q == question).unwrap();
            *answer = (question, (*choice).into(), *sure);
        }
        act_on(&dir, &script);
        let record = record(wf, "c", &cases, 1).await;
        let kept: Record = serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap();
        assert_eq!(kept.answers.keys().collect::<Vec<_>>(), record.answers.keys().collect::<Vec<_>>());
        kept
    };
    let baseline = run(&[]).await;
    assert_eq!(baseline.answers.len(), cases.ask.len() + 2 * cases.activity.len());
    for (key, samples) in &baseline.answers {
        assert_eq!(example(&cases, key).unwrap().worst(samples), Standing::Fine, "{key}: {}", samples[0]);
    }
    let scores = &baseline.answers["ask/how-busy"][0].answers["intent"].scores;
    assert!((scores.confidence - 0.84).abs() < 1e-6 && (scores.top - 0.84).abs() < 1e-6, "{scores:?}");
    assert!((scores.margin - (0.84 - 0.16 / 3.0)).abs() < 1e-6, "{scores:?}");

    let fails: [(&[_], &[&str]); 8] = [
        (&[("ask/red-in-ci", "intent", "failing_checks", 0.79)], &["ask/red-in-ci"]),
        (&[("ask/red-in-ci", "scope", "board", 0.79)], &["ask/red-in-ci"]),
        (&[("ask/red-in-repo", "scope", "board", 0.9)], &["ask/red-in-repo"]),
        (&[("ask/one-person", "intent", "failing_checks", 0.81)], &["ask/one-person"]),
        (&[("ask/how-busy", "intent", "needs_me", 0.81)], &["ask/how-busy"]),
        (
            &[("activity/local-lint", "activity", "testing", 0.59)],
            &["activity-prepared/local-lint", "activity/local-lint"],
        ),
        (
            &[("activity/branch-gone", "activity", "implementation", 0.61)],
            &["activity-prepared/branch-gone", "activity/branch-gone"],
        ),
        (
            &[("activity/reading-diff", "activity", "testing", 0.9)],
            &["activity-prepared/reading-diff", "activity/reading-diff"],
        ),
    ];
    for (changes, want) in fails {
        let report = compare(&cases, &baseline, &run(changes).await).unwrap();
        assert_eq!(report.failures.keys().collect::<Vec<_>>(), want, "{changes:?}\n{report}");
        assert!(report.changed.is_empty(), "{report}");
    }

    let passes: [(&[_], &[&str]); 5] = [
        (&[("ask/red-in-ci", "intent", "failing_checks", 0.81)], &[]),
        (&[("activity/local-lint", "activity", "testing", 0.61)], &[]),
        (&[("ask/one-person", "intent", "failing_checks", 0.79)], &[]),
        (&[("ask/how-busy", "intent", "capacity", 0.79)], &["ask/how-busy"]),
        (
            &[("activity/parser-tests", "activity", "implementation", 0.61)],
            &["activity-prepared/parser-tests", "activity/parser-tests"],
        ),
    ];
    for (changes, want) in passes {
        let report = compare(&cases, &baseline, &run(changes).await).unwrap();
        assert!(report.failures.is_empty(), "{changes:?}\n{report}");
        assert_eq!(report.changed.keys().collect::<Vec<_>>(), want, "{changes:?}\n{report}");
        assert!(changes.iter().all(|(key, ..)| report.near.contains(*key)), "{changes:?}\n{report}");
        assert!(report.largest_move > 0.01, "{report}");
    }
    l.no_hosted_request();
    l.f.manager.shutdown_worker().await;
}

fn written() -> (Examples, Record) {
    let cases = examples();
    let answer = |e: &Example| Sample {
        outcome: e.allow.first().cloned(),
        reason: e.allow.is_empty().then(|| "unsupported".into()),
        answers: BTreeMap::new(),
    };
    let ask = cases.ask.iter().map(|e| (format!("ask/{}", e.id), vec![answer(e), answer(e)]));
    let activity = cases.activity.iter().map(|e| (format!("activity/{}", e.id), vec![answer(e), answer(e)]));
    let record = Record {
        sidepull: "0.6.1".into(),
        commit: "c".into(),
        recorded: "2026-12-23T00:00:00Z".into(),
        date: "2026-12-23".into(),
        setup: Setup {
            examples: digest_of(&cases),
            questions: digest_of(&questions()),
            limits: every_limit(),
            model: "m".into(),
            weights: "w".into(),
            flavor: "cpu".into(),
            device: "the CPU".into(),
            context_tokens: 2048,
            threads: 2,
        },
        answers: ask.chain(activity).collect(),
    };
    (cases, record)
}

#[test]
fn one_wrong_pass_fails_and_an_old_mistake_does_not() {
    let (cases, good) = written();
    let set = |record: &Record, key: &str, pass: usize, outcome: Option<&str>| {
        let mut next = record.clone();
        let sample = &mut next.answers.get_mut(key).unwrap()[pass];
        (sample.outcome, sample.reason) = (outcome.map(Into::into), outcome.is_none().then(|| "uncertain".into()));
        next
    };
    let failures =
        |old: &Record, new: &Record| compare(&cases, old, new).unwrap().failures.into_keys().collect::<Vec<_>>();
    let weather = "ask/weather";
    let wrong = set(&good, weather, 1, Some("needsMe/board"));
    assert_eq!(failures(&good, &wrong), [weather], "the second pass counts");
    assert!(failures(&wrong, &wrong).is_empty(), "the release did no worse");
    assert_eq!(compare(&cases, &wrong, &wrong).unwrap().unchanged_errors, BTreeSet::from([weather.to_string()]));
    assert!(failures(&wrong, &good).is_empty(), "the release did better");
    let other = set(&good, weather, 0, Some("capacity/board"));
    assert_eq!(failures(&wrong, &other), [weather], "another wrong action is a new mistake");
    let clear = "activity/upload-retry";
    let missed = set(&good, clear, 0, None);
    assert_eq!(failures(&good, &missed), [clear]);
    assert!(failures(&missed, &missed).is_empty());
    assert_eq!(failures(&missed, &set(&good, clear, 0, Some("review"))), [clear]);
    let mut text = String::new();
    write!(text, "{}", compare(&cases, &good, &missed).unwrap()).unwrap();
    assert!(text.contains("FAILED: 1") && text.contains(clear), "{text}");
}

#[test]
fn records_of_different_setups_or_examples_are_refused() {
    let (cases, good) = written();
    let refused = |change: &dyn Fn(&mut Record)| {
        let (mut old, mut new) = (good.clone(), good.clone());
        change(&mut new);
        let one = compare(&cases, &good, &new).unwrap_err();
        change(&mut old);
        (one, compare(&cases, &old, &new).map(|_| ()))
    };
    type Change = fn(&mut Record);
    let setups: [Change; 6] = [
        |r| r.setup.weights = "x".into(),
        |r| r.setup.device = "GPU 0".into(),
        |r| r.setup.flavor = "cuda13".into(),
        |r| r.setup.context_tokens = 4096,
        |r| r.setup.threads = 8,
        |r| r.setup.limits.get_mut("ask").unwrap().confidence = 0.7,
    ];
    for change in setups {
        assert!(refused(&change).0.contains("different setups"));
    }
    let stale: [Change; 3] = [
        |r| r.setup.examples = "x".into(),
        |r| r.setup.questions = "x".into(),
        |r| r.setup.limits.get_mut("activity").unwrap().margin = 0.2,
    ];
    for change in stale {
        assert!(refused(&change).1.unwrap_err().contains("other examples, questions or limits"));
    }
    let gaps: [Change; 4] = [
        |r| drop(r.answers.remove("ask/weather")),
        |r| drop(r.answers.insert("ask/unknown".into(), r.answers["ask/weather"].clone())),
        |r| drop(r.answers.insert("activity-prepared/local-lint".into(), r.answers["activity/local-lint"].clone())),
        |r| r.answers.get_mut("ask/weather").unwrap().clear(),
    ];
    for change in gaps {
        let (one, both) = refused(&change);
        assert!(one.contains("same number of times"), "{one}");
        assert!(both.is_err(), "a gap in both records still counts");
    }
    assert!(compare(&cases, &good, &good).unwrap().failures.is_empty());
}
