use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::board::{
    BOARD, Card, NewCard, Tracker, checked_options, gh_name, parse_github_issue_only, parse_issue_only,
};
use crate::codehost::{Author, ChangeRef, CodeHost, Detail, Forge, RequestedChange, State, Viewed};
use crate::config::{Forges, GithubAppConfig, gitlab_cli};
use crate::flow_git::parse_part;
use crate::issues::{STATUS_IN_PROGRESS, STATUS_IN_REVIEW};
use crate::merge::{CheckState, check_state};
use crate::reach::ReachPoint;
use crate::reconcile::{CardPr, CardStage, change_refs, gl_name};
use crate::slots::{Caps, glob_matches};
use crate::store::{Link, LinkPr, LoosePr, LooseSource, PrBrief};
use crate::wf::{ExpectedBinding, HANDLED, NO_CALLER, RememberOpened, SendArgs, WATCHER, Wf, header};
use crate::wf_slots::Reported;

pub(crate) const WATCH_GUIDANCE: &str = "If asked to file only, stop after wf.issue. If reporting only, tell the user \
    the PR URL directly. Do not link it, watch it or call wf.pr, which reserves the board entry for your thread. \
    For file and fix, own the PR you open or take over until closure or explicit handoff. \
    Linking, reading checks and wf.pr (including loose) start no watch. Owners and workers check list_thread_pull_requests \
    for the exact URL on open and resume. On resume, a URL mismatch, a conversation cursor or incomplete data, \
    read the forge uncached by exact URL across all pages. Handle missed failures, comments, reviews and conflicts. \
    For conflicts, verify the remote, owned branch and clean checkout at the full PR head. Save that SHA before \
    fetching. Rebase onto the current base, resolve conflicts, run the repo checks and only if they pass push with \
    --force-with-lease=refs/heads/<branch>:<old sha> using the saved SHA. Stop on mismatch or lease rejection. \
    Keep approval and merge gates. Report the current head with wf.pr (opened, then updated after each push). \
    Without an inspan link, pass the same reported issue URL as issue on both calls. Linked workers omit issue. \
    Only if open and unwatched, queue one same-thread reread for \
    missed events, then call watch_pull_request last with that URL. Require watching: true for that PR. Never \
    requeue from the reread. T3 can miss an initial conflict. Arrange independent conflict checks until the first \
    watch wake or closure. If either step is unavailable or unconfirmed, tell the user or orchestrator the URL, \
    head and reason now. Arrange manual checks until restored.";

const PR_FORMAT: &[(&str, &[&str])] =
    &[("Summary", &["```"]), ("Evidence", &["Before:", "After:"]), ("Merge Danger", &["Door:", "Blast Radius:"])];
const MAX_OPTIONS: usize = 8;
const MAX_OPTION_CHARS: usize = 60;
const FENCE: &str = "```";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrArgs {
    event: String,
    repo: String,
    #[serde(default)]
    pr: u64,
    head: String,
    publishing: Option<String>,
    checks: Option<String>,
    body: Option<String>,
    issue: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Opened,
    Updated,
    Ready,
}

struct Event {
    kind: Kind,
    change: ChangeRef,
    repo: String,
    number: u64,
    url: String,
    head: String,
    publishing: String,
    no_ci: bool,
    body: Option<String>,
    issue: Option<String>,
}

impl Event {
    fn checked(a: PrArgs, host: &dyn CodeHost, forges: &Forges, linked: bool) -> Result<Event> {
        let kind = match a.event.as_str() {
            "opened" => Kind::Opened,
            "updated" => Kind::Updated,
            "ready" => Kind::Ready,
            other => bail!("wf.pr: event must be opened, updated or ready, got {other:?}"),
        };
        let change = change_of("wf.pr", &a.repo, a.pr, forges)?;
        let head = a.head.trim().to_ascii_lowercase();
        if !(7..=40).contains(&head.len()) || !head.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("wf.pr: head must be the head commit SHA, 7 to 40 hex characters, got {:?}", a.head);
        }
        let publishing = a.publishing.unwrap_or_default().trim().to_string();
        if linked && kind == Kind::Opened && publishing.is_empty() {
            bail!("wf.pr: opened needs publishing, the Publishing line from the procedure's Publishing section");
        }
        let no_ci = match a.checks.as_deref().map(str::trim) {
            None | Some("pending") => false,
            Some("none") => true,
            Some(other) => bail!("wf.pr: checks must be \"pending\" or \"none\", got {other:?}"),
        };
        if a.checks.is_some() && kind != Kind::Opened {
            bail!("wf.pr: checks applies only to opened");
        }
        let body = a.body.map(|b| b.trim().to_string()).filter(|b| !b.is_empty());
        let issue = a.issue.map(|i| i.trim().to_string()).filter(|i| !i.is_empty());
        if linked && issue.is_some() {
            bail!("wf.pr: issue applies only to a thread with no inspan link; a worker's link already names its issue");
        }
        let url = host.url(&change);
        let (repo, number) = (change.key(), change.number);
        Ok(Event { kind, change, repo, number, url, head, publishing, no_ci, body, issue })
    }

    fn of_link(p: &LinkPr, host: &dyn CodeHost) -> Event {
        let change = ChangeRef::of_key(&p.repo, p.number);
        Event {
            kind: Kind::Ready,
            url: host.url(&change),
            change,
            repo: p.repo.clone(),
            number: p.number,
            head: p.head.clone(),
            publishing: String::new(),
            no_ci: false,
            body: None,
            issue: None,
        }
    }

    fn url(&self) -> &str {
        &self.url
    }

    fn forge(&self) -> &'static str {
        self.change.forge.name()
    }

    fn label(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }

    fn short(&self) -> &str {
        short(&self.head)
    }
}

