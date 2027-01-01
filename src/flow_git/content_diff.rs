use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::Metadata;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;

use super::{GIT_TIMEOUT, git_output};
use crate::t3::BoxFut;

const UNUSED_FOR: Duration = Duration::from_secs(60 * 60);

/// Longer than the coarsest file timestamp (2s on FAT), so an edit after this long always moves the timestamp.
const TIMESTAMP_TICK: Duration = Duration::from_secs(3);

const CONFIG: &[&str] = &["config", "--list", "-z"];
const SUBMODULE_MODE: &[u8] = b"160000";

static SYSTEM_ATTRIBUTES: OnceCell<PathBuf> = OnceCell::const_new();

type Hash = [u8; 32];

/// The last `git diff --name-only HEAD` of each worktree, which runs the clean filter of every file it has to compare
/// (ADR 0120).
#[derive(Default)]
pub(crate) struct ContentDiffs {
    worktrees: Mutex<HashMap<PathBuf, Worktree>>,
}

type Last = Arc<tokio::sync::Mutex<Option<ContentDiff>>>;

struct Worktree {
    used: Instant,
    last: Last,
}

struct ContentDiff {
    state: State,
    names: String,
}

impl ContentDiffs {
    pub(super) async fn names(&self, wt: &Path) -> Option<String> {
        let last = self.last(wt, Instant::now());
        let mut last = last.lock().await;
        let before = State::read(wt, last.as_ref().map(|d| &d.state)).await;
        if let Some(diff) = last.as_mut()
            && let Some(now) = &before
            && diff.state.holds_in(now)
        {
            diff.state = now.settled();
            return Some(diff.names.clone());
        }
        let out = git_output(wt, &["diff", "--name-only", "-z", "HEAD"]).await?;
        if !out.status.success() {
            return None;
        }
        let names = String::from_utf8_lossy(&out.stdout).into_owned();
        if let Some(before) = before
            && !out.stderr.split(|b| *b == b'\n').any(|line| line.starts_with(b"error:"))
            && let Some(after) = State::read(wt, Some(&before)).await
            && before.holds_in(&after)
        {
            *last = Some(ContentDiff { state: after.settled(), names: names.clone() });
        }
        Some(names)
    }

    fn last(&self, wt: &Path, now: Instant) -> Last {
        let mut worktrees = self.worktrees.lock().unwrap_or_else(|e| e.into_inner());
        worktrees.retain(|_, w| now.duration_since(w.used) < UNUSED_FOR);
        let worktree =
            worktrees.entry(wt.to_path_buf()).or_insert_with(|| Worktree { used: now, last: Arc::default() });
        worktree.used = now;
        Arc::clone(&worktree.last)
    }
}

struct State {
    digest: Hash,
    contents: BTreeMap<PathBuf, Content>,
}

#[derive(Clone)]
struct Content {
    hash: Hash,
    recent: bool,
}

impl State {
    /// `None` when nothing may be reused: no clean filter is configured, or a read failed or ran out of time.
    async fn read(wt: &Path, earlier: Option<&State>) -> Option<State> {
        let config = git_bytes(wt, CONFIG).await?;
        if !has_clean_filter(&config) {
            return None;
        }
        let rehash = Arc::new(earlier.map(|s| s.contents.keys().cloned().collect()).unwrap_or_default());
        let deadline = Instant::now() + GIT_TIMEOUT;
        tokio::time::timeout(GIT_TIMEOUT, read_repo(wt.to_path_buf(), config, rehash, deadline)).await.ok()?
    }

    fn holds_in(&self, now: &State) -> bool {
        self.digest == now.digest
            && self.contents.iter().all(|(path, c)| now.contents.get(path).is_some_and(|n| n.hash == c.hash))
    }

    fn settled(&self) -> State {
        let contents = self.contents.iter().filter(|(_, c)| c.recent).map(|(p, c)| (p.clone(), c.clone())).collect();
        State { digest: self.digest, contents }
    }
}

