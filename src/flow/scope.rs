use std::collections::{BTreeSet, HashMap};

use anyhow::{Result, bail};
use jiff::{SignedDuration, Timestamp};

use super::{Read, RepoPrs, Target, TicketFields, canonicalize_repo, node_key, parse_node, tickets_query};
use crate::flow_body::BodyRef;
use crate::flow_run::{FlowRun, RunState};
use crate::github::errors;
use crate::wf::Wf;

pub(crate) const REPO_READ_FRESH: SignedDuration = SignedDuration::from_secs(60);

#[derive(Clone)]
pub(crate) struct RepoRead {
    at: Timestamp,
    full: String,
    reads: Vec<Read>,
    prs: RepoPrs,
}

impl RepoRead {
    pub(super) fn new(at: Timestamp, full: &str, reads: &[Read], prs: &RepoPrs) -> Self {
        Self { at, full: full.to_string(), reads: reads.to_vec(), prs: prs.clone() }
    }
}

pub(crate) struct EpicHead {
    repo: String,
    number: u64,
    open: usize,
    read: Option<Read>,
}

impl EpicHead {
    pub(crate) fn open(&self) -> usize {
        self.open
    }

    pub(crate) fn read(&self) -> bool {
        self.read.is_some()
    }
}

pub(crate) struct ReadScope {
    epic_repo: String,
    epic: String,
    mark: Option<String>,
    runs: Vec<String>,
    uncached: bool,
}

impl ReadScope {
    pub(crate) fn epic(head: EpicHead, runs: &[FlowRun]) -> Self {
        let runs = runs
            .iter()
            .filter(|r| r.state == RunState::Active)
            .flat_map(|r| r.members.iter().map(|m| m.repo.clone()))
            .collect();
        ReadScope {
            epic: node_key(&head.repo, head.number),
            mark: head.read.as_ref().map(mark),
            epic_repo: head.repo,
            runs,
            uncached: false,
        }
    }

    pub(crate) fn uncached(self) -> Self {
        ReadScope { uncached: true, ..self }
    }

    pub(super) fn is_uncached(&self) -> bool {
        self.uncached
    }

    pub(super) fn seeds(&self) -> Vec<String> {
        std::iter::once(self.epic_repo.clone()).chain(self.runs.iter().cloned()).collect()
    }

    pub(super) fn epic_repo(&self) -> &str {
        &self.epic_repo
    }

    pub(super) fn wanted(&self, reads: &[Read], aliases: &HashMap<String, String>) -> BTreeSet<String> {
        let canon = |repo: &str| canonicalize_repo(aliases, repo).to_ascii_lowercase();
        let key = |repo: &str, n: u64| node_key(&canon(repo), n);
        let by_key: HashMap<String, &Read> = reads.iter().map(|r| (key(&r.issue.repo, r.issue.number), r)).collect();
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        let mut holders: HashMap<String, Vec<String>> = HashMap::new();
        for r in reads {
            let me = key(&r.issue.repo, r.issue.number);
            for (repo, n) in parents(r) {
                children.entry(key(repo, n)).or_default().push(me.clone());
            }
            for (repo, n) in subs(r) {
                holders.entry(key(repo, n)).or_default().push(me.clone());
            }
        }
        let up = |k: &str| -> Vec<String> {
            let named = by_key.get(k).into_iter().flat_map(|r| parents(r).map(|(repo, n)| key(repo, n)));
            named.chain(holders.get(k).into_iter().flatten().cloned()).collect()
        };
        let epic = self.epic.rsplit_once('#').map_or(self.epic.clone(), |(r, n)| format!("{}#{n}", canon(r)));
        let mut want: BTreeSet<String> = self.seeds().iter().map(|r| canon(r)).collect();
        let mut seen = std::collections::HashSet::from([epic.clone()]);
        let mut stack = vec![epic];
        let mut blocking = Vec::new();
        let mut ancestors = Vec::new();
        while let Some(k) = stack.pop() {
            if let Some((repo, _)) = k.rsplit_once('#') {
                want.insert(repo.to_string());
            }
            ancestors.extend(up(&k));
            let Some(r) = by_key.get(&k) else { continue };
            for (repo, n) in blockers(r) {
                want.insert(canon(repo));
                blocking.push(key(repo, n));
            }
            let subs = r.subs.iter().map(|t| key(&t.to.repo, t.to.number));
            let body = r.body_parsed.sub_issues.iter().filter_map(issue_ref).map(|(repo, n)| key(repo, n));
            let back = children.get(&k).into_iter().flatten().cloned();
            for sub in subs.chain(body).chain(back).collect::<Vec<_>>() {
                if seen.insert(sub.clone()) {
                    stack.push(sub);
                }
            }
        }
        let mut walked = std::collections::HashSet::new();
        while let Some(k) = blocking.pop() {
            if !walked.insert(k.clone()) {
                continue;
            }
            ancestors.extend(up(&k));
            let Some(r) = by_key.get(&k) else { continue };
            for (repo, n) in blockers(r).chain(subs(r)) {
                want.insert(canon(repo));
                blocking.push(key(repo, n));
            }
            for child in children.get(&k).into_iter().flatten() {
                blocking.push(child.clone());
            }
        }
        let mut climbed = std::collections::HashSet::new();
        while let Some(k) = ancestors.pop() {
            if !climbed.insert(k.clone()) {
                continue;
            }
            if let Some((repo, _)) = k.rsplit_once('#') {
                want.insert(repo.to_string());
            }
            ancestors.extend(up(&k));
        }
        want
    }