pub(crate) fn change_of(tool: &str, repo: &str, pr: u64, forges: &Forges) -> Result<ChangeRef> {
    let raw = repo.trim();
    if raw.contains("://")
        && let Some(r) = change_refs(raw, forges).into_iter().next()
    {
        if pr != 0 && pr != r.number {
            bail!("{tool}: pr {pr} does not match {raw}, which names #{}", r.number);
        }
        return Ok(r);
    }
    if pr == 0 {
        bail!("{tool}: pr must be a pull request or merge request number");
    }
    let bare = ["https://", "http://"].iter().find_map(|p| raw.strip_prefix(p)).unwrap_or(raw).trim_end_matches('/');
    let parts: Vec<&str> = bare.split('/').collect();
    match parts.as_slice() {
        [o, n] if gh_name(o) && gh_name(n) => Ok(ChangeRef::github(&format!("{o}/{n}").to_ascii_lowercase(), pr)),
        [host, path @ ..] if path.len() >= 2 && path.iter().all(|p| gl_name(p)) => {
            if gitlab_cli(forges, host).is_none() {
                bail!(
                    "{tool}: {host} is not listed under forges in inspan's config.json, so inspan cannot read merge requests there"
                );
            }
            Ok(ChangeRef::gitlab(host, &path.join("/"), pr))
        }
        _ => bail!(
            "{tool}: repo must be \"owner/name\", \"<host>/<group>/<project>\" for a GitLab host listed under forges, or a merge request URL, got {repo:?}"
        ),
    }
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

pub(crate) fn same_head(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && (a.starts_with(b) || b.starts_with(a))
}

pub(crate) fn checked_brief(b: PrBrief) -> Result<PrBrief> {
    let format = b.format.trim().to_string();
    if format.is_empty() && !b.merge_only && b.method.is_none() {
        bail!(
            "wf.openChild: pr.format must name the PR description format, such as \"pr\", or pr.mergeOnly or pr.method must be set"
        );
    }
    let blank = |s: &String| s.trim().is_empty();
    if b.sections.keys().any(blank) || b.sections.values().flatten().any(blank) {
        bail!("wf.openChild: pr.sections maps each heading to the elements it must hold, with no empty names");
    }
    if b.passes.iter().any(blank) {
        bail!("wf.openChild: pr.passes must not hold an empty name");
    }
    let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (k, v) in b.sections {
        let entry = sections.entry(k.trim().to_string()).or_default();
        for s in v {
            let item = s.trim().to_string();
            if !entry.contains(&item) {
                entry.push(item);
            }
        }
    }
    let passes = b.passes.into_iter().map(|s| s.trim().to_string()).collect();
    let method = match b.method.map(|m| m.trim().to_ascii_lowercase()) {
        Some(m) if !["merge", "squash", "rebase"].contains(&m.as_str()) => {
            bail!("wf.openChild: pr.method must be merge, squash or rebase, got {m:?}")
        }
        m => m,
    };
    Ok(PrBrief { format, sections, passes, merge_only: b.merge_only, method })
}

fn names(text: &str, name: &str) -> bool {
    let (text, name) = (text.to_ascii_lowercase(), name.trim().to_ascii_lowercase());
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    text.match_indices(&name).any(|(i, _)| {
        let before = text[..i].chars().next_back().is_none_or(|c| !word(c));
        let after = text[i + name.len()..].chars().next().is_none_or(|c| !word(c));
        before && after
    })
}

fn names_skill(text: &str, name: &str) -> bool {
    names(text, name) || name.rsplit_once(':').is_some_and(|(_, bare)| names(text, bare))
}

fn publishing_gaps(line: &str, brief: &PrBrief, passes: &[String]) -> Vec<String> {
    let mut gaps = Vec::new();
    if !names_skill(line, &brief.format) {
        gaps.push(format!("the {} format on the Publishing line", brief.format));
    }
    let mut seen: Vec<String> = Vec::new();
    for pass in passes.iter().chain(&brief.passes) {
        if seen.iter().any(|s| s.eq_ignore_ascii_case(pass)) {
            continue;
        }
        seen.push(pass.clone());
        if !names_skill(line, pass) {
            gaps.push(format!("the {pass} pass on the Publishing line"));
        }
    }
    gaps
}

fn fence_step(open: &mut Option<String>, line: &str) -> bool {
    let indent = line.bytes().take_while(|&b| b == b' ').count();
    if indent > 3 {
        return open.is_some();
    }
    let t = &line[indent..];
    let Some(c) = t.chars().next().filter(|c| *c == '`' || *c == '~') else { return open.is_some() };
    let run: String = t.chars().take_while(|x| *x == c).collect();
    if run.len() < 3 {
        return open.is_some();
    }
    let rest = &t[run.len()..];
    match open {
        Some(o) if o.starts_with(c) && run.len() >= o.len() && rest.trim().is_empty() => *open = None,
        Some(_) => {}
        None if c == '`' && rest.contains('`') => return false,
        None => *open = Some(run),
    }
    true
}

fn has_fenced_block(lines: &[&str]) -> bool {
    let mut fence = None;
    for line in lines {
        let was_open = fence.is_some();
        fence_step(&mut fence, line);
        if was_open && fence.is_none() {
            return true;
        }
    }
    false
}

fn headings(body: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut fence = None;
    for (i, line) in body.lines().enumerate() {
        let t = line.trim_start();
        if fence_step(&mut fence, line) {
            continue;
        }
        let level = t.chars().take_while(|c| *c == '#').count();
        if level == 0 || level > 6 || !t[level..].starts_with([' ', '\t']) {
            continue;
        }
        out.push((i, level, t[level..].trim().trim_end_matches('#').trim().to_string()));
    }
    out
}

fn required(brief: &PrBrief) -> BTreeMap<String, Vec<String>> {
    let mut want: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if brief.format.eq_ignore_ascii_case("pr") {
        for (heading, needs) in PR_FORMAT {
            want.insert(heading.to_string(), needs.iter().map(|n| n.to_string()).collect());
        }
    }
    for (heading, needs) in &brief.sections {
        let key = want.keys().find(|k| k.eq_ignore_ascii_case(heading)).cloned().unwrap_or_else(|| heading.clone());
        let list = want.entry(key).or_default();
        for n in needs {
            if !list.contains(n) {
                list.push(n.clone());
            }
        }
    }
    want
}

fn description_gaps(body: &str, brief: &PrBrief, repo: &str, refs: &[(String, String)]) -> Vec<String> {
    let lines: Vec<&str> = body.lines().collect();
    let found = headings(body);
    let mut gaps = Vec::new();
    for (heading, needs) in required(brief) {
        let Some(at) = found.iter().position(|(_, _, t)| t.eq_ignore_ascii_case(&heading)) else {
            gaps.push(format!("the {heading} heading"));
            continue;
        };
        let (start, level, _) = &found[at];
        let end = found[at + 1..].iter().find(|(_, l, _)| l <= level).map_or(lines.len(), |(i, _, _)| *i);
        let section_lines = &lines[start + 1..end];
        let section = section_lines.join("\n").to_ascii_lowercase();
        for need in needs {
            let missing = if need == FENCE {
                !has_fenced_block(section_lines)
            } else {
                !section.contains(&need.to_ascii_lowercase())
            };
            if missing {
                let what = if need == FENCE { "a fenced block".to_string() } else { format!("{need:?}") };
                gaps.push(format!("{what} under {heading}"));
            }
        }
    }
    let found = refs_in(body, repo);
    for (slug, shown) in refs {
        if !found.contains(slug) {
            gaps.push(format!("a \"Refs {shown}\" line"));
        }
    }
    gaps
}

fn refs_in(body: &str, repo: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fence = None;
    for line in body.lines() {
        if fence_step(&mut fence, line) {
            continue;
        }
        let mut words = line.split_whitespace();
        if !words.next().is_some_and(|w| w.trim_end_matches(':').eq_ignore_ascii_case("refs")) {
            continue;
        }
        for w in words {
            let w = w.trim_start_matches('(').trim_end_matches([',', '.', ';', ')']);
            let raw = match w.strip_prefix('#') {
                Some(n) => format!("{repo}#{n}"),
                None => w.to_string(),
            };
            if let Some(i) = parse_issue_only(&raw) {
                out.push(i.slug().to_ascii_lowercase());
            }
        }
    }
    out
}

fn issue_refs(ln: &Link, repo: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for s in [&ln.identity.issue, &ln.identity.parent_issue].into_iter().flatten() {
        if let Some(i) = parse_issue_only(s) {
            let slug = i.slug().to_ascii_lowercase();
            if out.iter().any(|(x, _)| x == &slug) {
                continue;
            }
            let same = match (i.tracker, i.host.as_deref()) {
                (Tracker::Github, _) => i.scope.eq_ignore_ascii_case(repo),
                (Tracker::Gitlab, Some(h)) => format!("{h}/{}", i.scope).eq_ignore_ascii_case(repo),
                _ => false,
            };
            let shown = if same { format!("#{}", i.key) } else { i.slug() };
            out.push((slug, shown));
        }
    }
    out
}

fn part(ln: &Link) -> Option<(u32, u32)> {
    let (n, total) = ln.identity.part.as_deref()?.split_once('/')?;
    Some((n.trim().parse().ok()?, total.trim().parse().ok()?))
}

fn superseded() -> Value {
    json!({"status": "superseded", "detail": "a newer head of this PR was recorded while inspan checked this one"})
}

fn app_superseded() -> Value {
    json!({"status": "superseded", "detail": "the GitHub App configuration changed while inspan checked this PR"})
}

pub(crate) fn chain_label(ids: &[&str]) -> String {
    match ids {
        [] => String::new(),
        [one] => one.to_string(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

struct Step {
    id: String,
    kind: String,
    gate: String,
    scope: String,
}

impl Step {
    fn of(v: &Value) -> Step {
        let s = |k: &str, d: &str| v[k].as_str().unwrap_or(d).to_string();
        Step { id: s("id", "?"), kind: s("kind", "skill"), gate: s("gate", "always"), scope: s("scope", "pr") }
    }
}

struct Plan {
    options: Vec<String>,
    skipped: Vec<String>,
    later: Vec<String>,
    after: Vec<CardStage>,
}

fn matches_paths(step: &Value, files: &[String]) -> bool {
    let Some(globs) = step["paths"].as_array() else { return true };
    let globs: Vec<&str> = globs.iter().filter_map(Value::as_str).collect();
    files.iter().any(|f| globs.iter().any(|g| glob_matches(g, f).unwrap_or(false)))
}

fn plan(delivery: &Value, files: &[String], combined: Option<&[String]>) -> std::result::Result<Plan, String> {
    if let Some(p) = delivery["problem"].as_str() {
        return Err(format!("the delivery slot has a problem ({p})"));
    }
    let last = combined.is_some();
    let mut active = Vec::new();
    let mut skipped = Vec::new();
    for v in delivery["steps"].as_array().into_iter().flatten() {
        let step = Step::of(v);
        if step.scope == "post-handoff" {
            continue;
        }
        if step.scope == "ticket" && !last {
            active.push(step);
            continue;
        }
        let on = if step.scope == "pr" { files } else { combined.unwrap_or(files) };
        if !matches_paths(v, on) {
            skipped.push(format!("{} (no changed file matches its paths)", step.id));
        } else if step.kind == "skill" && v["skill"]["status"] == "missing" {
            skipped.push(format!("{} (its skill no longer resolves)", step.id));
        } else {
            active.push(step);
        }
    }
    let Some(first) = active.first().filter(|s| s.id == "merge" && s.kind == "builtin") else {
        return Err("the delivery slot has no builtin merge stage for this PR".into());
    };
    if first.gate == "never" {
        return Err(
            "the merge stage has gate \"never\", so the ticket runs the inspan-merger checks before merging".into()
        );
    }
    let after: Vec<CardStage> = active[1..]
        .iter()
        .filter(|s| s.scope == "pr" || last)
        .map(|s| CardStage { id: s.id.clone(), scope: s.scope.clone() })
        .collect();
    let mut chain: Vec<&str> = vec!["merge"];
    let mut rest = active[1..].iter();
    let mut later = Vec::new();
    for s in rest.by_ref() {
        let runs_now = s.scope == "pr" || (s.scope == "ticket" && last);
        if s.gate == "chain" && s.kind != "manual" && runs_now {
            chain.push(&s.id);
        } else {
            if s.gate != "never" {
                later.push(s.id.clone());
            }
            break;
        }
    }
    later.extend(rest.filter(|s| s.gate != "never").map(|s| s.id.clone()));
    let mut options: Vec<String> = (1..=chain.len())
        .rev()
        .map(|k| chain_label(&chain[..k]))
        .filter(|o| o.chars().count() <= MAX_OPTION_CHARS)
        .collect();
    if options.len() > MAX_OPTIONS {
        options.drain(..options.len() - MAX_OPTIONS);
    }
    let kept = options.len();
    if kept < chain.len() {
        let mut omitted: Vec<String> = chain[kept..].iter().map(|s| (*s).to_string()).collect();
        omitted.extend(later);
        later = omitted;
    }
    let options = checked_options(&options).map_err(|e| format!("the delivery stages make no valid answers ({e})"))?;
    Ok(Plan { options, skipped, later, after })
}

fn action_line(e: &Event, head: &str, options: &[String], blocker: Option<&str>) -> String {
    let clauses: Vec<String> = options
        .iter()
        .map(|o| match o.as_str() {
            "merge" if options.len() == 1 => "\"merge\" to merge it".to_string(),
            "merge" => "\"merge\" to merge only".to_string(),
            o => {
                let stages = o.strip_prefix("merge and ").or_else(|| o.strip_prefix("merge, ")).unwrap_or(o);
                format!("\"{o}\" to merge and then run {stages}")
            }
        })
        .collect();
    let reply = match clauses.len() {
        n if n > 3 => {
            let quoted: Vec<String> = options.iter().map(|o| format!("\"{o}\"")).collect();
            let (last, init) = quoted.split_last().unwrap_or((&quoted[0], &[]));
            format!("{} or {last} to merge and then run the stages each answer names", init.join(", "))
        }
        _ => clauses.join(", or "),
    };
    let block = blocker
        .map(|b| match e.change.forge {
            Forge::Github => format!(
                " (GitHub blocks it: {b}; an admin can merge it over the block on GitHub, and the board picks that up)"
            ),
            Forge::Gitlab { .. } => {
                format!(" (GitLab blocks it: {b}; once it merges on GitLab, the board picks that up)")
            }
        })
        .unwrap_or_default();
    format!(
        "**ACTION NEEDED:** merge #{} at head {}{block}: reply {}, or review it first, here: {}",
        e.number,
        short(head),
        reply,
        e.url()
    )
}

fn change_requests(pr: &Detail, head: &str) -> String {
    let named: Vec<String> = pr
        .change_requests
        .iter()
        .map(|r| {
            let who = r.author.as_deref().unwrap_or("a deleted account");
            let at = match r.commit.as_deref() {
                Some(c) if same_head(&c.to_ascii_lowercase(), head) => format!("the current head {}", short(head)),
                Some(c) => format!("earlier head {}", short(c)),
                None => "a commit GitHub no longer shows".to_string(),
            };
            format!("by {who} at {at}")
        })
        .collect();
    match named.as_slice() {
        [] => String::new(),
        [one] => format!(", with changes requested {one}"),
        [init @ .., last] => format!(", with changes requested {} and {last}", init.join(", ")),
    }
}

const THREADS_NAMED: usize = 10;

fn thread_line(t: &RequestedChange) -> String {
    let at = match (t.path.as_deref(), t.line) {
        (Some(p), Some(l)) => format!("{p}:{l}"),
        (Some(p), None) => p.to_string(),
        _ => "a review thread".to_string(),
    };
    let who = t.author.as_deref().map(|a| format!(" by {a}")).unwrap_or_default();
    let outdated = if t.outdated { ", outdated" } else { "" };
    let url = if t.url.is_empty() { String::new() } else { format!(" ({}{outdated})", t.url) };
    format!("{at}{who}{url}")
}

#[derive(Clone, Copy, PartialEq)]
enum ReadySource {
    Direct,
    Reconcile,
}

pub(crate) enum AuthorExpectation {
    None,
    AppBot(String),
    Unverified(String),
}

fn format_author(author: Option<&Author>) -> String {
    match author {
        Some(a) if a.bot => format!("{}[bot]", a.login),
        Some(a) => a.login.clone(),
        None => "an unknown author".to_string(),
    }
}

pub(crate) fn author_matches(actual: Option<&Author>, expected_slug: &str) -> bool {
    actual.is_some_and(|a| a.bot && a.login.eq_ignore_ascii_case(expected_slug))
}

pub(crate) fn mismatch_reason_for(r: &ChangeRef, expected: &str, actual: Option<&Author>) -> String {
    let actual_shown = format_author(actual);
    let label = format!("{}#{}", r.key(), r.number);
    format!(
        "{label} was opened by {actual_shown}, not the configured GitHub App bot {expected}[bot]. \
         GitHub blocks Approve and Request changes reviews when the maintainer authors the pull request. \
         Close #{} and reopen it from this worker with App-routed `gh pr create` (not T3's `pull_request_create`), \
         then link and report the new PR, or have a maintainer review and merge #{} manually",
        r.number, r.number
    )
}

fn mismatch_reason(e: &Event, expected: &str, actual: Option<&Author>) -> String {
    mismatch_reason_for(&e.change, expected, actual)
}

fn same_binding(initial: &Link, current: &Link) -> bool {
    !current.closed
        && current.parent == initial.parent
        && current.opened_seq == initial.opened_seq
        && current.binding == initial.binding
}

fn same_or_adopted_binding(initial: &Link, current: &Link) -> bool {
    !current.closed
        && current.opened_seq == initial.opened_seq
        && current.binding == initial.binding
        && (current.parent == initial.parent || current.adopted_from.iter().any(|p| p == &initial.parent))
}

const REFUSED_AUTHOR_PREFIX: &str = "refused_pr_author:";
const WORKER_PR_PROVENANCE_PREFIX: &str = "worker_pr_provenance:";

pub(crate) fn refused_author_key(repo: &str, number: u64) -> String {
    format!("{REFUSED_AUTHOR_PREFIX}{}#{number}", repo.to_ascii_lowercase())
}

pub(crate) fn worker_pr_provenance_key(repo: &str, number: u64) -> String {
    format!("{WORKER_PR_PROVENANCE_PREFIX}{}#{number}", repo.to_ascii_lowercase())
}

fn mismatch_detail(e: &Event) -> String {
    format!(
        "close #{} and reopen it with App-routed `gh pr create` (not `pull_request_create`), \
         or send a blocker to the orchestrator so the operator can decide",
        e.number
    )
}

fn mismatch_payload(e: &Event, expected: &str, actual: Option<&Author>, told: bool) -> Value {
    let mut out = json!({
        "status": "refused",
        "reason": mismatch_reason(e, expected, actual),
        "expectedAuthor": format!("{expected}[bot]"),
        "actualAuthor": actual.map(|a| format_author(Some(a))),
        "detail": mismatch_detail(e),
    });
    if told {
        out["told"] = json!(true);
    }
    out
}

impl Wf {
    pub(crate) fn github_app_cache_path(&self) -> PathBuf {
        match self.store.path().parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(dir) => crate::github_app::GithubApp::cache_path(dir),
            None => crate::github_app::GithubApp::default_cache_path(),
        }
    }

    pub(crate) async fn github_app_slug(&self, cfg: &GithubAppConfig) -> Result<String> {
        let app = crate::github_app::GithubApp::new(cfg, self.github_app_cache_path())?;
        self.github_app_slug_with(cfg, &app).await
    }

    async fn github_app_slug_with(&self, cfg: &GithubAppConfig, app: &crate::github_app::GithubApp) -> Result<String> {
        let key = format!("{}@{}", cfg.app_id.key(), cfg.api());
        if let Some((cached_key, slug)) = self.github_app_slug.lock().unwrap_or_else(|e| e.into_inner()).clone()
            && cached_key == key
        {
            return Ok(slug);
        }
        let slug = app.slug(self.clock.now()).await?;
        *self.github_app_slug.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, slug.clone()));
        Ok(slug)
    }

    pub(crate) async fn expected_pr_author_for(&self, r: &ChangeRef) -> AuthorExpectation {
        if r.forge != Forge::Github {
            return AuthorExpectation::None;
        }
        let Some(cfg) = self.config().github_app.clone() else {
            return AuthorExpectation::None;
        };
        let repo = r.key();
        let label = format!("{repo}#{}", r.number);
        let Some((owner, name)) = crate::github_app::split_repo(&repo) else {
            return AuthorExpectation::None;
        };
        let app = match crate::github_app::GithubApp::new(&cfg, self.github_app_cache_path()) {
            Ok(app) => app,
            Err(err) => {
                return AuthorExpectation::Unverified(format!(
                    "inspan could not verify the configured GitHub App bot for {label} ({err:#})"
                ));
            }
        };
        match app.routes_repo(owner, name, self.clock.now()).await {
            Ok(false) => AuthorExpectation::None,
            Ok(true) => match self.github_app_slug_with(&cfg, &app).await {
                Ok(slug) => AuthorExpectation::AppBot(slug),
                Err(err) => AuthorExpectation::Unverified(format!(
                    "inspan could not read the configured GitHub App bot slug for {label} ({err:#})"
                )),
            },
            Err(err) => AuthorExpectation::Unverified(format!(
                "inspan could not verify whether the configured GitHub App routes {repo} ({err:#})"
            )),
        }
    }

    async fn expected_pr_author(&self, e: &Event) -> AuthorExpectation {
        self.expected_pr_author_for(&e.change).await
    }

    pub(crate) fn is_tracked_worker_pr(&self, repo: &str, number: u64) -> Result<bool> {
        if self.store.meta_get(&refused_author_key(repo, number))?.is_some()
            || self.store.meta_get(&worker_pr_provenance_key(repo, number))?.is_some()
        {
            return Ok(true);
        }
        Ok(self.store.links_open()?.into_iter().any(|l| {
            l.role == "worker"
                && l.pr.as_ref().is_some_and(|p| {
                    (p.repo.eq_ignore_ascii_case(repo) && p.number == number)
                        || p.followups.iter().any(|(r, n)| r.eq_ignore_ascii_case(repo) && *n == number)
                })
        }))
    }

    pub(crate) async fn verify_pr_author_for(
        &self,
        r: &ChangeRef,
        actual: Option<&Author>,
    ) -> std::result::Result<(), String> {
        match self.expected_pr_author_for(r).await {
            AuthorExpectation::None => Ok(()),
            AuthorExpectation::AppBot(expected) if author_matches(actual, &expected) => Ok(()),
            AuthorExpectation::AppBot(expected) => Err(mismatch_reason_for(r, &expected, actual)),
            AuthorExpectation::Unverified(why) => Err(why),
        }
    }

    fn binding_still_matches(
        &self,
        me: &str,
        initial_ln: &Link,
        initial_ticket: Option<&Link>,
        allow_adopted: bool,
    ) -> Result<bool> {
        let Some(cur) = self.store.link_get(me)? else {
            return Ok(false);
        };
        let worker_ok =
            if allow_adopted { same_or_adopted_binding(initial_ln, &cur) } else { same_binding(initial_ln, &cur) };
        if !worker_ok {
            return Ok(false);
        }
        if cur.parent == initial_ln.parent {
            if let Some(t) = initial_ticket {
                let Some(cur_t) = self.store.link_get(&t.child)? else {
                    return Ok(false);
                };
                if !same_binding(t, &cur_t) {
                    return Ok(false);
                }
            }
        } else if self.store.link_get(&cur.parent)?.is_none_or(|t| t.closed) {
            return Ok(false);
        }
        Ok(true)
    }

    fn retire_refused_pr_locked(
        &self,
        wl: &mut Link,
        e: &Event,
        expected: &str,
        actual: Option<&Author>,
    ) -> Result<()> {
        self.store.meta_set(&refused_author_key(&e.repo, e.number), &self.new_id())?;
        let stale_cards: Vec<Card> = self
            .cards()?
            .into_iter()
            .filter(|c| {
                c.worker.is_none()
                    && c.pr.as_ref().is_some_and(|p| p.repo.eq_ignore_ascii_case(&e.repo) && p.number == e.number)
                    && (c.kind == "gate"
                        || (c.kind == "report"
                            && c.options.iter().any(|o| {
                                o.eq_ignore_ascii_case("merge")
                                    || o.eq_ignore_ascii_case("requeue")
                                    || o.eq_ignore_ascii_case("ok")
                            })))
            })
            .collect();
        let mut changed = false;
        if !stale_cards.is_empty() {
            let seqs: Vec<i64> = stale_cards.iter().map(|c| c.seq).collect();
            let mut tickets: Vec<String> = Vec::new();
            for tid in stale_cards.iter().filter_map(|c| c.ticket.as_ref()) {
                if !tickets.contains(tid) {
                    tickets.push(tid.clone());
                }
            }
            let trefs: Vec<&str> = tickets.iter().map(String::as_str).collect();
            let note = format!(
                "refused: opened by {} instead of configured GitHub App bot {expected}[bot]",
                format_author(actual)
            );
            self.store.waiting_resolve_releasing(BOARD, &seqs, &trefs, &note, &self.now())?;
            for tid in &tickets {
                self.sync_merge_gate_pr(tid)?;
                self.sync_relay_gate(tid)?;
            }
            changed = true;
        }
        if self.store.merge_wait_remove(&e.repo, e.number)? {
            changed = true;
        }
        if self.answered_get(&e.repo, e.number)?.is_some() {
            self.answered_drop(&e.repo, e.number)?;
            changed = true;
        }
        let owns_worker_gate = match &wl.worker_gate_pr {
            Some((r, n)) => r.eq_ignore_ascii_case(&e.repo) && *n == e.number,
            None => wl
                .pr
                .as_ref()
                .is_none_or(|p| !p.primary_refused && p.repo.eq_ignore_ascii_case(&e.repo) && p.number == e.number),
        };
        if owns_worker_gate && wl.gate.as_deref() == Some("merge") {
            wl.gate = None;
            wl.gate_since = None;
            wl.worker_gate_pr = None;
            changed = true;
        }
        if wl
            .pr
            .as_ref()
            .is_some_and(|p| !p.primary_refused && p.repo.eq_ignore_ascii_case(&e.repo) && p.number == e.number)
        {
            if wl.pr.as_ref().is_some_and(|p| p.followups.is_empty()) {
                wl.pr = None;
            } else if let Some(lp) = wl.pr.as_mut() {
                lp.stop_waiting();
                lp.primary_refused = true;
            }
            wl.pr_checked = None;
            changed = true;
        } else if let Some(lp) = wl.pr.as_mut() {
            let before = lp.followups.len();
            lp.followups.retain(|(r, n)| !(r.eq_ignore_ascii_case(&e.repo) && *n == e.number));
            if lp.followups.len() != before {
                changed = true;
            }
            if lp.primary_refused && lp.followups.is_empty() {
                wl.pr = None;
                changed = true;
            }
        }
        if changed {
            self.changed();
        }
        Ok(())
    }

    fn worker_issue_node(&self, link: &Link, issue: &str) -> Option<String> {
        if link.identity.issue_node.is_some() {
            return link.identity.issue_node.clone();
        }
        let parent = self.store.link_get(&link.parent).ok().flatten()?;
        parent.identity.issue.as_deref().filter(|pi| self.same_issue_slug(pi, issue)).and(parent.identity.issue_node)
    }

    pub(crate) async fn pr_call(&self, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        let opened = args["event"] == "opened";
        let initial_binding = if opened {
            caller.and_then(|me| {
                let l = self.store.link_get(me).ok().flatten().filter(|l| l.role == "worker" && !l.closed)?;
                let ticket = self
                    .store
                    .link_get(&l.parent)
                    .ok()
                    .flatten()
                    .filter(|t| !t.closed)
                    .map(|t| (t.child, t.opened_seq, t.binding));
                Some((l.parent, l.opened_seq, l.binding, ticket))
            })
        } else {
            None
        };
        let mut out = Box::pin(self.pr_event(caller, rep, args)).await?;
        if !out.is_object() || out["status"] == "superseded" || out["status"] == "refused" {
            return Ok(out);
        }
        out["watchGuidance"] = json!(WATCH_GUIDANCE);
        if opened
            && let Some(me) = caller
            && let Some((parent, opened_seq, binding, ticket)) = initial_binding
            && let Some(link) = self.store.link_get(me).ok().flatten().filter(|l| {
                l.role == "worker"
                    && !l.closed
                    && l.opened_seq == opened_seq
                    && l.binding == binding
                    && (l.parent == parent || l.adopted_from.iter().any(|p| p == &parent))
            })
            && (link.parent != parent
                || ticket.as_ref().is_none_or(|(tid, t_seq, t_bind)| {
                    self.store
                        .link_get(tid)
                        .ok()
                        .flatten()
                        .is_some_and(|t| !t.closed && t.opened_seq == *t_seq && t.binding == *t_bind)
                }))
            && let Some(issue) = link.identity.issue.as_deref()
            && let Some(v) = self
                .move_issue_status(issue, STATUS_IN_REVIEW, None, self.worker_issue_node(&link, issue).as_deref())
                .await
        {
            out["issueStatus"] = v;
        }
        Ok(out)
    }

    pub(crate) async fn merged_part_status(&self, repo: &str, number: u64) {
        if let Err(e) = self.move_merged_part(repo, number).await {
            tracing::warn!("moving the Status after {repo}#{number} merged failed: {e:#}");
        }
    }

    async fn move_merged_part(&self, repo: &str, number: u64) -> Result<()> {
        let key = |issue: &str| {
            let (o, r, n) =
                parse_github_issue_only(issue)?.github_parts().map(|(o, r, n)| (o.to_string(), r.to_string(), n))?;
            Some((self.canonical_github_repo(&format!("{o}/{r}")).to_ascii_lowercase(), n))
        };
        let mut found = self.merged_part(repo, number)?;
        let mut locked = None;
        for _ in 0..3 {
            let Some((repo_key, issue_number)) = found.as_ref().and_then(|(_, issue, _, _)| key(issue)) else {
                return Ok(());
            };
            let guard = self.issue_status_guard(&repo_key, issue_number).await;
            found = self.merged_part(repo, number)?;
            if found.as_ref().and_then(|(_, issue, _, _)| key(issue)) == Some((repo_key, issue_number)) {
                locked = Some(guard);
                break;
            }
        }
        let (Some(_status), Some((wl, issue, n, total))) = (locked, found) else { return Ok(()) };
        let node = self.worker_issue_node(&wl, &issue);
        let Some(v) = self.move_issue_status_held(&issue, STATUS_IN_PROGRESS, None, node.as_deref()).await else {
            return Ok(());
        };
        let note = match (v["set"] == true, v["changed"] == true, v["message"].as_str()) {
            (true, true, _) => {
                format!("{} merged PR {n}/{total}, so inspan moved {issue} back to In progress", wl.label)
            }
            (true, false, _) => return Ok(()),
            (false, _, Some(m)) => {
                format!("{} merged PR {n}/{total}, but {issue}'s Status did not move: {m}", wl.label)
            }
            (false, _, None) => return Ok(()),
        };
        let _g = self.lock.lock().await;
        self.handled(&wl.child, &wl.parent, &note)?;
        self.changed();
        Ok(())
    }

    fn merged_part(&self, repo: &str, number: u64) -> Result<Option<(Link, String, u32, u32)>> {
        let workers: Vec<Link> = self.store.links_all()?.into_iter().filter(|l| l.role == "worker").collect();
        let Some(wl) = workers.iter().find(|l| {
            l.pr.as_ref().is_some_and(|p| {
                (!p.primary_refused && p.repo == repo && p.number == number)
                    || p.followups.iter().any(|(r, n)| r == repo && *n == number)
            })
        }) else {
            return Ok(None);
        };
        let Some((n, total)) = wl.identity.part.as_deref().and_then(parse_part) else { return Ok(None) };
        let Some(issue) = wl.identity.issue.as_deref().filter(|_| n < total) else { return Ok(None) };
        let later_opened = workers.iter().any(|l| {
            l.pr.is_some()
                && l.parent == wl.parent
                && l.identity.issue.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(issue))
                && l.identity.part.as_deref().and_then(parse_part).is_some_and(|(m, _)| m > n)
        });
        Ok((!later_opened).then(|| (wl.clone(), issue.to_string(), n, total)))
    }

    fn app_policy_changed(&self, e: &Event, app_before: &Option<crate::config::GithubAppConfig>) -> bool {
        e.change.forge == Forge::Github && self.config().github_app != *app_before
    }

    async fn pr_event(&self, caller: Option<&str>, rep: &Reported, args: Value) -> Result<Value> {
        let me = caller.filter(|c| !c.is_empty()).ok_or_else(|| anyhow!(NO_CALLER))?;
        let args = if args.is_null() { json!({}) } else { args };
        let a: PrArgs = serde_json::from_value(args).map_err(|e| anyhow!("wf.pr: {e}"))?;
        let linked = self.store.link_get(me)?.is_some();
        let e = Event::checked(a, &*self.host, &self.config().forges, linked)?;
        if !linked {
            return self.loose_report(me, &e).await;
        }
        let (initial_ln, initial_ticket, initial_parent, app_before, refused_before, updated_needs_author_check) = {
            let _g = self.lock.lock().await;
            let (ln, ticket) = self.route(me, &e)?;
            let parent_link = self.store.link_get(&ln.parent)?.filter(|t| !t.closed);
            let app_before = self.config().github_app.clone();
            let refused_before = self.store.meta_get(&refused_author_key(&e.repo, e.number))?;
            let updated_needs_author_check = e.kind == Kind::Updated
                && e.change.forge == Forge::Github
                && app_before.is_some()
                && refused_before.is_some();
            if e.kind == Kind::Updated
                && !updated_needs_author_check
                && let Ok(ticket) = &ticket
                && !ln.pr.as_ref().is_some_and(|p| p.no_ci)
            {
                return self.pr_updated_locked(me, &ln, ticket, &e);
            }
            (ln, ticket, parent_link, app_before, refused_before, updated_needs_author_check)
        };
        let captured_ticket = initial_ticket.as_ref().ok().or(initial_parent.as_ref());
        let allow_adopted = e.kind == Kind::Opened;
        let mut prefetched_pr: Option<Detail> = None;
        if e.kind == Kind::Opened {
            let unverified_extra = e.no_ci.then_some(
                "inspan could not verify PR authorship against the configured GitHub App; verify the PR author on GitHub before advancing to merge.",
            );
            match self.expected_pr_author(&e).await {
                AuthorExpectation::None => {}
                AuthorExpectation::Unverified(why) => {
                    if initial_ticket.is_ok()
                        && !self.app_policy_changed(&e, &app_before)
                        && let Some(done) = self.checked_before(me, &e, &why)?
                    {
                        return Ok(done);
                    }
                    let ln = {
                        let _g = self.lock.lock().await;
                        if !self.binding_still_matches(me, &initial_ln, captured_ticket, true)? {
                            return Ok(superseded());
                        }
                        if self.app_policy_changed(&e, &app_before) {
                            return Ok(app_superseded());
                        }
                        self.store.meta_set(&worker_pr_provenance_key(&e.repo, e.number), &self.now())?;
                        let mut wl =
                            self.store.link_get(me)?.ok_or_else(|| anyhow!("wf.pr: this thread has no parent link"))?;
                        self.touch(&mut wl)?;
                        self.store.link_save(&wl)?;
                        wl
                    };
                    return self
                        .to_ticket(me, &ln, captured_ticket, &app_before, None, &e, &why, unverified_extra, true)
                        .await;
                }
                AuthorExpectation::AppBot(expected) => match self.read_pr(&e.repo, e.number).await {
                    Ok(pr) => {
                        if !author_matches(pr.author.as_ref(), &expected) {
                            return self
                                .refuse_opened_author(
                                    me,
                                    &initial_ln,
                                    captured_ticket,
                                    &app_before,
                                    &e,
                                    &expected,
                                    pr.author.as_ref(),
                                )
                                .await;
                        }
                        prefetched_pr = Some(pr);
                    }
                    Err(err) => {
                        let why = format!("inspan could not read {} on {} ({err:#})", e.label(), e.forge());
                        if initial_ticket.is_ok()
                            && !self.app_policy_changed(&e, &app_before)
                            && let Some(done) = self.checked_before(me, &e, &why)?
                        {
                            return Ok(done);
                        }
                        let ln = {
                            let _g = self.lock.lock().await;
                            if !self.binding_still_matches(me, &initial_ln, captured_ticket, true)? {
                                return Ok(superseded());
                            }
                            if self.app_policy_changed(&e, &app_before) {
                                return Ok(app_superseded());
                            }
                            self.store.meta_set(&worker_pr_provenance_key(&e.repo, e.number), &self.now())?;
                            let mut wl = self
                                .store
                                .link_get(me)?
                                .ok_or_else(|| anyhow!("wf.pr: this thread has no parent link"))?;
                            self.touch(&mut wl)?;
                            self.store.link_save(&wl)?;
                            wl
                        };
                        return self
                            .to_ticket(me, &ln, captured_ticket, &app_before, None, &e, &why, unverified_extra, true)
                            .await;
                    }
                },
            }
        } else if updated_needs_author_check {
            match self.expected_pr_author(&e).await {
                AuthorExpectation::None => {}
                AuthorExpectation::Unverified(why) => {
                    let _g = self.lock.lock().await;
                    if !self.binding_still_matches(me, &initial_ln, captured_ticket, false)? {
                        return Ok(superseded());
                    }
                    if self.app_policy_changed(&e, &app_before) {
                        return Ok(app_superseded());
                    }
                    return Ok(json!({"status": "refused", "reason": why}));
                }
                AuthorExpectation::AppBot(expected) => match self.read_pr(&e.repo, e.number).await {
                    Ok(pr) if !author_matches(pr.author.as_ref(), &expected) => {
                        return self
                            .refuse_opened_author(
                                me,
                                &initial_ln,
                                captured_ticket,
                                &app_before,
                                &e,
                                &expected,
                                pr.author.as_ref(),
                            )
                            .await;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let _g = self.lock.lock().await;
                        if !self.binding_still_matches(me, &initial_ln, captured_ticket, false)? {
                            return Ok(superseded());
                        }
                        if self.app_policy_changed(&e, &app_before) {
                            return Ok(app_superseded());
                        }
                        let reason =
                            format!("inspan could not verify {}'s author on {} ({err:#})", e.label(), e.forge());
                        return Ok(json!({"status": "refused", "reason": reason}));
                    }
                },
            }
            let _g = self.lock.lock().await;
            if !self.binding_still_matches(me, &initial_ln, captured_ticket, false)? {
                return Ok(superseded());
            }
            if self.app_policy_changed(&e, &app_before) {
                return Ok(app_superseded());
            }
            if self.store.meta_get(&refused_author_key(&e.repo, e.number))? != refused_before {
                return Ok(superseded());
            }
            let (ln, ticket) = self.route(me, &e)?;
            if let Ok(ticket) = &ticket
                && !ln.pr.as_ref().is_some_and(|p| p.no_ci)
            {
                return self.pr_updated_locked(me, &ln, ticket, &e);
            }
        }
        let fallback_ready = e.kind == Kind::Ready
            && (initial_ticket.is_err()
                || initial_ln.brief.as_ref().is_some_and(|b| b.merge_only)
                || initial_ln.pr.as_ref().is_some_and(|p| p.no_ci));
        if fallback_ready
            && let Some(refused) = Box::pin(self.check_fallback_ready_author(
                me,
                &initial_ln,
                captured_ticket,
                &app_before,
                &e,
                ReadySource::Direct,
            ))
            .await?
        {
            return Ok(refused);
        }
        let (ln, ticket) = {
            let _g = self.lock.lock().await;
            if !self.binding_still_matches(me, &initial_ln, captured_ticket, allow_adopted)? {
                return Ok(superseded());
            }
            if self.app_policy_changed(&e, &app_before) {
                return Ok(app_superseded());
            }
            if e.kind == Kind::Updated
                && e.change.forge == Forge::Github
                && (self.store.meta_get(&refused_author_key(&e.repo, e.number))? != refused_before
                    || (!updated_needs_author_check
                        && self.config().github_app.is_some()
                        && self.store.meta_get(&refused_author_key(&e.repo, e.number))?.is_some()))
            {
                return Ok(superseded());
            }
            let (mut ln, ticket) = self.route(me, &e)?;
            let followup =
                ln.pr.as_ref().is_some_and(|p| !p.primary_refused && (p.repo != e.repo || p.number != e.number));
            let defer_opened = e.kind == Kind::Opened && ticket.is_ok();
            if !defer_opened && (e.kind != Kind::Ready || followup) {
                ln = self.remember(me, &e, &e.head, false, true)?;
            }
            (ln, ticket)
        };
        let ticket = match ticket {
            Ok(t) => t,
            Err(why) => {
                let verified = !ln.pr.as_ref().is_some_and(|p| p.no_ci);
                return Box::pin(self.to_ticket(
                    me,
                    &ln,
                    captured_ticket,
                    &app_before,
                    Some(&refused_before),
                    &e,
                    &why,
                    None,
                    verified,
                ))
                .await;
            }
        };
        match e.kind {
            Kind::Opened => Box::pin(self.pr_opened(me, rep, &ln, &ticket, &app_before, &e, prefetched_pr)).await,
            Kind::Updated => {
                let why = "this repo runs no CI on PRs, so the ticket runs the brief's checks on the new head";
                Box::pin(self.to_ticket(
                    me,
                    &ln,
                    Some(&ticket),
                    &app_before,
                    Some(&refused_before),
                    &e,
                    why,
                    None,
                    true,
                ))
                .await
            }
            Kind::Ready if ln.brief.as_ref().is_some_and(|b| b.merge_only) => {
                self.reach.hit(ReachPoint::MergeOnlyFallback);
                let why = "the ticket launched this as a targeted fix PR, which takes merge-only delivery";
                Box::pin(self.to_ticket(me, &ln, Some(&ticket), &app_before, None, &e, why, None, true)).await
            }
            Kind::Ready if ln.pr.as_ref().is_some_and(|p| p.no_ci) => {
                let why = "this repo runs no CI on PRs, so the ticket runs the brief's checks on the PR head";
                Box::pin(self.to_ticket(me, &ln, Some(&ticket), &app_before, None, &e, why, None, false)).await
            }
            Kind::Ready => Box::pin(self.pr_ready(me, rep, &ln, &ticket, &e, ReadySource::Direct)).await,
        }
    }

    async fn loose_report(&self, me: &str, e: &Event) -> Result<Value> {
        if e.kind == Kind::Ready {
            bail!("wf.pr: ready needs an inspan link; this thread's PR shows on the board, and the user merges it");
        }
        if e.number > i32::MAX as u64 {
            bail!("wf.pr: pr {} is not a pull request number", e.number);
        }
        let _g = self.lock.lock().await;
        if self.store.link_get(me)?.is_some() {
            bail!("wf.pr: this thread joined an inspan link while reporting; call wf.pr again");
        }
        let stored = self.store.loose_pr_get(&e.repo, e.number)?;
        if stored.as_ref().is_some_and(|k| k.thread != me && k.ended_at.is_none() && !k.source.yields()) {
            bail!("wf.pr: {} is on the board for another thread's report; tell the user about the PR directly", e.url);
        }
        let kept = stored.filter(|k| k.thread == me);
        let none = || {
            anyhow!(
                "wf.pr: this thread has no open parent link and reported no open board issue with wf.issue; \
                 tell the user about the PR directly"
            )
        };
        let dismissed = |k: &LoosePr| -> Result<bool> {
            Ok(self.store.new_issues()?.iter().any(|(_, i)| {
                i.thread == k.thread
                    && i.dismissed_at.is_some()
                    && match &k.issue_node {
                        Some(node) => i.github.node_id.as_ref() == Some(node),
                        None => {
                            i.url.eq_ignore_ascii_case(&k.issue)
                                || format!("{}#{}", i.repo, i.number).eq_ignore_ascii_case(&k.issue_ref)
                        }
                    }
            }))
        };
        let mut row = match (e.issue.as_deref(), kept) {
            (None, Some(k)) if !dismissed(&k)? => {
                let mut r = k;
                r.url = e.url.clone();
                r.ended_at = None;
                r
            }
            (named, kept) => {
                let issue = self.loose_issue(me, &e.repo, named)?.ok_or_else(none)?;
                let mut r = self.loose_row(me, &issue, &e.url, &e.repo, e.number);
                if let Some(k) = kept {
                    r.at = k.at;
                }
                r
            }
        };
        row.source = LooseSource::Report;
        row.head = Some(e.head.clone());
        row.head_at = Some(self.now());
        self.loose_save(&row)?;
        self.changed();
        let message = if self.config().board.reconcile_idle_minutes == 0 {
            format!("{} shows in the board's PRs in progress for {}", row.url, row.issue_ref)
        } else {
            format!(
                "{} shows in the board's PRs in progress for {} once the board's next reconcile reads it open",
                row.url, row.issue_ref
            )
        };
        Ok(json!({"status": "loose", "pr": row.url, "issue": row.issue, "message": message}))
    }

    fn route(&self, me: &str, e: &Event) -> Result<(Link, std::result::Result<Link, String>)> {
        let ln = self.store.link_get(me)?.filter(|l| !l.closed).ok_or_else(|| {
            anyhow!("wf.pr: this thread has no open parent link; tell the user about the PR directly")
        })?;
        let policy = self.config().link_policy(ln.parent_role.as_deref(), &ln.role);
        let ticket = self.store.link_get(&ln.parent)?.filter(|t| !t.closed && t.parent == BOARD);
        let other = ln.pr.as_ref().filter(|p| !p.primary_refused && (p.repo != e.repo || p.number != e.number));
        let why = if ln.parent == BOARD {
            Some("this thread reports to the board itself".to_string())
        } else if !policy.relay {
            self.reach.hit(ReachPoint::RelayOffFallback);
            Some("relay is off for this link in inspan's roles config".into())
        } else if ticket.is_none() {
            Some("the ticket reports to an overseer thread, not to the board".into())
        } else {
            other.map(|p| format!("this worker already sent {}#{}, so this one is a follow-up PR", p.repo, p.number))
        };
        Ok(match (why, ticket) {
            (None, Some(t)) => (ln, Ok(t)),
            (why, _) => (ln, Err(why.unwrap_or_default())),
        })
    }

    fn touch(&self, ln: &mut Link) -> Result<()> {
        ln.last_up = self.now();
        ln.nudges = 0;
        ln.escalated = false;
        self.retire_escalation(ln, crate::wf::REPORTED_AGAIN)?;
        Ok(())
    }

    fn remember(&self, me: &str, e: &Event, head: &str, waiting: bool, touch_up: bool) -> Result<Link> {
        let mut ln = self.store.link_get(me)?.ok_or_else(|| anyhow!("wf.pr: this thread has no parent link"))?;
        match ln.pr.as_mut() {
            Some(p) if p.primary_refused => {
                p.repo = e.repo.clone();
                p.number = e.number;
                p.head = head.into();
                p.waiting = waiting;
                p.waiting_since = waiting.then(|| self.now());
                p.no_ci = e.no_ci;
                p.primary_refused = false;
                p.followups.retain(|(r, n)| !(r.eq_ignore_ascii_case(&e.repo) && *n == e.number));
            }
            Some(p) if p.repo == e.repo && p.number == e.number => {
                if e.kind == Kind::Ready || !same_head(&p.head, head) {
                    let kept = waiting && p.waiting && same_head(&p.head, head);
                    p.waiting_since = match (waiting, kept) {
                        (false, _) => None,
                        (true, true) => p.waiting_since.take().or_else(|| Some(self.now())),
                        (true, false) => Some(self.now()),
                    };
                    p.head = head.into();
                    p.waiting = waiting;
                } else if head.len() > p.head.len() {
                    p.head = head.into();
                }
                if e.kind == Kind::Opened {
                    p.no_ci = e.no_ci;
                }
            }
            Some(p) => {
                self.reach.hit(ReachPoint::PrFollowupRecorded);
                let other = (e.repo.clone(), e.number);
                if !p.followups.contains(&other) {
                    p.followups.push(other);
                }
            }
            None => {
                let (repo, number, no_ci) = (e.repo.clone(), e.number, e.no_ci);
                let waiting_since = waiting.then(|| self.now());
                ln.pr = Some(LinkPr {
                    repo,
                    number,
                    head: head.into(),
                    waiting,
                    waiting_since,
                    no_ci,
                    followups: Vec::new(),
                    primary_refused: false,
                });
            }
        }
        if touch_up {
            self.touch(&mut ln)?;
        }
        self.store.link_save(&ln)?;
        Ok(ln)
    }

    #[allow(clippy::too_many_arguments)]
    async fn fallback(
        &self,
        me: &str,
        ln: &Link,
        ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        why: &str,
        extra: Option<&str>,
        checks_verified: bool,
    ) -> Result<Value> {
        self.send_to_ticket(me, ln, ticket, app_before, None, e, why, extra, Some(ln.pr.clone()), None, checks_verified)
            .await
    }

    fn moved_on(&self, me: &str, seen: &Link, ticket: Option<&Link>) -> Result<bool> {
        if self.store.link_get(me)?.is_none_or(|l| !same_binding(seen, &l) || l.pr != seen.pr) {
            return Ok(true);
        }
        if let Some(t) = ticket
            && self.store.link_get(&t.child)?.is_none_or(|cur| !same_binding(t, &cur))
        {
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn handled(&self, worker: &str, ticket: &str, note: &str) -> Result<String> {
        let h = self.store.msg_new(WATCHER, ticket, HANDLED, note, &self.now())?;
        if let Some(mut wl) = self.store.link_get(worker)? {
            wl.unread.push(h.clone());
            self.store.link_save(&wl)?;
        }
        Ok(h)
    }

    fn event_text(ln: &Link, e: &Event, checks_verified: bool) -> (&'static str, Option<String>, String) {
        let part = ln.identity.part.as_deref().map(|p| format!("PR {p}")).unwrap_or_else(|| "PR".into());
        let (n, url, head) = (e.number, e.url(), &e.head);
        let (kind, gate, mut body) = match e.kind {
            Kind::Opened => {
                let checks = if e.no_ci { "none in this repo" } else { "pending" };
                (
                    "event",
                    None,
                    format!("{part} opened: #{n} {url}, head {head}\nPublishing: {}\nChecks: {checks}", e.publishing),
                )
            }
            Kind::Updated => ("event", None, format!("{part} updated: #{n}, head {head}")),
            Kind::Ready => {
                let suffix = if checks_verified { ", checks passed" } else { "" };
                ("gate", Some("merge".into()), format!("{part} ready to merge: #{n}, head {head}{suffix}, here: {url}"))
            }
        };
        if let Some(b) = &e.body {
            body.push('\n');
            body.push_str(b);
        }
        (kind, gate, body)
    }

    #[allow(clippy::too_many_arguments)]
    async fn to_ticket(
        &self,
        me: &str,
        ln: &Link,
        ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        refused_before: Option<&Option<String>>,
        e: &Event,
        why: &str,
        extra: Option<&str>,
        checks_verified: bool,
    ) -> Result<Value> {
        self.send_to_ticket(me, ln, ticket, app_before, refused_before, e, why, extra, None, None, checks_verified)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_to_ticket(
        &self,
        me: &str,
        ln: &Link,
        ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        refused_before: Option<&Option<String>>,
        e: &Event,
        why: &str,
        extra: Option<&str>,
        expect_pr: Option<Option<LinkPr>>,
        remember_opened: Option<RememberOpened>,
        checks_verified: bool,
    ) -> Result<Value> {
        let (kind, gate, mut body) = Self::event_text(ln, e, checks_verified);
        if let Some(x) = extra {
            body.push('\n');
            body.push_str(x);
        }
        body.push_str(&format!("\n\ninspan left this to the ticket: {why}."));
        let ticket_binding = ticket.map(|t| (t.child.clone(), t.opened_seq, t.binding));
        let worker_gate_pr = (kind == "gate" && gate.as_deref() == Some("merge")).then(|| (e.repo.clone(), e.number));
        let expect_refused = (e.kind == Kind::Updated && e.change.forge == Forge::Github)
            .then(|| (refused_author_key(&e.repo, e.number), refused_before.cloned().flatten()));
        let args = SendArgs {
            kind: kind.into(),
            body,
            ask: None,
            cause: None,
            gate,
            wake: None,
            options: None,
            ready_at: None,
            ready_when: None,
            plan: None,
            expect_pr,
            expect_binding: Some(ExpectedBinding {
                parent: ln.parent.clone(),
                opened_seq: ln.opened_seq,
                binding: ln.binding,
                ticket: ticket_binding,
                allow_adopted: e.kind == Kind::Opened,
                github_app: (e.change.forge == Forge::Github).then(|| app_before.clone()),
                expect_refused,
            }),
            worker_gate_pr,
            remember_opened,
        };
        let (mut out, _) = Box::pin(self.send(me, args)).await?;
        if out["status"] == "superseded" {
            return Ok(out);
        }
        out["status"] = json!("ticket");
        out["why"] = json!(why);
        Ok(out)
    }

    async fn slots_of(&self, me: &str, rep: &Reported) -> Result<Value> {
        let ctx = self.slot_ctx(Some(me), rep, None, None).await?;
        let r = self.resolve_slots(&ctx, &[]).await?;
        let mut warnings = Vec::new();
        let active = self.active_profile("pr", Some(me), &r, None, None, &mut warnings).await?;
        for w in warnings {
            tracing::warn!("wf.pr: {w}");
        }
        Ok(r.all_with(&Caps::Unchecked, active.as_ref()))
    }

    async fn read_pr(&self, repo: &str, number: u64) -> Result<Detail> {
        match self.host.view(&ChangeRef::of_key(repo, number)).await? {
            Viewed::Found(d) => Ok(*d),
            Viewed::NotFound => bail!("{repo}#{number} is not a pull request"),
            Viewed::Refused(e) => bail!("{e}"),
        }
    }

    fn checked_before(&self, me: &str, e: &Event, why: &str) -> Result<Option<Value>> {
        let Some(ln) = self.store.link_get(me)?.filter(|l| !l.closed) else { return Ok(None) };
        let Some(h) = ln.pr_checked.clone() else { return Ok(None) };
        let (_, _, text) = Self::event_text(&ln, e, true);
        let earlier = self
            .store
            .msg_get(&h)?
            .filter(|m| m.from == me && m.kind == "event" && m.body == text && crate::board::sent_under(m, &ln));
        Ok(earlier.map(|_| {
            json!({"status": "open", "handle": h,
                "detail": format!("{why}, but inspan already checked this same report; send wf.pr ready once the checks pass")})
        }))
    }

    #[allow(clippy::too_many_arguments)]
    async fn opened_fallback(
        &self,
        me: &str,
        ln: &Link,
        ticket: &Link,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        why: &str,
        extra: Option<&str>,
    ) -> Result<Value> {
        let remember = RememberOpened {
            prev_pr: ln.pr.clone(),
            repo: e.repo.clone(),
            number: e.number,
            head: e.head.clone(),
            no_ci: e.no_ci,
        };
        self.send_to_ticket(me, ln, Some(ticket), app_before, None, e, why, extra, None, Some(remember), true).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn pr_opened(
        &self,
        me: &str,
        rep: &Reported,
        ln: &Link,
        ticket: &Link,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        prefetched_pr: Option<Detail>,
    ) -> Result<Value> {
        let Some(brief) = ln.brief.clone().filter(|b| !b.format.is_empty()) else {
            let why = "the ticket's wf.openChild gave no PR format to check the description against";
            return self.opened_fallback(me, ln, ticket, app_before, e, why, None).await;
        };
        let passes: Vec<String> = match self.slots_of(me, rep).await {
            Ok(eff) => eff["passes"]["skills"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["ref"].as_str().or(s["name"].as_str()).map(String::from))
                .collect(),
            Err(err) => {
                let why = format!("inspan could not resolve the passes slot ({err:#})");
                if !self.app_policy_changed(e, app_before)
                    && let Some(done) = self.checked_before(me, e, &why)?
                {
                    return Ok(done);
                }
                return self.opened_fallback(me, ln, ticket, app_before, e, &why, None).await;
            }
        };
        let pr = match prefetched_pr {
            Some(pr) => pr,
            None => match self.read_pr(&e.repo, e.number).await {
                Ok(pr) => pr,
                Err(err) => {
                    let why = format!("inspan could not read {} on {} ({err:#})", e.label(), e.forge());
                    if !self.app_policy_changed(e, app_before)
                        && let Some(done) = self.checked_before(me, e, &why)?
                    {
                        return Ok(done);
                    }
                    return self.opened_fallback(me, ln, ticket, app_before, e, &why, None).await;
                }
            },
        };
        let mut gaps = publishing_gaps(&e.publishing, &brief, &passes);
        gaps.extend(description_gaps(&pr.body, &brief, &e.repo, &issue_refs(ln, &e.repo)));
        if gaps.is_empty() && e.no_ci {
            let why = "this repo runs no CI on PRs, so the ticket runs the brief's checks on the PR head";
            let extra = "inspan checked the description and the Publishing line, and both hold.";
            return self.opened_fallback(me, ln, ticket, app_before, e, why, Some(extra)).await;
        }
        let _g = self.lock.lock().await;
        let _cfg = if e.change.forge == Forge::Github { Some(self.config_publish_lock.lock().await) } else { None };
        if self.app_policy_changed(e, app_before) {
            return Ok(app_superseded());
        }
        let pr_ok = |l: &Link| {
            l.pr == ln.pr
                || (ln.pr.as_ref().is_none_or(|p| p.primary_refused)
                    && l.pr.as_ref().is_some_and(|p| {
                        !p.primary_refused && p.repo == e.repo && p.number == e.number && same_head(&p.head, &e.head)
                    }))
        };
        let Some(cur) = self.store.link_get(me)?.filter(|l| same_or_adopted_binding(ln, l) && pr_ok(l)) else {
            return Ok(superseded());
        };
        let Some(cur_ticket) = self
            .store
            .link_get(&cur.parent)?
            .filter(|t| !t.closed && t.parent == BOARD && (cur.parent != ln.parent || same_binding(ticket, t)))
        else {
            return Ok(superseded());
        };
        let wl = self.remember(me, e, &e.head, false, true)?;
        let (_, _, text) = Self::event_text(&wl, e, true);
        let h = self
            .store
            .msg_once(me, &cur_ticket.child, "event", &text, &self.now(), |m| crate::board::sent_under(m, &wl))?;
        let checked = gaps.is_empty().then(|| h.clone());
        self.store.link_edit(me, |l| {
            let same = same_binding(&wl, l) && l.pr == wl.pr;
            if same {
                l.pr_checked = checked;
            }
            same
        })?;
        if !gaps.is_empty() {
            let missing = gaps.join("; ");
            let message = format!(
                "Rewrite #{}'s description through the Publishing section of the inspan-worker procedure: {missing}.",
                e.number
            );
            let note = format!(
                "{} opened {} ({h}); inspan sent the worker the rewrite request, as it is missing {missing}",
                wl.label,
                e.url()
            );
            self.handled(me, &cur_ticket.child, &note)?;
            return Ok(json!({"status": "rewrite", "handle": h, "message": message, "missing": gaps,
                "detail": "do what message says, then send wf.pr opened again for this PR"}));
        }
        let note = format!(
            "{} opened {} at head {} ({h}); inspan checked its description and Publishing line",
            wl.label,
            e.url(),
            e.short()
        );
        self.handled(me, &cur_ticket.child, &note)?;
        Ok(json!({"status": "open", "handle": h,
            "detail": "inspan checked the description and the Publishing line; send wf.pr ready once the checks pass"}))
    }

    fn pr_updated_locked(&self, me: &str, prev: &Link, ticket: &Link, e: &Event) -> Result<Value> {
        let moved = prev.pr.as_ref().is_none_or(|p| !same_head(&p.head, &e.head));
        let mut wl = self.remember(me, e, &e.head, false, true)?;
        let (_, _, text) = Self::event_text(&wl, e, true);
        let h = self.store.msg_new(me, &ticket.child, "event", &text, &self.now())?;
        let stale = |c: &Card| {
            c.kind == "gate"
                && c.worker.is_none()
                && c.ticket.as_deref() == Some(ticket.child.as_str())
                && c.pr.as_ref().is_some_and(|p| {
                    p.repo == e.repo && p.number == e.number && p.head.as_ref().is_some_and(|h| !same_head(h, &e.head))
                })
        };
        let old: Vec<Card> = self.cards()?.into_iter().filter(stale).collect();
        let ids: Vec<String> = old.iter().map(|c| c.id.clone()).collect();
        if !old.is_empty() {
            let seqs: Vec<i64> = old.iter().map(|c| c.seq).collect();
            let note = format!("superseded: the PR moved to head {}", e.short());
            self.store.waiting_resolve_releasing(BOARD, &seqs, &[ticket.child.as_str()], &note, &self.now())?;
            self.sync_merge_gate_pr(&ticket.child)?;
            self.sync_relay_gate(&ticket.child)?;
            self.changed();
        }
        if moved && wl.gate.as_deref() == Some("merge") {
            wl.gate = None;
            wl.gate_since = None;
            wl.worker_gate_pr = None;
            self.store.link_save(&wl)?;
        }
        let what = e.body.as_deref().map(|b| format!(": {}", crate::t3::truncate_chars(b, 120))).unwrap_or_default();
        let dropped = if ids.is_empty() {
            String::new()
        } else {
            format!("; inspan dropped merge card {} for the old head", ids.join(", "))
        };
        let note = format!("{} moved {} to head {} ({h}){what}{dropped}", wl.label, e.url(), e.short());
        self.handled(me, &ticket.child, &note)?;
        Ok(json!({"status": "recorded", "handle": h, "dropped": ids,
            "detail": "inspan recorded the new head; send wf.pr ready for it once its checks pass"}))
    }

    pub(crate) fn queue_worker_reply(&self, worker: &str, body: &str) -> Result<()> {
        let h = self.store.msg_new(WATCHER, worker, "reply", body, &self.now())?;
        let text = format!("{}\n{body}", header("reply", WATCHER, &h, None));
        self.store.outbox_push(worker, &text, &h, &self.now())
    }

    async fn unresolved_threads(&self, e: &Event, open: u64) -> String {
        let threads: Vec<RequestedChange> = match self.host.requested_changes(&e.change).await {
            Ok(Some(c)) => c.items.into_iter().filter(|i| i.path.is_some()).collect(),
            Ok(None) => Vec::new(),
            Err(err) => {
                tracing::warn!("wf.pr: could not list the unresolved review threads on {}: {err:#}", e.label());
                Vec::new()
            }
        };
        let s = if open == 1 { "" } else { "s" };
        let mut reason = format!(
            "{} has {open} unresolved review thread{s}, and its base branch requires every review thread resolved, \
             so {} blocks the merge",
            e.label(),
            e.forge()
        );
        if !threads.is_empty() {
            let named: Vec<String> = threads.iter().take(THREADS_NAMED).map(thread_line).collect();
            reason.push_str(&format!(": {}", named.join("; ")));
            if threads.len() > THREADS_NAMED {
                reason.push_str(&format!("; and {} more", threads.len() - THREADS_NAMED));
            }
        }
        reason.push_str(
            ". Resolve each bot thread a pushed fix answers; a thread a person opened is theirs to resolve, \
             so name it to the user instead. Then send ready again",
        );
        reason
    }

    #[allow(clippy::too_many_arguments)]
    async fn refuse_opened_author(
        &self,
        me: &str,
        initial_ln: &Link,
        initial_ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        expected: &str,
        actual: Option<&Author>,
    ) -> Result<Value> {
        let _g = self.lock.lock().await;
        if !self.binding_still_matches(me, initial_ln, initial_ticket, e.kind == Kind::Opened)? {
            return Ok(superseded());
        }
        if self.app_policy_changed(e, app_before) {
            return Ok(app_superseded());
        }
        let Some(mut wl) = self.store.link_get(me)?.filter(|l| !l.closed) else {
            return Ok(superseded());
        };
        self.retire_refused_pr_locked(&mut wl, e, expected, actual)?;
        self.touch(&mut wl)?;
        self.store.link_save(&wl)?;
        if let Some(ticket) = self.store.link_get(&wl.parent)?.filter(|t| !t.closed && t.parent == BOARD) {
            let note = format!(
                "{} opened {}, but {} shows author {} instead of the configured GitHub App bot {expected}[bot]; inspan refused opened before merge",
                wl.label,
                e.url(),
                e.forge(),
                format_author(actual)
            );
            self.handled(me, &ticket.child, &note)?;
        }
        Ok(mismatch_payload(e, expected, actual, false))
    }

    #[allow(clippy::too_many_arguments)]
    async fn refuse_ready_author(
        &self,
        me: &str,
        ln: &Link,
        ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        source: ReadySource,
        expected: &str,
        actual: Option<&Author>,
    ) -> Result<Value> {
        let reason = mismatch_reason(e, expected, actual);
        let _g = self.lock.lock().await;
        if !self.binding_still_matches(me, ln, ticket, false)? {
            return Ok(superseded());
        }
        if self.app_policy_changed(e, app_before) {
            return Ok(app_superseded());
        }
        if source == ReadySource::Direct {
            if let Some(mut wl) = self.store.link_get(me)?.filter(|l| !l.closed) {
                self.retire_refused_pr_locked(&mut wl, e, expected, actual)?;
                self.touch(&mut wl)?;
                self.store.link_save(&wl)?;
                let board_ticket = ticket.filter(|t| t.parent == BOARD).map(|t| t.child.clone()).or_else(|| {
                    self.store
                        .link_get(&wl.parent)
                        .ok()
                        .flatten()
                        .filter(|t| !t.closed && t.parent == BOARD)
                        .map(|t| t.child)
                });
                if let Some(tid) = board_ticket {
                    let note = format!(
                        "{} sent ready for {} at head {}, but {} shows author {} instead of the configured GitHub App bot {expected}[bot]; inspan refused ready before merge",
                        wl.label,
                        e.url(),
                        e.short(),
                        e.forge(),
                        format_author(actual)
                    );
                    self.handled(me, &tid, &note)?;
                }
            }
            return Ok(mismatch_payload(e, expected, actual, false));
        }
        if self.moved_on(me, ln, ticket)? {
            return Ok(superseded());
        }
        let body = format!("inspan could not open the merge gate for {}: {reason}.", e.url());
        self.queue_worker_reply(me, &body)?;
        if let Some(mut wl) = self.store.link_get(me)? {
            self.retire_refused_pr_locked(&mut wl, e, expected, actual)?;
            self.store.link_save(&wl)?;
            if let Some(tid) = ticket.filter(|t| t.parent == BOARD).map(|t| t.child.clone()).or_else(|| {
                self.store
                    .link_get(&wl.parent)
                    .ok()
                    .flatten()
                    .filter(|t| !t.closed && t.parent == BOARD)
                    .map(|t| t.child)
            }) {
                let note = format!(
                    "{} ready recheck for {} at head {} found author {} instead of the configured GitHub App bot {expected}[bot]; inspan refused ready before merge",
                    wl.label,
                    e.url(),
                    e.short(),
                    format_author(actual)
                );
                self.handled(me, &tid, &note)?;
            }
        }
        Ok(mismatch_payload(e, expected, actual, true))
    }

    #[allow(clippy::too_many_arguments)]
    async fn check_fallback_ready_author(
        &self,
        me: &str,
        ln: &Link,
        ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        source: ReadySource,
    ) -> Result<Option<Value>> {
        match self.expected_pr_author(e).await {
            AuthorExpectation::None => Ok(None),
            AuthorExpectation::Unverified(why) => {
                Ok(Some(self.refuse_ready(me, ln, ticket, app_before, e, source, why).await?))
            }
            AuthorExpectation::AppBot(expected) => match self.read_pr(&e.repo, e.number).await {
                Ok(pr) if pr.change.state != State::Open => {
                    let state = pr.change.state.as_str().to_ascii_lowercase();
                    Ok(Some(
                        self.refuse_ready(me, ln, ticket, app_before, e, source, format!("{} is {state}", e.label()))
                            .await?,
                    ))
                }
                Ok(pr) if !author_matches(pr.author.as_ref(), &expected) => Ok(Some(
                    self.refuse_ready_author(me, ln, ticket, app_before, e, source, &expected, pr.author.as_ref())
                        .await?,
                )),
                Ok(_) => Ok(None),
                Err(err) => {
                    let why = format!("inspan could not read {} on {} ({err:#})", e.label(), e.forge());
                    Ok(Some(self.refuse_ready(me, ln, ticket, app_before, e, source, why).await?))
                }
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn refuse_ready(
        &self,
        me: &str,
        ln: &Link,
        ticket: Option<&Link>,
        app_before: &Option<crate::config::GithubAppConfig>,
        e: &Event,
        source: ReadySource,
        reason: String,
    ) -> Result<Value> {
        let _g = self.lock.lock().await;
        if !self.binding_still_matches(me, ln, ticket, false)? {
            return Ok(superseded());
        }
        if self.app_policy_changed(e, app_before) {
            return Ok(app_superseded());
        }
        if source == ReadySource::Direct {
            if let Some(mut wl) = self.store.link_get(me)?.filter(|l| !l.closed) {
                self.touch(&mut wl)?;
                self.store.link_save(&wl)?;
                self.store.link_stop_waiting(me, |p| {
                    p.repo == e.repo && p.number == e.number && same_head(&p.head, &e.head)
                })?;
            }
            return Ok(json!({"status": "refused", "reason": reason}));
        }
        if self.moved_on(me, ln, ticket)? {
            return Ok(superseded());
        }
        let body = format!("inspan could not open the merge gate for {}: {reason}.", e.url());
        self.queue_worker_reply(me, &body)?;
        if let Some(mut wl) = self.store.link_get(me)?
            && let Some(lp) = wl.pr.as_mut()
        {
            lp.stop_waiting();
            self.store.link_save(&wl)?;
        }
        Ok(json!({"status": "refused", "reason": reason, "told": true}))
    }

    async fn pr_ready(
        &self,
        me: &str,
        rep: &Reported,
        ln: &Link,
        ticket: &Link,
        e: &Event,
        source: ReadySource,
    ) -> Result<Value> {
        let app_before = self.config().github_app.clone();
        let expected_author = match self.expected_pr_author(e).await {
            AuthorExpectation::None => None,
            AuthorExpectation::AppBot(slug) => Some(slug),
            AuthorExpectation::Unverified(why) => {
                return self.refuse_ready(me, ln, Some(ticket), &app_before, e, source, why).await;
            }
        };
        let pr = match self.read_pr(&e.repo, e.number).await {
            Ok(pr) => pr,
            Err(err) => {
                if expected_author.is_some() {
                    let reason = format!("inspan could not verify {}'s author on {} ({err:#})", e.label(), e.forge());
                    return self.refuse_ready(me, ln, Some(ticket), &app_before, e, source, reason).await;
                }
                let why = format!("inspan could not read {} on {} ({err:#})", e.label(), e.forge());
                return self.fallback(me, ln, Some(ticket), &app_before, e, &why, None, false).await;
            }
        };
        let head = pr.change.head.clone();
        if pr.change.state != State::Open {
            let state = pr.change.state.as_str().to_ascii_lowercase();
            return self
                .refuse_ready(me, ln, Some(ticket), &app_before, e, source, format!("{} is {state}", e.label()))
                .await;
        }
        if let Some(expected) = expected_author
            && !author_matches(pr.author.as_ref(), &expected)
        {
            return self
                .refuse_ready_author(me, ln, Some(ticket), &app_before, e, source, &expected, pr.author.as_ref())
                .await;
        }
        if pr.change.draft {
            let reason = format!("{} is a draft; mark it ready for review, then send ready again", e.label());
            return self.refuse_ready(me, ln, Some(ticket), &app_before, e, source, reason).await;
        }
        if !same_head(&head, &e.head) {
            let reason = format!(
                "the head moved: {} shows {} at {head}; send wf.pr updated for it, then ready once its checks pass",
                e.forge(),
                e.label()
            );
            return self.refuse_ready(me, ln, Some(ticket), &app_before, e, source, reason).await;
        }
        let state = pr.change.merge_state.as_str();
        let checks = check_state(&pr.change);
        let pending = match (&checks, state) {
            (CheckState::Pending(p), _) => Some(format!("checks still running: {p}")),
            (CheckState::Passed(_), "UNKNOWN") => Some(format!("{} is still computing the merge state", e.forge())),
            _ => None,
        };
        let non_success = match checks {
            CheckState::Failing(f) => {
                let _g = self.lock.lock().await;
                if self.moved_on(me, ln, Some(ticket))? {
                    return Ok(superseded());
                }
                if self.app_policy_changed(e, &app_before) {
                    return Ok(app_superseded());
                }
                if source == ReadySource::Reconcile {
                    let body = format!(
                        "A check failed on {} at head {}: {f}. Fix it and push, then send wf.pr updated, and ready once the checks pass.",
                        e.url(),
                        short(&head)
                    );
                    self.queue_worker_reply(me, &body)?;
                }
                let note = format!(
                    "{} sent ready for {} at head {}, but a check failed: {f}; inspan sent it back to the worker",
                    ln.label,
                    e.url(),
                    short(&head)
                );
                self.handled(me, &ticket.child, &note)?;
                self.remember(me, e, &head, false, source == ReadySource::Direct)?;
                let mut out = json!({"status": "failing", "checks": f,
                    "detail": "fix the failing checks and push, then send wf.pr updated, and ready once they pass"});
                if source == ReadySource::Reconcile {
                    out["told"] = json!(true);
                }
                return Ok(out);
            }
            CheckState::Unread => {
                let what = match e.change.forge {
                    Forge::Github => "GitHub shows no finished check run",
                    Forge::Gitlab { .. } => "GitLab shows no finished pipeline",
                };
                let why = format!("{what} at head {}, so inspan cannot verify the checks", short(&head));
                return self.fallback(me, ln, Some(ticket), &app_before, e, &why, None, false).await;
            }
            CheckState::Passed(settled) => settled,
            CheckState::Pending(_) => Vec::new(),
        };
        if let Some(wait) = pending {
            if source == ReadySource::Direct && rep != &Reported::default() {
                let _ = self.slot_ctx(Some(me), rep, None, None).await;
            }
            let _g = self.lock.lock().await;
            if self.moved_on(me, ln, Some(ticket))? {
                return Ok(superseded());
            }
            if self.app_policy_changed(e, &app_before) {
                return Ok(app_superseded());
            }
            let was_waiting =
                self.store.link_get(me)?.and_then(|l| l.pr).is_some_and(|p| p.waiting && same_head(&p.head, &head));
            self.remember(me, e, &head, true, source == ReadySource::Direct)?;
            if !was_waiting {
                let note = format!(
                    "{} sent ready for {} at head {}; inspan is waiting ({wait})",
                    ln.label,
                    e.url(),
                    short(&head)
                );
                self.handled(me, &ticket.child, &note)?;
            }
            let reconcile = self.config().board.reconcile_idle_minutes > 0;
            let detail = if reconcile {
                "inspan opens the merge gate once they finish; a failed check comes back to you as a reply"
            } else {
                "PR reconcile is off, so send wf.pr ready again once they finish"
            };
            return Ok(json!({"status": "waiting", "pending": wait, "detail": detail}));
        }
        if state == "DIRTY" {
            let reason = format!(
                "{} has a merge conflict; rebase it on the default branch, then send updated and ready",
                e.label()
            );
            return self.refuse_ready(me, ln, Some(ticket), &app_before, e, source, reason).await;
        }
        if let Some(open) = pr.change.blocking_threads.filter(|n| *n > 0) {
            let reason = self.unresolved_threads(e, open).await;
            return self.refuse_ready(me, ln, Some(ticket), &app_before, e, source, reason).await;
        }
        let blocker = matches!(state, "BLOCKED" | "BEHIND").then(|| {
            let review =
                pr.change.review_decision.as_ref().map(|r| format!(", review decision {r}")).unwrap_or_default();
            format!("merge state {state}{review}{}", change_requests(&pr, &head))
        });
        let files = pr.files.clone();
        if pr.more_files {
            self.reach.hit(ReachPoint::PrFilesPaginatedFallback);
            return self
                .fallback(
                    me,
                    ln,
                    Some(ticket),
                    &app_before,
                    e,
                    "the PR changes more than 100 files, past what inspan reads",
                    None,
                    true,
                )
                .await;
        }
        let Some((n, total)) = part(ln) else {
            let why = "the worker's link has no part n/N, so inspan cannot tell whether this is the ticket's last PR";
            return self.fallback(me, ln, Some(ticket), &app_before, e, why, None, true).await;
        };
        let delivery = match self.slots_of(me, rep).await {
            Ok(eff) => eff["delivery"].clone(),
            Err(err) => {
                let why = format!("inspan could not resolve the delivery slot ({err:#})");
                return self.fallback(me, ln, Some(ticket), &app_before, e, &why, None, true).await;
            }
        };
        let combined = match n >= total {
            false => None,
            true => match self.ticket_files(me, ticket, e, &files, &delivery).await {
                Ok(c) => Some(c),
                Err(why) => return self.fallback(me, ln, Some(ticket), &app_before, e, &why, None, true).await,
            },
        };
        let plan = match plan(&delivery, &files, combined.as_deref()) {
            Ok(p) => p,
            Err(why) => {
                let extra = blocker.as_deref().map(|b| format!("Forge blocks merge: {b}."));
                return self.fallback(me, ln, Some(ticket), &app_before, e, &why, extra.as_deref(), true).await;
            }
        };
        let mut body = action_line(e, &head, &plan.options, blocker.as_deref());
        let advisory = pr.change.checks.as_ref().map(|c| c.advisory.clone()).unwrap_or_default();
        let every = if advisory.is_empty() { "Every check" } else { "Every required check" };
        let mut checks_summary = if non_success.is_empty() {
            format!("{every} passed at head {head}.")
        } else {
            format!("{every} met merge policy at head {head} (settled non-success: {}).", non_success.join(", "))
        };
        if !advisory.is_empty() {
            checks_summary.push_str(&format!(" Not required, so not waited on: {}.", advisory.join(", ")));
        }
        body.push_str(&format!("\n\n{checks_summary} A merge approval holds for this head only."));
        if !plan.later.is_empty() {
            body.push_str(&format!("\nLater stages open their own gate: {}.", plan.later.join(", ")));
        }
        if !plan.skipped.is_empty() {
            body.push_str(&format!("\nSkipped for this PR: {}.", plan.skipped.join(", ")));
        }
        let _g = self.lock.lock().await;
        if self.moved_on(me, ln, Some(ticket))? {
            return Ok(superseded());
        }
        if self.app_policy_changed(e, &app_before) {
            return Ok(app_superseded());
        }
        let Some(mut t) = self.store.link_get(&ticket.child)?.filter(|t| same_binding(ticket, t)) else {
            return Ok(superseded());
        };
        let h = self.store.msg_new(me, &t.child, "gate", &body, &self.now())?;
        let mut other_ready = false;
        self.resolve_cards(
            |c| {
                let same_ticket =
                    c.kind == "gate" && c.worker.is_none() && c.ticket.as_deref() == Some(t.child.as_str());
                if same_ticket && c.pr.as_ref().is_some_and(|p| p.ready && (p.repo != e.repo || p.number != e.number)) {
                    other_ready = true;
                }
                same_ticket && c.pr.as_ref().is_some_and(|p| p.repo == e.repo && p.number == e.number)
            },
            "superseded by a newer merge gate",
        )?;
        let card = self.card_add_replacing(
            NewCard {
                kind: "gate",
                label: Some(&t.label),
                ticket: Some(&t.child),
                link: t.link.as_deref(),
                body: &body,
                handle: Some(&h),
                options: Some(plan.options.clone()),
                pr: Some(CardPr {
                    repo: e.repo.clone(),
                    number: e.number,
                    head: Some(head.clone()),
                    ready: true,
                    pull_request_id: pr.change.id.clone(),
                    after: Some(plan.after.clone()),
                    ..CardPr::default()
                }),
                approval: None,
                offer: None,
                worker: None,
                blocker: crate::board::Blocker::default(),
                escalation: None,
                watch: None,
            },
            Some((&e.repo, e.number)),
        )?;
        if other_ready {
            self.reach.hit(ReachPoint::TwoReadyCardsOneTicket);
        }
        if t.gate.as_deref().is_none_or(|g| g == "merge" || g.starts_with("relay:")) {
            let already_merge = t.gate.as_deref() == Some("merge");
            t.gate = Some("merge".into());
            t.gate_since = Some(self.now());
            if !already_merge {
                t.gate_pr = Some((e.repo.clone(), e.number));
            }
            t.nudges = 0;
            t.escalated = false;
            self.store.link_save(&t)?;
        }
        let mut wl = self.remember(me, e, &head, false, source == ReadySource::Direct)?;
        if wl.gate.is_none() {
            wl.gate = Some("merge".into());
            wl.gate_since = Some(self.now());
            wl.worker_gate_pr = Some((e.repo.clone(), e.number));
            self.store.link_save(&wl)?;
        }
        let quoted: Vec<String> = plan.options.iter().map(|o| json!(o).to_string()).collect();
        let mut note = format!(
            "{} sent ready for {} ({h}); inspan checked it on {} at head {} and opened merge card {card} with {}",
            ln.label,
            e.url(),
            e.forge(),
            short(&head),
            quoted.join(", ")
        );
        if let Some(b) = &blocker {
            note.push_str(&format!("; {} blocks it: {b}", e.forge()));
        }
        if !plan.skipped.is_empty() {
            note.push_str(&format!("; skipped {}", plan.skipped.join(", ")));
        }
        self.handled(me, &t.child, &note)?;
        self.changed();
        let mut out = json!({"status": "gated", "card": card, "options": plan.options, "head": head,
            "detail": format!("on the user's board as card {card}; \"Merged ... Hand off.\" arrives once it merges")});
        if !advisory.is_empty() {
            out["advisory"] = json!(advisory);
        }
        Ok(out)
    }

    async fn ticket_files(
        &self,
        me: &str,
        ticket: &Link,
        current: &Event,
        files: &[String],
        delivery: &Value,
    ) -> std::result::Result<Vec<String>, String> {
        let needs =
            delivery["steps"].as_array().into_iter().flatten().any(|s| s["scope"] == "ticket" && s["paths"].is_array());
        let mut all: Vec<String> = files.to_vec();
        if !needs {
            return Ok(all);
        }
        let siblings = self.store.children(&ticket.child, false).map_err(|e| format!("{e:#}"))?;
        let mut prs: Vec<(String, u64)> = Vec::new();
        let mut push_pr = |repo: String, number: u64| {
            let key = (repo, number);
            if (key.0 != current.repo || key.1 != current.number) && !prs.contains(&key) {
                prs.push(key);
            }
        };
        for s in siblings.into_iter().filter(|s| s.role == "worker") {
            let Some(p) = &s.pr else {
                if s.child != me && s.closed_how.as_deref() == Some("handoff") {
                    return Err(format!(
                        "{} handed off without sending its PR through wf.pr, so inspan cannot gather the ticket's changed files",
                        s.label
                    ));
                }
                continue;
            };
            if s.child != me && !p.primary_refused {
                push_pr(p.repo.clone(), p.number);
            }
            for (repo, number) in &p.followups {
                push_pr(repo.clone(), *number);
            }
        }
        for (repo, number) in prs {
            let pr = self.read_pr(&repo, number).await.map_err(|err| {
                let forge = ChangeRef::of_key(&repo, number).forge.name();
                format!("inspan could not read {repo}#{number} on {forge} ({err:#})")
            })?;
            if pr.change.state == State::Closed {
                continue;
            }
            if pr.more_files {
                return Err(format!("{repo}#{number} changes more than 100 files, past what inspan reads"));
            }
            for f in pr.files {
                if !all.contains(&f) {
                    all.push(f);
                }
            }
        }
        Ok(all)
    }

    pub(crate) fn release_ready_worker(
        &self,
        ticket: &str,
        repo: &str,
        number: u64,
        head: &str,
    ) -> Result<Vec<String>> {
        let mut told = Vec::new();
        for mut wl in self.store.children(ticket, true)? {
            let ours =
                wl.pr.as_ref().is_some_and(|p| p.repo == repo && p.number == number && !same_head(head, &p.head));
            if wl.role != "worker" || !ours || wl.gate.as_deref() != Some("merge") {
                continue;
            }
            wl.gate = None;
            wl.gate_since = None;
            wl.worker_gate_pr = None;
            self.store.link_save(&wl)?;
            let body = format!(
                "The head of {} moved to {} outside this thread, so inspan dropped its merge card. Send wf.pr updated for the new head, and ready once its checks pass.",
                self.host.url(&ChangeRef::of_key(repo, number)),
                short(head)
            );
            self.queue_worker_reply(&wl.child, &body)?;
            told.push(wl.child);
        }
        Ok(told)
    }

    pub(crate) fn ready_waiting(&self) -> Result<Vec<(Link, LinkPr)>> {
        Ok(self
            .store
            .links_open()?
            .into_iter()
            .filter_map(|l| l.pr.clone().filter(|p| p.waiting).map(|p| (l, p)))
            .collect())
    }

    pub(crate) async fn retry_ready(&self, worker: &Link, p: &LinkPr) -> Result<(String, bool)> {
        let e = Event::of_link(p, &*self.host);
        let (ln, ticket, parent_ticket, app_before) = {
            let _g = self.lock.lock().await;
            let (ln, ticket) = self.route(&worker.child, &e)?;
            let parent_ticket = self.store.link_get(&ln.parent)?.filter(|t| !t.closed);
            let app_before = self.config().github_app.clone();
            (ln, ticket, parent_ticket, app_before)
        };
        if ln.pr.as_ref() != Some(p) {
            return Ok((format!("{} ready recheck: superseded", e.label()), false));
        }
        let out = match ticket {
            Ok(t) => self.pr_ready(&worker.child, &Reported::default(), &ln, &t, &e, ReadySource::Reconcile).await?,
            Err(why) => {
                match self
                    .check_fallback_ready_author(
                        &worker.child,
                        &ln,
                        parent_ticket.as_ref(),
                        &app_before,
                        &e,
                        ReadySource::Reconcile,
                    )
                    .await?
                {
                    Some(refused) => refused,
                    None => {
                        self.fallback(&worker.child, &ln, parent_ticket.as_ref(), &app_before, &e, &why, None, true)
                            .await?
                    }
                }
            }
        };
        let status = out["status"].as_str().unwrap_or_default().to_string();
        let told = out["told"] == true;
        Ok((format!("{} ready recheck: {status}", e.label()), told))
    }
}

#[cfg(test)]
mod tests {
    use super::refs_in;

    #[test]
    fn refs_lines_read_jira_keys_in_upper_case_only() {
        assert!(refs_in("Refs: utf-8\nRefs c3-38035\n", "acme/widgets").is_empty());
        assert_eq!(refs_in("Refs: utf-8, C3-38035, #4\n", "acme/widgets"), ["c3-38035", "acme/widgets#4"]);
    }
}