fn read_repo(
    repo: PathBuf,
    config: Vec<u8>,
    rehash: Arc<HashSet<PathBuf>>,
    deadline: Instant,
) -> BoxFut<'static, Option<State>> {
    Box::pin(async move {
        let (head, index, global, system) = tokio::join!(
            git_bytes(&repo, &["rev-parse", "HEAD", "HEAD^{tree}", "--show-toplevel", "--git-path", "info/attributes"]),
            git_bytes(&repo, &["ls-files", "-s", "-v", "-z"]),
            global_attributes(&repo, &config),
            system_attributes(&repo),
        );
        let (head, index) = (head?, index?);
        let lines: Vec<&[u8]> = head.split(|b| *b == b'\n').collect();
        let [_, _, root, info, []] = lines[..] else { return None };
        let root = path_line(root)?;
        let attributes = [repo.join(path_line(info)?), root.join(global?), system?];

        let mut digest = Sha256::new();
        for part in [&head, &config, &index] {
            digest.update(Sha256::digest(part));
        }
        let again = Arc::clone(&rehash);
        let walked = tokio::task::spawn_blocking(move || {
            let mut walk = Walk::new(digest, again, deadline)?;
            walk.attribute_files(&attributes);
            walk.tracked(&root, &index)?;
            Some(walk)
        });
        let Walk { mut digest, mut contents, submodules, .. } = walked.await.ok()??;

        for sub in submodules {
            let config = git_bytes(&sub, CONFIG).await?;
            let untracked = git_bytes(&sub, &["ls-files", "--others", "--exclude-standard", "-z"]).await?;
            let state = read_repo(sub, config, Arc::clone(&rehash), deadline).await?;
            digest.update(Sha256::digest(&untracked));
            digest.update(state.digest);
            contents.extend(state.contents);
        }
        Some(State { digest: digest.finalize().into(), contents })
    })
}

struct Walk {
    digest: Sha256,
    contents: BTreeMap<PathBuf, Content>,
    submodules: Vec<PathBuf>,
    rehash: Arc<HashSet<PathBuf>>,
    recent: SystemTime,
    deadline: Instant,
}

impl Walk {
    fn new(digest: Sha256, rehash: Arc<HashSet<PathBuf>>, deadline: Instant) -> Option<Self> {
        let recent = SystemTime::now().checked_sub(TIMESTAMP_TICK)?;
        Some(Self { digest, contents: BTreeMap::new(), submodules: Vec::new(), rehash, recent, deadline })
    }

    fn attribute_files(&mut self, paths: &[PathBuf]) {
        for path in paths {
            self.digest.update(std::fs::read(path).map(Sha256::digest).unwrap_or_default());
        }
    }

    fn tracked(&mut self, root: &Path, index: &[u8]) -> Option<()> {
        self.file(root.join(".gitattributes"))?;
        self.file(root.join(".gitmodules"))?;
        let mut dirs = HashSet::new();
        for entry in index.split(|b| *b == 0).filter(|e| !e.is_empty()) {
            let tab = entry.iter().position(|b| *b == b'\t')?;
            let (fields, path) = (&entry[..tab], &entry[tab + 1..]);
            let mut dir = path;
            while let Some(slash) = dir.iter().rposition(|b| *b == b'/') {
                dir = &dir[..slash];
                if !dirs.insert(dir) {
                    break;
                }
                let dir = root.join(path_of(dir)?);
                self.file(dir.join(".gitattributes"))?;
                self.file(dir)?;
            }
            let full = root.join(path_of(path)?);
            if fields.split(|b| *b == b' ').nth(1) == Some(SUBMODULE_MODE) {
                let populated = full.join(".git").symlink_metadata().is_ok();
                self.digest.update([u8::from(populated)]);
                if populated {
                    self.submodules.push(full.clone());
                }
            }
            self.file(full)?;
        }
        Some(())
    }

    fn file(&mut self, path: PathBuf) -> Option<()> {
        if Instant::now() >= self.deadline {
            return None;
        }
        let Ok(meta) = path.symlink_metadata() else {
            self.digest.update(b"-");
            return Some(());
        };
        if meta.is_dir() {
            self.digest.update(b"d");
            return Some(());
        }
        self.digest.update(b"f");
        self.digest.update(stat_bytes(&meta));
        let recent = changed_at(&meta).is_none_or(|at| at >= self.recent);
        if (recent || self.rehash.contains(&path)) && (meta.is_file() || meta.is_symlink()) {
            let hash = self.content_hash(&path, &meta)?;
            self.contents.insert(path, Content { hash, recent });
        }
        Some(())
    }