    fn holds_epic(&self, cached: &RepoRead) -> bool {
        self.holds_epic_in(&cached.reads)
    }

    pub(super) fn holds_epic_in(&self, reads: &[Read]) -> bool {
        let Some(mark_now) = &self.mark else { return false };
        let (repo, number) = self.epic.rsplit_once('#').unwrap_or_default();
        reads
            .iter()
            .find(|r| r.issue.repo.eq_ignore_ascii_case(repo) && number.parse() == Ok(r.issue.number))
            .is_some_and(|r| &mark(r) == mark_now)
    }
}

fn issue_ref(r: &BodyRef) -> Option<(&str, u64)> {
    match r {
        BodyRef::Issue { repo, number } => Some((repo.as_str(), *number)),
        _ => None,
    }
}

fn blockers(r: &Read) -> impl Iterator<Item = (&str, u64)> {
    let targets = r.blockers.iter().map(|t| (t.to.repo.as_str(), t.to.number));
    let open = r.open_blockers.iter().chain(&r.issue.unblocked_by).map(|i| (i.repo.as_str(), i.number));
    let stacks = r.pr_stack.iter().map(|p| (p.repo.as_str(), p.number));
    targets.chain(open).chain(stacks).chain(r.body_parsed.blockers.iter().filter_map(issue_ref))
}

fn subs(r: &Read) -> impl Iterator<Item = (&str, u64)> {
    let native = r.subs.iter().map(|t| (t.to.repo.as_str(), t.to.number));
    native.chain(r.body_parsed.sub_issues.iter().filter_map(issue_ref))
}

fn parents(r: &Read) -> impl Iterator<Item = (&str, u64)> {
    let native = r.parent.iter().chain(&r.extra_parents).map(|t| (t.to.repo.as_str(), t.to.number));
    native.chain(r.body_parsed.parents.iter().filter_map(issue_ref))
}

fn mark(r: &Read) -> String {
    let refs = |ts: &[Target]| {
        ts.iter().map(|t| format!("{}:{:?}", node_key(&t.to.repo, t.to.number), t.state)).collect::<Vec<_>>().join(",")
    };
    let open: Vec<String> = r.open_blockers.iter().map(|b| node_key(&b.repo, b.number)).collect();
    let parents: Vec<Target> = r.parent.iter().chain(&r.extra_parents).cloned().collect();
    format!(
        "{:?}|{:?}|{}|{}|{}|{}|{}|{}",
        r.state,
        r.labels,
        r.issue.title,
        r.body_text,
        refs(&r.subs),
        refs(&r.blockers),
        open.join(","),
        refs(&parents)
    )
}

impl Wf {
    pub(crate) async fn epic_head(&self, repo: &str, number: u64) -> Result<EpicHead> {
        let (query, vars) = tickets_query(&[(repo.to_string(), number)], TicketFields::Full);
        let resp = self.github.graphql(&query, vars).await?;
        if !resp["data"].is_object() {
            bail!("reading {repo}#{number}'s sub-issues failed: {}", errors(&resp).unwrap_or_else(|| "no data".into()));
        }
        let t = &resp["data"]["t0"];
        let found = t["nameWithOwner"].as_str().filter(|s| s.contains('/'));
        match found {
            Some(full) => self.record_github_repo_alias(repo, full),
            None => self.forget_github_repo_alias(repo),
        }
        let full = found.unwrap_or(repo).to_string();
        let subs = &t["issue"]["subIssues"];
        let open = subs["nodes"].as_array().map_or(0, |a| a.iter().filter(|n| n["state"] == "OPEN").count());
        let more = subs["totalCount"].as_u64().unwrap_or(0) as usize > subs["nodes"].as_array().map_or(0, Vec::len);
        let read = t["issue"].is_object().then(|| parse_node(&full, &t["issue"]).ok()).flatten();
        Ok(EpicHead { repo: full, number, open: if more { open.max(1) } else { open }, read })
    }

