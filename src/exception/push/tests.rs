use super::*;

async fn git(dir: &Path, args: &[&str]) -> String {
    read(
        command("git", dir)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args(["-c", "user.name=Test", "-c", "user.email=dev@example.invalid"])
            .args(args),
    )
    .await
    .unwrap_or_else(|e| panic!("{args:?} failed: {e}"))
}

struct Repo {
    source: TempDir,
    remote: TempDir,
    spec: GithubPush,
    base: String,
}

impl Repo {
    async fn new() -> Self {
        let remote = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let root = source.path();
        git(remote.path(), &["init", "-q", "--bare", "--template=", "-b", "trunk"]).await;
        git(root, &["init", "-q", "--template=", "-b", "trunk"]).await;
        git(root, &["commit", "-q", "--allow-empty", "-m", "base"]).await;
        let base = git(root, &["rev-parse", "HEAD"]).await;
        git(root, &["remote", "add", "origin", remote.path().to_str().unwrap()]).await;
        git(root, &["push", "-q", "origin", "trunk"]).await;
        git(root, &["remote", "set-head", "origin", "trunk"]).await;
        git(root, &["switch", "-q", "-c", "ci/board"]).await;
        std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
        std::fs::write(root.join(".github/workflows/ci.yml"), "name: Test\n").unwrap();
        git(root, &["add", ".github/workflows/ci.yml"]).await;
        git(root, &["commit", "-q", "-m", "change workflow"]).await;
        let head = git(root, &["rev-parse", "HEAD"]).await;
        let spec = GithubPush {
            repo: "acme/widgets".into(),
            branch: "ci/board".into(),
            head,
            before: "new".into(),
            login: "owner".into(),
            reason: "The app cannot publish workflow edits".into(),
        };
        Self { source, remote, spec, base }
    }

    fn url(&self) -> &str {
        self.remote.path().to_str().unwrap()
    }

    async fn tip(&self) -> String {
        git(self.remote.path(), &["rev-parse", &self.spec.reference()]).await
    }

    async fn plan(&self) -> Plan {
        let plan = self.spec.prepare_from(self.source.path()).await.unwrap();
        self.check(&plan).await.unwrap();
        plan
    }

    fn transport(plan: &Plan) -> Command {
        let mut git = plan.bare.git();
        git.env("GIT_ALLOW_PROTOCOL", "file");
        git
    }

    async fn check(&self, plan: &Plan) -> Result<(), &'static str> {
        plan.check_remote(&mut Self::transport(plan), self.url()).await
    }

    async fn push(&self, plan: &Plan) -> bool {
        plan.send(&mut Self::transport(plan), self.url()).await == Outcome::Pushed
    }

    async fn next(&mut self) {
        git(self.source.path(), &["commit", "-q", "--allow-empty", "-m", "more work"]).await;
        self.spec.before = self.spec.head.clone();
        self.spec.head = git(self.source.path(), &["rev-parse", "HEAD"]).await;
    }
}

#[tokio::test]
async fn creates_and_fast_forwards_only_the_pinned_branch_from_an_isolated_repo() {
    let mut r = Repo::new().await;
    r.spec.validate().unwrap();
    git(r.source.path(), &["tag", "unrelated"]).await;
    git(r.source.path(), &["config", "push.followTags", "true"]).await;
    let plan = r.plan().await;
    assert_eq!(plan.url(), "https://github.com/acme/widgets.git");
    assert_eq!(plan.review, PushReview { base: r.base.clone(), commits: 1, files: 1, workflows: true });
    assert!(r.push(&plan).await);
    assert_eq!(r.tip().await, r.spec.head);
    assert!(r.check(&plan).await.is_err());
    r.next().await;
    let plan = r.plan().await;
    assert_eq!(plan.review, PushReview { base: r.spec.before.clone(), commits: 1, files: 0, workflows: false });
    assert!(r.push(&plan).await);
    assert_eq!(r.tip().await, r.spec.head);
    assert_eq!(git(r.remote.path(), &["rev-parse", "trunk"]).await, r.base);
    assert_eq!(
        git(r.remote.path(), &["for-each-ref", "--format=%(refname)"]).await,
        "refs/heads/ci/board\nrefs/heads/trunk"
    );
}