    fn content_hash(&self, path: &Path, meta: &Metadata) -> Option<Hash> {
        if meta.is_symlink() {
            return Some(Sha256::digest(path.read_link().ok()?.as_os_str().as_encoded_bytes()).into());
        }
        let mut file = std::fs::File::open(path).ok()?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 1 << 16];
        while Instant::now() < self.deadline {
            match file.read(&mut buf).ok()? {
                0 => return Some(hash.finalize().into()),
                n => hash.update(&buf[..n]),
            }
        }
        None
    }
}

#[cfg(unix)]
fn stat_bytes(meta: &Metadata) -> Vec<u8> {
    use std::os::unix::fs::MetadataExt;
    let mut out = Vec::with_capacity(64);
    for field in [meta.dev(), meta.ino(), u64::from(meta.mode()), meta.size()] {
        out.extend(field.to_le_bytes());
    }
    for field in [meta.mtime(), meta.mtime_nsec(), meta.ctime(), meta.ctime_nsec()] {
        out.extend(field.to_le_bytes());
    }
    out
}

#[cfg(not(unix))]
fn stat_bytes(meta: &Metadata) -> Vec<u8> {
    format!("{:?} {} {:?} {:?}", meta.file_type(), meta.len(), meta.modified().ok(), meta.created().ok()).into_bytes()
}

#[cfg(unix)]
fn changed_at(meta: &Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    let secs = Duration::from_secs(u64::try_from(meta.ctime()).ok()?);
    let nanos = Duration::from_nanos(u64::try_from(meta.ctime_nsec()).ok()?);
    SystemTime::UNIX_EPOCH.checked_add(secs)?.checked_add(nanos)
}

#[cfg(not(unix))]
fn changed_at(meta: &Metadata) -> Option<SystemTime> {
    meta.modified().ok()
}

#[cfg(unix)]
fn path_of(raw: &[u8]) -> Option<&Path> {
    use std::os::unix::ffi::OsStrExt;
    Some(Path::new(std::ffi::OsStr::from_bytes(raw)))
}

#[cfg(not(unix))]
fn path_of(raw: &[u8]) -> Option<&Path> {
    std::str::from_utf8(raw).ok().map(Path::new)
}

fn path_line(raw: &[u8]) -> Option<PathBuf> {
    let line = raw.strip_suffix(b"\n").unwrap_or(raw);
    path_of(line.strip_suffix(b"\r").unwrap_or(line)).map(Path::to_path_buf)
}

fn has_clean_filter(config: &[u8]) -> bool {
    config.split(|b| *b == 0).any(|entry| {
        let key = entry.split(|b| *b == b'\n').next().unwrap_or_default();
        key.starts_with(b"filter.") && (key.ends_with(b".clean") || key.ends_with(b".process"))
    })
}

async fn git_bytes(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = git_output(dir, args).await?;
    out.status.success().then_some(out.stdout)
}