    pub(super) fn same_github_repo(&self, a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b) || self.canonical_github_repo(a).eq_ignore_ascii_case(&self.canonical_github_repo(b))
    }

    pub(super) fn repo_read_cached(&self, repo: &str, scope: &ReadScope) -> Option<(String, Vec<Read>, RepoPrs)> {
        if scope.uncached {
            return None;
        }
        let hit =
            self.flow_repo_reads.lock().unwrap_or_else(|e| e.into_inner()).get(&repo.to_ascii_lowercase()).cloned()?;
        let age = self.clock.now().duration_since(hit.at);
        if age.is_negative() || age >= REPO_READ_FRESH {
            return None;
        }
        if !self.stored_github_repo_answer_is(repo, &hit.full)
            || !self.stored_github_repo_answer_is(&hit.full, &hit.full)
        {
            return None;
        }
        if self.same_github_repo(repo, scope.epic_repo()) && !scope.holds_epic(&hit) {
            return None;
        }
        Some((hit.full, hit.reads, hit.prs))
    }

    pub(super) fn publish_repo_reads(
        &self,
        asked: &HashMap<String, u64>,
        ids_by_name: &HashMap<String, String>,
        names_by_id: &HashMap<String, String>,
        entries: Vec<RepoRead>,
    ) -> Result<()> {
        let mut revisions = self.repo_revisions.lock().unwrap_or_else(|e| e.into_inner());
        let changed = |key: &str| revisions.get(key) != asked.get(key);
        for (key, id) in ids_by_name {
            if changed(key) && !self.stored_github_repo_answer_is(key, &names_by_id[id]) {
                bail!("wf.flow: repository {key} changed during the scan");
            }
        }
        let mut cache = self.flow_repo_reads.lock().unwrap_or_else(|e| e.into_inner());
        for entry in entries {
            let requested = entry.prs.requested.to_ascii_lowercase();
            if !changed(&requested) && !changed(&entry.full.to_ascii_lowercase()) {
                keep_repo_read(&mut cache, &requested, entry);
            }
        }
        for (key, id) in ids_by_name {
            if revisions.get(key) == asked.get(key) {
                self.write_github_repo_alias(&mut revisions, key, &names_by_id[id]);
            }
        }
        Ok(())
    }
}

fn keep_repo_read(cache: &mut HashMap<String, RepoRead>, repo: &str, entry: RepoRead) {
    let now = entry.at;
    cache.retain(|_, r| now.duration_since(r.at) < REPO_READ_FRESH);
    let key = repo.to_ascii_lowercase();
    if cache.get(&key).is_none_or(|r| r.at <= now) {
        cache.insert(key, entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(secs: i64) -> RepoRead {
        RepoRead {
            at: Timestamp::from_second(1_800_000_000 + secs).unwrap(),
            full: String::new(),
            reads: Vec::new(),
            prs: RepoPrs::default(),
        }
    }

    #[test]
    fn keeping_a_repo_read_drops_the_reads_that_expired() {
        let mut cache = HashMap::new();
        keep_repo_read(&mut cache, "Acme/Old", read(0));
        keep_repo_read(&mut cache, "acme/recent", read(30));
        keep_repo_read(&mut cache, "acme/new", read(REPO_READ_FRESH.as_secs()));
        let mut kept: Vec<&str> = cache.keys().map(String::as_str).collect();
        kept.sort_unstable();
        assert_eq!(kept, ["acme/new", "acme/recent"]);
    }

    #[test]
    fn a_late_write_keeps_a_newer_read() {
        let mut cache = HashMap::new();
        keep_repo_read(&mut cache, "acme/newer", read(10));
        keep_repo_read(&mut cache, "acme/late", read(5));
        keep_repo_read(&mut cache, "Acme/Newer", read(5));
        assert!(cache.contains_key("acme/late"));
        assert_eq!(cache["acme/newer"].at, read(10).at);
    }
}