#[tokio::test]
async fn distinguish_an_update_from_an_already_current_or_rejected_branch() {
    let mut r = Repo::new().await;
    for _ in 0..2 {
        let plan = r.plan().await;
        assert!(r.push(&plan).await);
        assert_eq!(plan.send(&mut Repo::transport(&plan), r.url()).await, Outcome::Current);
        assert_eq!(r.tip().await, r.spec.head);
        r.next().await;
    }
    let plan = r.plan().await;
    git(r.remote.path(), &["update-ref", &r.spec.reference(), &r.base]).await;
    assert!(matches!(plan.send(&mut Repo::transport(&plan), r.url()).await, Outcome::Rejected(_)));
    let row = format!("{}:{}", r.spec.head, r.spec.reference());
    let refused = plan.result(false, &format!("!\t{row}\t[remote rejected] (server details)"));
    assert!(matches!(refused, Outcome::Rejected(_)));
    assert!(!refused.detail().unwrap().contains("server details"));
    let ff = format!(" \t{row}\tbefore..after");
    assert_eq!(plan.result(true, &ff), Outcome::Pushed);
    assert_eq!(plan.result(false, &ff), Outcome::Unconfirmed);
    assert_eq!(plan.result(true, &format!("*\t{row}\t[new branch]")), Outcome::Unconfirmed);
    assert_eq!(plan.result(false, &format!("=\t{row}\t[up to date]")), Outcome::Unconfirmed);
    assert_eq!(plan.result(false, &format!("!\t{row}\t[remote failure]")), Outcome::Unconfirmed);
    assert_eq!(plan.result(true, &format!("!\t{row}\t[rejected]")), Outcome::Unconfirmed);
    assert_eq!(plan.result(true, &format!("!\t{row}\t[remote rejected]")), Outcome::Unconfirmed);
    assert_eq!(plan.result(true, ""), Outcome::Unconfirmed);
    assert_eq!(plan.result(true, &ff.replace("ci/board", "ci/other")), Outcome::Unconfirmed);
    assert_eq!(plan.result(true, &format!("{ff}\n{ff}")), Outcome::Unconfirmed);
    let another = ff.replace("ci/board", "ci/other");
    assert_eq!(plan.result(true, &format!("{ff}\n{another}")), Outcome::Unconfirmed);
}

#[tokio::test]
async fn changes_after_review_cannot_overwrite_a_different_tip_or_an_unexpected_new_branch() {
    let mut r = Repo::new().await;
    let plan = r.plan().await;
    git(r.remote.path(), &["update-ref", &r.spec.reference(), &r.base]).await;
    assert!(r.check(&plan).await.is_err());
    assert!(!r.push(&plan).await);
    assert_eq!(r.tip().await, r.base);
    r.spec.before = r.base.clone();
    assert!(r.push(&r.plan().await).await);
    r.next().await;
    let plan = r.plan().await;
    git(r.remote.path(), &["update-ref", &r.spec.reference(), &r.base]).await;
    assert!(!r.push(&plan).await);
    assert_eq!(r.tip().await, r.base);
    git(r.remote.path(), &["update-ref", &r.spec.reference(), &r.spec.before]).await;
    r.next().await;
    assert!(r.check(&plan).await.is_err());
}

#[tokio::test]
async fn protects_a_nonstandard_default_branch_and_refuses_rewinds() {
    let mut r = Repo::new().await;
    let root = r.source.path();
    git(root, &["branch", "-f", "trunk", &r.spec.head]).await;
    r.spec.branch = "trunk".into();
    r.spec.before = r.base.clone();
    let plan = r.spec.prepare_from(root).await.unwrap();
    assert!(r.check(&plan).await.unwrap_err().contains("default branch"));
    r.spec.branch = "ci/board".into();
    std::mem::swap(&mut r.spec.before, &mut r.spec.head);
    git(root, &["update-ref", &r.spec.reference(), &r.base]).await;
    assert!(r.spec.prepare_from(root).await.is_err());
}

#[tokio::test]
async fn shallow_history_explains_how_to_finish_review() {
    let r = Repo::new().await;
    std::fs::write(r.source.path().join(".git/shallow"), format!("{}\n", r.base)).unwrap();
    let error = r.spec.prepare_from(r.source.path()).await.err().unwrap().to_string();
    assert!(error.contains("git fetch --unshallow"), "{error}");
}

#[tokio::test]
async fn detects_an_intermediate_workflow_even_if_absent_from_the_final_diff() {
    let mut r = Repo::new().await;
    git(r.source.path(), &["revert", "--no-edit", "HEAD"]).await;
    r.spec.head = git(r.source.path(), &["rev-parse", "HEAD"]).await;
    assert_eq!(r.plan().await.review, PushReview { base: r.base.clone(), commits: 2, files: 0, workflows: true });
}

#[test]
fn accepts_only_github_git_transports_for_the_reviewed_repo() {
    for url in [
        "https://github.com/Acme/widgets.git",
        "git@github.com:acme/widgets",
        "ssh://git@github.com:22/acme/widgets.git",
    ] {
        assert!(matches_origin(url, "acme/widgets"), "{url}");
    }
    for url in [
        "https://github.com/acme/other.git",
        "https://example.invalid/acme/widgets",
        "http://github.com/acme/widgets",
        "custom://github.com/acme/widgets",
    ] {
        assert!(!matches_origin(url, "acme/widgets"), "{url}");
    }
}