async fn global_attributes(repo: &Path, config: &[u8]) -> Option<PathBuf> {
    if config.split(|b| *b == 0).any(|entry| entry.starts_with(b"core.attributesfile\n")) {
        return path_line(&git_bytes(repo, &["config", "--type=path", "--get", "core.attributesFile"]).await?);
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    Some(base.unwrap_or_else(|| crate::platform::home().join(".config")).join("git").join("attributes"))
}

async fn system_attributes(repo: &Path) -> Option<PathBuf> {
    let found = SYSTEM_ATTRIBUTES
        .get_or_try_init(|| async {
            let out = git_output(repo, &["var", "GIT_ATTR_SYSTEM"]).await.ok_or(())?;
            let named = out.status.success().then(|| path_line(&out.stdout)).flatten();
            Ok::<_, ()>(named.unwrap_or_else(|| PathBuf::from("/etc/gitattributes")))
        })
        .await;
    found.ok().cloned()
}

#[cfg(test)]
mod tests {
    use super::super::worktree_modified_files;
    use super::*;

    struct Fixture {
        dir: tempfile::TempDir,
        diffs: ContentDiffs,
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = crate::platform::git()
            .args(["-c", "protocol.file.allow=always"])
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn shell_path(path: &Path) -> String {
        path.to_str().unwrap().replace('\\', "/")
    }

    impl Fixture {
        fn new() -> Self {
            let f = Self { dir: tempfile::tempdir().unwrap(), diffs: ContentDiffs::default() };
            std::fs::create_dir_all(f.repo().join("art")).unwrap();
            git(&f.repo(), &["init", "-q", "-b", "main"]);
            f.filter("true");
            git(&f.repo(), &["config", "filter.big.smudge", "cat"]);
            git(&f.repo(), &["config", "filter.big.required", "true"]);
            f.write(".gitattributes", "*.bin filter=big\n");
            f.write("art/logo.bin", "logo-0\n");
            f.write("art/icon.bin", "icon-0\n");
            f.write("notes.txt", "0\n");
            git(&f.repo(), &["add", "."]);
            git(&f.repo(), &["commit", "-q", "-m", "init"]);
            f
        }

        fn repo(&self) -> PathBuf {
            self.dir.path().join("repo")
        }

        fn log(&self) -> PathBuf {
            self.dir.path().join("cleaned")
        }

        fn filter(&self, then: &str) {
            let clean = format!("tee -a '{}' && {then}", shell_path(&self.log()));
            git(&self.repo(), &["config", "filter.big.clean", &clean]);
        }

        fn write(&self, path: &str, text: &str) {
            std::fs::write(self.repo().join(path), text).unwrap();
        }

        async fn scan(&self) -> (Vec<String>, u64) {
            self.scan_with(&self.diffs).await
        }

        async fn scan_with(&self, diffs: &ContentDiffs) -> (Vec<String>, u64) {
            let _ = std::fs::remove_file(self.log());
            let mut files = worktree_modified_files(diffs, &self.repo(), None).await;
            files.sort();
            (files, std::fs::metadata(self.log()).map_or(0, |m| m.len()))
        }

        async fn sees(&self, change: &str, expected: &[&str]) {
            assert_eq!(self.scan().await.0, expected, "{change}");
            assert_eq!(self.scan().await, (expected.iter().map(ToString::to_string).collect(), 0), "after {change}");
        }
    }

    #[tokio::test]
    async fn an_unchanged_worktree_runs_no_clean_filter_again() {
        let f = Fixture::new();
        f.write("art/logo.bin", "logo-1\n");
        f.write("art/icon.bin", "icon-0\n");
        f.write("new.txt", "n\n");

        let (files, cleaned) = f.scan().await;
        assert_eq!(files, ["art/logo.bin", "new.txt"]);
        assert!(cleaned > 0, "the fixture's filter never ran");

        for _ in 0..3 {
            assert_eq!(f.scan().await, (files.clone(), 0));
        }
        tokio::time::sleep(TIMESTAMP_TICK + Duration::from_millis(200)).await;
        for _ in 0..2 {
            assert_eq!(f.scan().await, (files.clone(), 0), "once the edit is no longer recent");
        }
        f.write("art/logo.bin", "logo-2\n");
        assert!(f.scan().await.1 > 0, "an edit has to be compared again");
    }

    #[tokio::test]
    async fn every_kind_of_change_shows_on_the_next_scan() {
        let f = Fixture::new();
        let repo = f.repo();
        f.sees("nothing", &[]).await;

        f.write("art/logo.bin", "logo-1\n");
        f.sees("an edit of the same size", &["art/logo.bin"]).await;
        f.write("art/logo.bin", "logo-0\n");
        f.sees("a revert of the same size", &[]).await;
        f.write("art/logo.bin", "logo-1\n");
        git(&repo, &["add", "art/logo.bin"]);
        f.sees("a stage", &["art/logo.bin"]).await;
        git(&repo, &["commit", "-q", "-m", "logo"]);
        f.sees("a commit", &[]).await;
        git(&repo, &["replace", "HEAD", "HEAD~1"]);
        f.sees("a replaced HEAD commit", &["art/logo.bin"]).await;
        git(&repo, &["replace", "-d", "HEAD"]);
        git(&repo, &["reset", "-q", "--soft", "HEAD~1"]);
        f.sees("a HEAD change that leaves every file alone", &["art/logo.bin"]).await;
        git(&repo, &["reset", "-q", "--hard"]);
        f.sees("a hard reset", &[]).await;

        std::fs::remove_file(repo.join("art/icon.bin")).unwrap();
        f.sees("a deletion", &["art/icon.bin"]).await;
        git(&repo, &["checkout", "-q", "art/icon.bin"]);
        f.sees("a restore", &[]).await;
        git(&repo, &["rm", "-q", "--cached", "art/icon.bin"]);
        f.sees("an unstage of a tracked file", &["art/icon.bin"]).await;
        git(&repo, &["reset", "-q"]);

        f.write("notes.txt", "1\n");
        f.write("new.txt", "n\n");
        f.sees("an ordinary edit and an untracked file", &["new.txt", "notes.txt"]).await;
        git(&repo, &["update-index", "--assume-unchanged", "notes.txt"]);
        f.sees("an assume-unchanged file", &["new.txt"]).await;
        std::fs::write(repo.join(".git/info/exclude"), "new.txt\n").unwrap();
        f.sees("a new exclude", &[]).await;
    }

    #[tokio::test]
    async fn a_change_to_what_the_filter_does_is_compared_again() {
        let f = Fixture::new();
        let repo = f.repo();
        git(&repo, &["config", "filter.lower.clean", "tr A-Z a-z"]);
        let texts = ["a.txt", "b.txt", "c.txt"];
        for path in texts {
            f.write(path, "x\n");
        }
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "texts"]);
        for path in texts {
            f.write(path, "X\n");
        }
        f.write("art/logo.bin", "LOGO-0\n");
        f.sees("edits that differ only in case", &["a.txt", "art/logo.bin", "b.txt", "c.txt"]).await;

        f.filter("true #");
        assert!(f.scan().await.1 > 0, "new filter config has to be compared again");
        std::fs::write(repo.join(".git/info/attributes"), "a.txt filter=lower\nb.txt -filter\n").unwrap();
        f.sees("info/attributes", &["art/logo.bin", "b.txt", "c.txt"]).await;
        f.write("art/.gitattributes", "logo.bin filter=lower\n");
        f.sees("an untracked .gitattributes", &["art/.gitattributes", "b.txt", "c.txt"]).await;
        let global = f.dir.path().join("attributes");
        git(&repo, &["config", "core.attributesFile", &shell_path(&global)]);
        f.sees("a core.attributesFile that does not exist", &["art/.gitattributes", "b.txt", "c.txt"]).await;
        std::fs::write(&global, "*.txt filter=lower\n").unwrap();
        f.sees("core.attributesFile", &["art/.gitattributes", "b.txt"]).await;
        std::fs::remove_file(repo.join(".git/info/attributes")).unwrap();
        f.sees("no info/attributes", &["art/.gitattributes"]).await;
    }

    #[tokio::test]
    async fn a_change_under_core_worktree_shows_on_the_next_scan() {
        let f = Fixture::new();
        let tree = f.dir.path().join("tree");
        std::fs::create_dir(&tree).unwrap();
        git(&f.repo(), &["config", "core.worktree", &shell_path(&tree)]);
        git(&f.repo(), &["reset", "-q", "--hard"]);
        f.sees("a checkout in another directory", &[]).await;
        std::fs::write(tree.join("art/logo.bin"), "logo-1\n").unwrap();
        f.sees("an edit there", &["art/logo.bin"]).await;
        std::fs::remove_file(tree.join("notes.txt")).unwrap();
        f.sees("a deletion there", &["art/logo.bin", "notes.txt"]).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_directory_moved_behind_a_symlink_shows_its_files_as_deleted() {
        let f = Fixture::new();
        f.sees("nothing", &[]).await;
        std::fs::rename(f.repo().join("art"), f.dir.path().join("art")).unwrap();
        std::os::unix::fs::symlink(f.dir.path().join("art"), f.repo().join("art")).unwrap();
        f.sees("the move", &["art", "art/icon.bin", "art/logo.bin"]).await;
    }

    #[tokio::test]
    async fn a_change_inside_a_submodule_shows_on_the_next_scan() {
        let f = Fixture::new();
        let lib = f.dir.path().join("lib");
        git(f.dir.path(), &["clone", "-q", "repo", "lib"]);
        git(&f.repo(), &["submodule", "--quiet", "add", lib.to_str().unwrap(), "vendor/lib"]);
        git(&f.repo(), &["commit", "-q", "-m", "submodule"]);
        let sub = f.repo().join("vendor/lib");
        f.write("art/logo.bin", "logo-1\n");
        f.sees("a clean submodule", &["art/logo.bin"]).await;
        std::fs::write(sub.join("notes.txt"), "1\n").unwrap();
        f.sees("an edit in the submodule", &["art/logo.bin", "vendor/lib"]).await;
        git(&sub, &["checkout", "-q", "notes.txt"]);
        f.sees("a revert in the submodule", &["art/logo.bin"]).await;
        git(&sub, &["commit", "-q", "--allow-empty", "-m", "move"]);
        f.sees("a commit in the submodule", &["art/logo.bin", "vendor/lib"]).await;
    }

    #[tokio::test]
    async fn a_failed_read_is_not_kept() {
        for required in ["true", "false"] {
            let f = Fixture::new();
            git(&f.repo(), &["config", "filter.big.required", required]);
            let down = f.dir.path().join("down");
            f.filter(&format!("test ! -e '{}'", shell_path(&down)));
            f.write("art/logo.bin", "logo-1\n");
            std::fs::write(&down, "").unwrap();
            f.scan().await;
            assert!(f.scan().await.1 > 0, "a failed read was kept (required={required})");
            std::fs::remove_file(&down).unwrap();
            f.sees("the filter works again", &["art/logo.bin"]).await;
        }
    }

    #[tokio::test]
    async fn a_read_that_times_out_is_not_kept() {
        let f = Fixture::new();
        let slow = f.dir.path().join("slow");
        f.filter(&format!("if test -e '{}'; then sleep {}; fi", shell_path(&slow), GIT_TIMEOUT.as_secs() + 2));
        f.write("art/logo.bin", "logo-1\n");
        std::fs::write(&slow, "").unwrap();
        assert_eq!(f.scan().await.0, Vec::<String>::new());
        std::fs::remove_file(&slow).unwrap();
        f.sees("the filter is fast again", &["art/logo.bin"]).await;
    }

    #[tokio::test]
    async fn scans_at_the_same_time_share_one_read() {
        let f = Fixture::new();
        f.write("art/logo.bin", "logo-1\n");
        f.scan_with(&ContentDiffs::default()).await;
        let (files, alone) = f.scan_with(&ContentDiffs::default()).await;
        let _ = std::fs::remove_file(f.log());
        let repo = f.repo();
        let (a, b) = tokio::join!(
            worktree_modified_files(&f.diffs, &repo, None),
            worktree_modified_files(&f.diffs, &repo, None)
        );
        assert_eq!((&a, &b), (&files, &files));
        assert_eq!(std::fs::metadata(f.log()).unwrap().len(), alone);
    }

    #[tokio::test]
    async fn an_edit_that_leaves_every_timestamp_alone_does_not_hold() {
        let f = Fixture::new();
        f.write("art/logo.bin", "logo-1\n");
        let now = State::read(&f.repo(), None).await.unwrap();
        let logo = now.contents.keys().find(|p| p.ends_with("art/logo.bin")).expect("a recent edit is hashed").clone();
        assert!(now.holds_in(&now));

        let mut edited = State { digest: now.digest, contents: now.contents.clone() };
        edited.contents.get_mut(&logo).unwrap().hash = [0; 32];
        assert!(!now.holds_in(&edited));
        edited.contents.remove(&logo);
        assert!(!now.holds_in(&edited));

        edited.contents.insert(logo.clone(), Content { hash: [0; 32], recent: false });
        assert!(!edited.settled().contents.contains_key(&logo));
        assert!(now.settled().contents.contains_key(&logo));
    }

    #[tokio::test]
    async fn without_a_clean_filter_nothing_is_kept() {
        let f = Fixture::new();
        git(&f.repo(), &["config", "--remove-section", "filter.big"]);
        let config = git_bytes(&f.repo(), &["config", "--local", "--list", "-z"]).await.unwrap();
        assert!(!has_clean_filter(&config));
        f.write("art/logo.bin", "logo-1\n");
        assert_eq!(f.scan().await.0, ["art/logo.bin"]);
        for key in ["filter.a.clean\ncat", "filter.a.b.process\ncat"] {
            assert!(has_clean_filter(format!("core.bare\nfalse\0{key}\0").as_bytes()), "{key}");
        }
        assert!(!has_clean_filter(b"filter.a.smudge\ncat\0alias.x\nfilter.a.clean\0"));
    }

    #[test]
    fn a_worktree_no_scan_reads_any_more_is_dropped() {
        let diffs = ContentDiffs::default();
        let start = Instant::now();
        diffs.last(Path::new("/src/a"), start);
        diffs.last(Path::new("/src/b"), start);
        diffs.last(Path::new("/src/a"), start + UNUSED_FOR / 2);
        diffs.last(Path::new("/src/c"), start + UNUSED_FOR);
        let mut kept: Vec<PathBuf> = diffs.worktrees.lock().unwrap().keys().cloned().collect();
        kept.sort();
        assert_eq!(kept, [Path::new("/src/a"), Path::new("/src/c")]);
    }
}
