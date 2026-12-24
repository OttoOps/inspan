use super::*;

const NEXT: &str = "999.0.0";

fn runtime(version: &str) -> RuntimeRecord {
    serde_json::from_value(serde_json::json!({
        "version": version, "commit": "c", "flavor": "cpu", "dir": format!("{version}-cpu-0123456789abcdef01234567"),
        "server": "linked", "source": "", "uv": "", "worker": "f".repeat(64),
    }))
    .unwrap()
}

fn record(version: &str) -> Record {
    serde_json::from_value(serde_json::json!({ "runtime": runtime(version), "models": {}, "active": "small" })).unwrap()
}

fn handoff(from: &str, to: &str, target: &str, phase: Phase) -> Pair {
    Pair {
        id: format!("to-{target}"),
        armed: false,
        host_stays: false,
        apart: false,
        binary: "b".into(),
        target: target.into(),
        previous: Some(if target == HERE { "0.0.1" } else { HERE }.into()),
        previous_hash: Some("p".into()),
        original: record(from),
        replacement: runtime(to),
        settings: "s".into(),
        health_timeout_secs: 1,
        active: false,
        phase,
    }
}

/// Leaves this release a first decision check that runs, or else waits for Local to start.
pub(crate) fn leave_check(state: &Path, runs: bool) {
    let root = state.join(FOLDER);
    std::fs::create_dir_all(&root).unwrap();
    let phase = if runs { Phase::Testing } else { Phase::Deferred };
    let check = handoff("0.4.0", "0.5.0", HERE, phase).set_apart();
    check.save(&root).unwrap();
    std::fs::write(root.join("install.json"), serde_json::to_vec(&check.next()).unwrap()).unwrap();
}

struct Folder {
    state: tempfile::TempDir,
    root: PathBuf,
}

impl Folder {
    fn with_check(runs: bool) -> Folder {
        let state = tempfile::tempdir().unwrap();
        leave_check(state.path(), runs);
        Folder { root: state.path().join(FOLDER), state }
    }

    fn state(&self) -> &Path {
        self.state.path()
    }

    fn installed(&self) -> Record {
        Manager::new(self.root.clone()).load_record().unwrap()
    }

    fn check(&self) -> Option<Pair> {
        Pair::check(&self.root, HERE).unwrap()
    }

    fn handoff(&self) -> Option<Pair> {
        Pair::read(&self.root).unwrap()
    }
}

#[tokio::test]
async fn the_switch_starts_from_the_runtime_that_last_answered_and_can_be_undone() {
    let f = Folder::with_check(false);
    let newer = handoff("0.5.0", "0.6.0", NEXT, Phase::Prepared);
    newer.save(&f.root).unwrap();
    hand_over(f.state(), Some(&newer.id)).await.unwrap();
    assert!(f.installed() == record("0.4.0"));
    assert!(f.handoff().unwrap().original == record("0.4.0"));
    assert!(f.check().unwrap().phase == Phase::Deferred, "a rollback needs it");
    take_back(f.state()).await.unwrap();
    assert!(f.installed() == record("0.5.0"));

    hand_over(f.state(), None).await.unwrap();
    assert!(f.installed() == record("0.4.0"), "a release that stages nothing starts from it too");
    retire_replaced_check(f.state()).await.unwrap();
    assert!(f.check().is_none());
}

#[tokio::test]
async fn the_switch_stops_when_local_changed_after_the_update_was_staged() {
    let f = Folder::with_check(false);
    let mut newer = handoff("0.5.0", "0.6.0", NEXT, Phase::Prepared);
    newer.original.active = Some("large".into());
    newer.save(&f.root).unwrap();
    assert!(hand_over(f.state(), Some(&newer.id)).await.is_err());
    assert!(hand_over(f.state(), Some("another")).await.is_err());
    assert!(f.installed() == record("0.5.0"));

    leave_check(f.state(), true);
    let running = hand_over(f.state(), None).await.unwrap_err().to_string();
    assert!(running.contains("Update again when the check finishes"), "{running}");
    assert!(f.installed() == record("0.5.0"));
}

#[tokio::test]
async fn a_waiting_check_leaves_the_file_the_next_update_writes_and_a_running_one_refuses_it() {
    for (apart, phase) in
        [(true, Phase::Deferred), (true, Phase::Testing), (false, Phase::Deferred), (false, Phase::Testing)]
    {
        let f = Folder::with_check(phase == Phase::Testing);
        if !apart {
            std::fs::rename(check_path(&f.root, HERE), f.root.join(PAIR)).unwrap();
            let shared = Pair { host_stays: false, apart: false, ..f.handoff().unwrap() };
            shared.save(&f.root).unwrap();
        }
        let set_aside = set_check_aside(&f.root).await;
        let (check, left) = (f.check(), f.handoff());
        if phase == Phase::Testing {
            assert!(set_aside.unwrap_err().to_string().contains("Update again when the check finishes"));
            assert_eq!((check.is_some(), left.is_some()), (apart, !apart));
        } else {
            set_aside.unwrap();
            assert!(left.is_none() && check.is_some_and(|check| check.waits() && check.host_stays));
        }
    }
}

#[tokio::test]
async fn settling_drops_the_checks_of_other_releases_once_no_update_runs() {
    let f = Folder::with_check(false);
    let other = check_path(&f.root, "0.0.1");
    std::fs::copy(check_path(&f.root, HERE), &other).unwrap();
    let exe = f.state().join("inspan");
    let updating = crate::upgrade::try_lock_updates(f.state()).unwrap().unwrap();
    settle(f.state(), &exe).await.unwrap();
    assert!(other.exists(), "the update can still roll back to it");
    drop(updating);
    settle(f.state(), &exe).await.unwrap();
    assert!(!other.exists() && f.check().is_some());
}