#[test]
fn only_exact_refs_and_commit_ids_are_valid() {
    assert!(branch("feature/ticket_41-1.2"));
    for bad in [
        "main",
        "Master",
        "HEAD",
        "deploy/2",
        "DePloY/2",
        "RELEASE/1",
        "Refs/tags/1",
        "release/1",
        "refs/heads/master",
        "refs/tags/1",
        "-option",
        "",
        "a//b",
        "a:b",
        "a..b",
        ".hidden",
        "a/",
        "a.lock",
        "a/b.",
        "a\nb",
        "a b",
        "@{1}",
        "*",
        "+branch",
    ] {
        assert!(!branch(bad), "{bad:?}");
    }
    assert!(sha(&"a".repeat(40)));
    for bad in ["head".to_owned(), "a".repeat(7), "0".repeat(40), "p".repeat(40), "1".repeat(41)] {
        assert!(!sha(&bad));
    }
}

#[tokio::test]
async fn only_one_decision_can_start_a_push_and_a_crash_cannot_rearm_it() {
    use crate::board::BOARD;
    use crate::exception::{ExceptionCard, ExceptionScope, Outcome};
    use crate::pairing::{mint_approval_token, redeem};
    use crate::store::{Store, WaitingItem};

    let r = Repo::new().await;
    let plan = r.plan().await;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let start = "2026-12-05T14:00:00Z";
    let end = "2026-12-05T15:00:00Z";
    let now = crate::clock::parse_ts(start).unwrap();
    let origin = "https://board.example.test";
    let key = mint_approval_token(&store, origin, None, now).unwrap();
    let (_, browser) = redeem(&store, &key.token, None, now, Some(origin)).unwrap().unwrap();
    let session = Some(browser.seq);
    let req = ExceptionCard {
        request: "push".into(),
        thread: "thread".into(),
        ticket: None,
        project: Some("proj".into()),
        expires_at: end.into(),
        scope: ExceptionScope::GithubPush(r.spec.clone()),
        review: Some(plan.review),
    };
    let item = WaitingItem { id: String::new(), text: req.scope.question(), from: None, link: None, at: start.into() };
    store.open_exception(req.clone(), item.clone()).unwrap();
    let seq = store.waiting_data(BOARD, false).unwrap()[0].3;
    assert!(store.resolve_exception(seq, &req, Outcome::Approved, start, session).is_err());
    assert!(store.resolve_exception(seq, &req, Outcome::Pushing, start, None).is_err());
    let mut changed = req.clone();
    changed.ticket = Some("new parent".into());
    let mut other = r.spec.clone();
    other.branch = "different-branch".into();
    changed.scope = ExceptionScope::GithubPush(other);
    assert!(store.resolve_exception(seq, &changed, Outcome::Pushing, start, session).is_err());
    assert!(store.resolve_exception(seq, &req, Outcome::Pushing, start, session).unwrap().is_none());
    assert!(store.open_exception(req.clone(), item).unwrap_err().to_string().contains("in progress"));
    assert!(store.check_push(seq, &req, start).is_ok());
    assert!(store.check_push(seq, &changed, start).is_err());
    changed.scope = req.scope.clone();
    assert!(store.check_push(seq, &changed, start).is_ok());
    assert!(store.resolve_exception(seq, &req, Outcome::Pushing, start, session).is_err());
    assert!(store.outbox_all().unwrap().is_empty());
    assert_eq!(store.take_exception("thread", "push", start, |_| Ok(())).unwrap()["status"], "pushing");
    assert!(store.board_session_revoke(browser.seq, start).unwrap());
    assert!(store.check_push(seq, &req, start).is_err());
    drop(store);
    let store = Store::open(dir.path()).unwrap();
    assert!(store.resolve_exception(seq, &req, Outcome::Pushing, start, session).is_err());
    assert!(store.due_exceptions(start, "2026-12-05T13:59:00Z").unwrap().is_empty());
    let due = store.due_exceptions(end, start).unwrap();
    assert_eq!(due.len(), 1);
    let (seq, req, outcome) = &due[0];
    assert!(matches!(outcome, Outcome::Unconfirmed));
    store.resolve_exception(*seq, req, *outcome, end, None).unwrap();
    assert_eq!(store.outbox_all().unwrap().len(), 1);
    assert!(store.due_exceptions(end, end).unwrap().is_empty());
    assert_eq!(store.take_exception("thread", "push", end, |_| Ok(())).unwrap()["status"], "unconfirmed");
}
