use std::collections::HashMap;
use std::sync::Mutex;

use jiff::{SignedDuration, Timestamp};

use crate::flow_git::OpenPr;

const PR_FILES_FRESH: SignedDuration = SignedDuration::from_mins(15);

struct Entry {
    at: Timestamp,
    id: String,
    head: String,
    base: String,
    base_oid: String,
    first: usize,
    files: Vec<String>,
}

impl Entry {
    fn fresh(&self, now: Timestamp) -> bool {
        let age = now.duration_since(self.at);
        !age.is_negative() && age < PR_FILES_FRESH
    }
}

fn cacheable(pr: &OpenPr) -> bool {
    !pr.id.is_empty() && pr.files_clean && !pr.head_ref_oid.is_empty() && !pr.base_ref_oid.is_empty()
}

#[derive(Default)]
pub(crate) struct PrFiles {
    repos: Mutex<HashMap<String, HashMap<u64, Entry>>>,
}

impl PrFiles {
    fn repos(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashMap<u64, Entry>>> {
        self.repos.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn hit(&self, repo: &str, pr: &OpenPr, now: Timestamp) -> Option<Vec<String>> {
        if !cacheable(pr) {
            return None;
        }
        let repos = self.repos();
        let e = repos.get(&repo.to_ascii_lowercase())?.get(&pr.number)?;
        let same =
            e.id == pr.id && e.head == pr.head_ref_oid && e.base == pr.base_ref_name && e.base_oid == pr.base_ref_oid;
        (same && e.fresh(now) && e.files.get(..e.first) == Some(&pr.files[..])).then(|| e.files.clone())
    }

    pub(super) fn keep(&self, repo: &str, pr: &OpenPr, first: usize, now: Timestamp) {
        if !cacheable(pr) {
            return;
        }
        let entry = Entry {
            at: now,
            id: pr.id.clone(),
            head: pr.head_ref_oid.clone(),
            base: pr.base_ref_name.clone(),
            base_oid: pr.base_ref_oid.clone(),
            first,
            files: pr.files.clone(),
        };
        self.repos().entry(repo.to_ascii_lowercase()).or_default().insert(pr.number, entry);
    }

    pub(super) fn retain(&self, repo: &str, paged: &[u64], now: Timestamp) {
        let key = repo.to_ascii_lowercase();
        let mut repos = self.repos();
        for (r, prs) in repos.iter_mut() {
            prs.retain(|n, e| e.fresh(now) && (*r != key || paged.contains(n)));
        }
        repos.retain(|_, prs| !prs.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(number: u64, head: &str, base: &str, files: &[&str]) -> OpenPr {
        OpenPr {
            id: format!("PR_{number}"),
            repo: "acme/widgets".into(),
            number,
            title: String::new(),
            url: format!("https://github.com/acme/widgets/pull/{number}"),
            draft: false,
            author: None,
            body: String::new(),
            base_ref_name: base.into(),
            base_ref_oid: "b0".into(),
            head_ref_name: format!("feat/{number}"),
            head_ref_oid: head.into(),
            is_cross_repository: false,
            closing_issues: Vec::new(),
            files: files.iter().map(|f| f.to_string()).collect(),
            files_clean: true,
            files_next_cursor: Some("1".into()),
        }
    }

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + secs).unwrap()
    }

    fn kept() -> PrFiles {
        let cache = PrFiles::default();
        cache.keep("Acme/Widgets", &pr(7, "abc", "main", &["a.rs", "b.rs", "c.rs"]), 1, at(0));
        cache
    }

    #[test]
    fn an_unchanged_pull_request_reads_from_the_cache() {
        let hit = kept().hit("acme/widgets", &pr(7, "abc", "main", &["a.rs"]), at(60));
        assert_eq!(hit, Some(vec!["a.rs".into(), "b.rs".into(), "c.rs".into()]));
    }

    #[test]
    fn a_new_head_a_new_base_or_a_new_first_page_misses() {
        let cache = kept();
        assert_eq!(cache.hit("acme/widgets", &pr(7, "def", "main", &["a.rs"]), at(60)), None);
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "dev", &["a.rs"]), at(60)), None);
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "main", &["z.rs"]), at(60)), None);
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "main", &[]), at(60)), None);
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "main", &["a.rs", "b.rs"]), at(60)), None);
        let mut replacement = pr(7, "abc", "main", &["a.rs"]);
        replacement.id = "another-pr".into();
        assert_eq!(cache.hit("acme/widgets", &replacement, at(60)), None);
        let mut rebased = pr(7, "abc", "main", &["a.rs"]);
        rebased.base_ref_oid = "b1".into();
        assert_eq!(cache.hit("acme/widgets", &rebased, at(60)), None);
    }

    #[test]
    fn an_old_entry_or_an_unknown_commit_misses() {
        let cache = kept();
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "main", &["a.rs"]), at(15 * 60)), None);
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "main", &["a.rs"]), at(-1)), None);
        cache.keep("acme/widgets", &pr(8, "", "main", &["a.rs"]), 1, at(0));
        assert_eq!(cache.hit("acme/widgets", &pr(8, "", "main", &["a.rs"]), at(1)), None);
        let mut no_base = pr(9, "abc", "main", &["a.rs"]);
        no_base.base_ref_oid.clear();
        cache.keep("acme/widgets", &no_base, 1, at(0));
        assert_eq!(cache.hit("acme/widgets", &no_base, at(1)), None);
        let mut dirty = pr(7, "abc", "main", &["a.rs"]);
        dirty.files_clean = false;
        assert_eq!(cache.hit("acme/widgets", &dirty, at(1)), None);
        cache.keep("acme/widgets", &pr(10, "abc", "main", &["a.rs"]), 1, at(0));
        dirty.number = 11;
        cache.keep("acme/widgets", &dirty, 1, at(0));
        dirty.files_clean = true;
        assert_eq!(cache.hit("acme/widgets", &dirty, at(1)), None);
    }

    #[test]
    fn a_pull_request_that_no_longer_pages_or_an_expired_entry_leaves_the_cache() {
        let cache = kept();
        cache.keep("acme/widgets", &pr(9, "fff", "main", &["x.rs"]), 1, at(0));
        cache.keep("acme/tools", &pr(3, "eee", "main", &["y.rs"]), 1, at(0));
        cache.retain("ACME/widgets", &[9], at(1));
        assert_eq!(cache.hit("acme/widgets", &pr(7, "abc", "main", &["a.rs"]), at(1)), None);
        assert!(cache.hit("acme/widgets", &pr(9, "fff", "main", &["x.rs"]), at(1)).is_some());
        assert!(cache.hit("acme/tools", &pr(3, "eee", "main", &["y.rs"]), at(1)).is_some());
        cache.retain("acme/widgets", &[9], at(15 * 60));
        assert!(cache.repos().is_empty());
    }
}
