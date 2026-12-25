use std::sync::Arc;

use anyhow::{Result, bail};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};

use crate::board::parse_github_issue_only;
use crate::codehost::{
    Author, Branch, Change, ChangeRef, ChangeReply, ChangeRequest, ClosingIssue, ClosingPr, CodeHost, Detail, Forge,
    Landed, Landing, Named, OpenChange, OpenRead, REQUESTED_CHANGES_CAP, Read, RequestedChange, RequestedChanges,
    Rollup, State, Viewed,
};
use crate::github::{GitHub, check_deadline, errors, owner_batches, owner_read};
use crate::markdown::clip;
use crate::report_state::{IssueAsk, IssueFacts, ReadOutcome};
use crate::review_text::{EXCERPT_CHARS, clean, summary};
use crate::t3::BoxFut;

const BATCH: usize = 100;
const SETTLED: &[&str] = &["SUCCESS", "CANCELLED", "SKIPPED", "NEUTRAL"];

const PR_FIELDS: &str = "fragment F on PullRequest { id title state isDraft headRefOid headRefName baseRefName \
isCrossRepository author { __typename login } mergeStateStatus reviewDecision \
isMergeQueueEnabled isInMergeQueue mergeQueueEntry { position } mergeCommit { oid } mergedAt closedAt \
timelineItems(last: 1, itemTypes: [REMOVED_FROM_MERGE_QUEUE_EVENT]) { nodes { ... on RemovedFromMergeQueueEvent { \
reason createdAt } } } closingIssuesReferences(first: 10) { pageInfo { hasNextPage } nodes { id number repository { nameWithOwner } } } }";
const THREAD_FIELDS: &str = "fragment T on PullRequest { reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { isResolved } } \
baseRef { refUpdateRule { requiresConversationResolution } rules(first: 20) { pageInfo { hasNextPage } \
nodes { type parameters { ... on PullRequestParameters { requiredReviewThreadResolution } } } } } }";
const VIEW_PR: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { \
viewerDefaultMergeMethod pullRequest(number: $number) { id title state isDraft headRefOid headRefName baseRefName \
isCrossRepository mergeStateStatus reviewDecision body \
author { __typename login } \
isMergeQueueEnabled isInMergeQueue mergeQueueEntry { position } mergeCommit { oid } \
closingIssuesReferences(first: 10) { pageInfo { hasNextPage } nodes { id number repository { nameWithOwner } } } \
latestOpinionatedReviews(first: 100) { nodes { state author { login } commit { oid } } } \
files(first: 100) { pageInfo { hasNextPage } nodes { path } }";
const ENQUEUE_PR: &str = "mutation($id: ID!, $head: GitObjectID!) { enqueuePullRequest(input: { \
pullRequestId: $id, expectedHeadOid: $head }) { mergeQueueEntry { position } } }";
const MERGE_PR: &str = "mutation($id: ID!, $head: GitObjectID!, $method: PullRequestMergeMethod!) { \
mergePullRequest(input: { pullRequestId: $id, expectedHeadOid: $head, mergeMethod: $method }) { \
pullRequest { mergeCommit { oid } } } }";
const PR_BRANCH: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { \
pullRequest(number: $number) { id state headRefName headRefOid isCrossRepository headRef { id target { oid } } } } }";
const REQUESTED_CHANGES: &str = "query RequestedChanges($owner: String!, $name: String!, $number: Int!) { \
repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
reviewThreads(first: 100) { nodes { id isResolved isOutdated path line originalLine \
opening: comments(first: 1) { totalCount nodes { url body author { login } } } \
latest: comments(last: 1) { nodes { body author { login } } } } } \
latestOpinionatedReviews(first: 100) { nodes { id state url body author { __typename login } } } } } }";
const CLOSING_PAGE: usize = 100;
const CLOSING_PAGES: usize = 5;
const CLOSING_PRS: &str = "includeClosedPrs: false) { pageInfo { hasNextPage endCursor } \
nodes { number url state repository { id nameWithOwner } } }";
const OPEN_PRS: &str = "nameWithOwner pullRequests(states: OPEN, first: 100, \
orderBy: { field: UPDATED_AT, direction: DESC }) { nodes { number url title author { __typename login } } }";
const ISSUE_FIELDS: &str = "fragment I on Issue { id number state closedAt createdAt repository { id nameWithOwner } }";
const DELETE_REF: &str = "mutation($ref: ID!) { deleteRef(input: { refId: $ref }) { clientMutationId } }";

pub struct GithubHost(Arc<dyn GitHub>);

impl GithubHost {
    pub fn new(github: Arc<dyn GitHub>) -> GithubHost {
        GithubHost(github)
    }
}

fn checks(number: &str) -> String {
    let required = format!("isRequired(pullRequestNumber: {number})");
    format!(
        "commits(last: 1) {{ nodes {{ commit {{ oid statusCheckRollup {{ contexts(first: 100) {{ \
pageInfo {{ hasNextPage }} nodes {{ __typename ... on CheckRun {{ name status conclusion {required} }} \
... on StatusContext {{ context state {required} }} }} }} }} }} }} }}"
    )
}

fn not_github(r: &ChangeRef) -> String {
    format!("{}#{} is not on GitHub ({:?})", r.repo, r.number, r.forge)
}

fn owner_name(r: &ChangeRef) -> (&str, &str) {
    r.repo.split_once('/').unwrap_or_default()
}

enum Outcome<'a> {
    Passed,
    Settled(&'a str),
    Pending(&'a str),
    Failed(&'a str),
}

fn outcome(c: &Value) -> (&str, Outcome<'_>) {
    let text = |k: &str| c[k].as_str().unwrap_or("unknown");
    if c["__typename"] == "StatusContext" {
        let state = text("state");
        let o = match state {
            "SUCCESS" => Outcome::Passed,
            "PENDING" | "EXPECTED" => Outcome::Pending(state),
            s => Outcome::Failed(s),
        };
        return (text("context"), o);
    }
    let o = match (text("status"), text("conclusion")) {
        (s, _) if s != "COMPLETED" => Outcome::Pending(s),
        (_, "SUCCESS") => Outcome::Passed,
        (_, c) if SETTLED.contains(&c) => Outcome::Settled(c),
        (_, c) => Outcome::Failed(c),
    };
    (text("name"), o)
}

fn rollup(pr: &Value) -> Option<Rollup> {
    let commit = &pr["commits"]["nodes"][0]["commit"];
    let contexts = &commit["statusCheckRollup"]["contexts"];
    let head = pr["headRefOid"].as_str().unwrap_or_default();
    let at_head = commit["oid"].as_str().is_some_and(|o| !o.is_empty() && o.eq_ignore_ascii_case(head));
    let nodes = contexts["nodes"].as_array().filter(|_| at_head)?;
    let gated = nodes.iter().any(|c| c["isRequired"] == true);
    let mut r = Rollup::default();
    for c in nodes {
        let holds = !gated || c["isRequired"] == true;
        match outcome(c) {
            (_, Outcome::Passed) => {}
            (name, Outcome::Settled(s)) => r.settled.push(format!("{name} ({s})")),
            (name, Outcome::Pending(_)) if holds => r.pending.push(name.to_string()),
            (name, Outcome::Failed(f)) if holds => r.failing.push(format!("{name} ({f})")),
            (name, Outcome::Pending(s) | Outcome::Failed(s)) => r.advisory.push(format!("{name} ({s})")),
        }
    }
    r.complete = !nodes.is_empty() && contexts["pageInfo"]["hasNextPage"] != true;
    Some(r)
}

fn state(pr: &Value) -> std::result::Result<State, String> {
    match pr["state"].as_str() {
        Some("OPEN") => Ok(State::Open),
        Some("MERGED") => Ok(State::Merged),
        Some("CLOSED") => Ok(State::Closed),
        other => Err(format!("GitHub returned an unknown pull request state {}", json!(other))),
    }
}

fn closing_issue(n: &Value) -> Option<ClosingIssue> {
    let repo = n["repository"]["nameWithOwner"].as_str()?;
    let number = n["number"].as_u64()?;
    let slug = parse_github_issue_only(&format!("{repo}#{number}"))?.slug();
    let node = n["id"].as_str().filter(|id| !id.is_empty()).map(String::from);
    Some(ClosingIssue { slug, node })
}

fn change(repo: &Value) -> std::result::Result<Change, String> {
    let pr = &repo["pullRequest"];
    let state = state(pr)?;
    let s = |k: &str| pr[k].as_str().unwrap_or_default().to_string();
    let removal = &pr["timelineItems"]["nodes"][0];
    Ok(Change {
        title: pr["title"].as_str().map(String::from),
        repo_id: repo["id"].as_str().map(String::from),
        id: pr["id"].as_str().map(String::from),
        state,
        draft: pr["isDraft"] == true,
        head: s("headRefOid").to_ascii_lowercase(),
        merge_state: pr["mergeStateStatus"].as_str().unwrap_or("UNKNOWN").into(),
        review_decision: pr["reviewDecision"].as_str().map(String::from),
        checks: rollup(pr),
        queue: pr["isMergeQueueEnabled"] == true,
        queued: pr["isInMergeQueue"] == true,
        position: pr["mergeQueueEntry"]["position"].as_u64(),
        commit: pr["mergeCommit"]["oid"].as_str().map(String::from),
        ended: pr[if state == State::Merged { "mergedAt" } else { "closedAt" }].as_str().map(String::from),
        removal: removal["createdAt"]
            .as_str()
            .map(|at| (removal["reason"].as_str().unwrap_or_default().to_string(), at.to_string())),
        method: repo["viewerDefaultMergeMethod"].as_str().map(String::from),
        closing_issues: pr["closingIssuesReferences"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(closing_issue)
            .collect(),
        closing_issues_truncated: pr["closingIssuesReferences"]["pageInfo"]["hasNextPage"] == true,
        blocking_threads: blocking_threads(&repo["threads"]),
        head_branch: pr["headRefName"].as_str().filter(|s| !s.is_empty()).map(String::from),
        base_branch: pr["baseRefName"].as_str().filter(|s| !s.is_empty()).map(String::from),
        is_fork: pr["isCrossRepository"].as_bool(),
        author: author(pr),
    })
}

/// The unresolved review threads that hold a merge: only a base branch whose classic protection
/// or ruleset requires conversation resolution makes a thread hold one.
fn blocking_threads(pr: &Value) -> Option<u64> {
    let base = &pr["baseRef"];
    let rules = &base["rules"];
    let ruled = rules["nodes"].as_array()?.iter().any(|r| {
        r["type"] == "REQUIRED_REVIEW_THREAD_RESOLUTION" || r["parameters"]["requiredReviewThreadResolution"] == true
    });
    let required = match base["refUpdateRule"]["requiresConversationResolution"] == true || ruled {
        true => Some(true),
        false if rules["pageInfo"]["hasNextPage"] == true => None,
        false => Some(false),
    };
    let threads = &pr["reviewThreads"];
    let nodes = threads["nodes"].as_array()?;
    if nodes.iter().any(|t| !t["isResolved"].is_boolean()) {
        return required.filter(|r| !r).map(|_| 0);
    }
    let open = nodes.iter().filter(|t| t["isResolved"] == false).count() as u64;
    match required {
        Some(false) => Some(0),
        _ if open > 0 => required.map(|_| open),
        _ if threads["pageInfo"]["hasNextPage"] == true => None,
        _ => Some(0),
    }
}

fn detail(repo: &Value) -> std::result::Result<Detail, String> {
    let pr = &repo["pullRequest"];
    let reviews = pr["latestOpinionatedReviews"]["nodes"].as_array().into_iter().flatten();
    let change_requests = reviews
        .filter(|r| r["state"] == "CHANGES_REQUESTED")
        .map(|r| ChangeRequest {
            author: r["author"]["login"].as_str().map(String::from),
            commit: r["commit"]["oid"].as_str().filter(|c| !c.is_empty()).map(String::from),
        })
        .collect();
    let files = pr["files"]["nodes"].as_array().into_iter().flatten();
    Ok(Detail {
        change: change(repo)?,
        body: pr["body"].as_str().unwrap_or_default().to_string(),
        author: author(pr),
        files: files.filter_map(|f| f["path"].as_str().map(String::from)).collect(),
        more_files: pr["files"]["pageInfo"]["hasNextPage"] == true,
        change_requests,
    })
}

fn viewed(resp: &Value) -> Viewed {
    let (thread_errs, errs): (Vec<&Value>, Vec<&Value>) =
        resp["errors"].as_array().into_iter().flatten().partition(|e| e["path"][1] == "threads");
    if !errs.is_empty() {
        return Viewed::Refused(errors(&json!({"errors": errs})).unwrap_or_default());
    }
    let repo = &resp["data"]["repository"];
    if repo["pullRequest"].is_null() {
        return Viewed::NotFound;
    }
    match detail(repo) {
        Ok(mut d) => {
            if !thread_errs.is_empty() {
                d.change.blocking_threads = None;
            }
            Viewed::Found(Box::new(d))
        }
        Err(e) => Viewed::Refused(e),
    }
}

fn login(v: &Value) -> Option<String> {
    v["author"]["login"].as_str().map(String::from)
}

fn thread_item(t: &Value) -> RequestedChange {
    let opening = &t["opening"]["nodes"][0];
    let text = clean(opening["body"].as_str().unwrap_or_default());
    let latest = &t["latest"]["nodes"][0];
    let reply = (t["opening"]["totalCount"].as_u64().unwrap_or_default() > 1).then(|| ChangeReply {
        author: login(latest),
        body: clip(&clean(latest["body"].as_str().unwrap_or_default()), EXCERPT_CHARS),
    });
    RequestedChange {
        id: t["id"].as_str().unwrap_or_default().into(),
        summary: summary(&text),
        excerpt: clip(&text, EXCERPT_CHARS),
        path: t["path"].as_str().map(String::from),
        line: t["line"].as_u64().or_else(|| t["originalLine"].as_u64()),
        url: opening["url"].as_str().unwrap_or_default().into(),
        author: login(opening),
        outdated: t["isOutdated"] == true,
        reply,
    }
}

fn review_item(r: &Value, text: &str) -> RequestedChange {
    let headline = summary(text);
    RequestedChange {
        id: r["id"].as_str().unwrap_or_default().into(),
        summary: if headline.is_empty() { "Requested changes".into() } else { headline },
        excerpt: clip(text, EXCERPT_CHARS),
        path: None,
        line: None,
        url: r["url"].as_str().unwrap_or_default().into(),
        author: login(r),
        outdated: false,
        reply: None,
    }
}

fn is_bot(author: &Value) -> bool {
    author["__typename"] == "Bot" || author["login"].as_str().is_some_and(|l| l.ends_with("[bot]"))
}

fn author(v: &Value) -> Option<Author> {
    let a = &v["author"];
    let login = a["login"].as_str().map(str::trim).filter(|l| !l.is_empty())?;
    Some(Author { login: login.trim_end_matches("[bot]").to_string(), bot: is_bot(a) })
}

pub fn requested_changes(pr: &Value) -> RequestedChanges {
    let threads: Vec<&Value> =
        pr["reviewThreads"]["nodes"].as_array().into_iter().flatten().filter(|t| t["isResolved"] == false).collect();
    let opening = |t: &&Value| {
        let c = &t["opening"]["nodes"][0];
        (login(c), clean(c["body"].as_str().unwrap_or_default()))
    };
    let threaded: Vec<(Option<String>, String)> = threads.iter().map(opening).collect();
    let reviews = pr["latestOpinionatedReviews"]["nodes"].as_array().into_iter().flatten();
    let mut items: Vec<RequestedChange> = reviews
        .filter(|r| r["state"] == "CHANGES_REQUESTED")
        .filter_map(|r| {
            let text = clean(r["body"].as_str().unwrap_or_default());
            let author = login(r);
            let inline = author.is_some() && threaded.iter().any(|(a, _)| *a == author);
            let repeated = threaded.iter().any(|(a, body)| *a == author && *body == text);
            let distinct = !text.is_empty() && !is_bot(&r["author"]) && !repeated;
            (!inline || distinct).then(|| review_item(r, &text))
        })
        .collect();
    items.extend(threads.into_iter().map(thread_item));
    let total = items.len() as u64;
    items.truncate(REQUESTED_CHANGES_CAP);
    RequestedChanges { items, total }
}

fn batch_query(chunk: &[&ChangeRef]) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (i, r) in chunk.iter().enumerate() {
        let (owner, name) = owner_name(r);
        params.push(format!("$o{i}: String!, $r{i}: String!, $n{i}: Int!"));
        fields.push(format!(
            "p{i}: repository(owner: $o{i}, name: $r{i}) {{ id viewerDefaultMergeMethod pullRequest(number: $n{i}) {{ ...F {} }} \
threads: pullRequest(number: $n{i}) {{ ...T }} }}",
            checks(&format!("$n{i}"))
        ));
        vars.insert(format!("o{i}"), json!(owner));
        vars.insert(format!("r{i}"), json!(name));
        vars.insert(format!("n{i}"), json!(r.number));
    }
    let query =
        format!("query Reconcile({}) {{ {} }} {PR_FIELDS} {THREAD_FIELDS}", params.join(", "), fields.join(" "));
    (query, Value::Object(vars))
}

fn batch_read(resp: &Value, i: usize) -> Read {
    let alias = format!("p{i}");
    let repo = &resp["data"][&alias];
    let all = resp["errors"].as_array().into_iter().flatten().filter(|e| e["path"][0] == alias.as_str());
    let thread_field = |e: &&Value| e["path"][1] == "threads";
    let (thread_errs, errs): (Vec<&Value>, Vec<&Value>) = all.partition(thread_field);
    let why = errs.iter().filter_map(|e| e["message"].as_str()).collect::<Vec<_>>().join("; ");
    let found = repo["pullRequest"].is_object();
    if found && errs.is_empty() {
        match change(repo) {
            Ok(mut c) => {
                if !thread_errs.is_empty() {
                    c.blocking_threads = None;
                }
                Read::Found(Box::new(c))
            }
            Err(e) => Read::Failed(format!("GitHub returned an incomplete read: {e}")),
        }
    } else if !found && errs.iter().any(|e| e["type"] == "NOT_FOUND") {
        Read::NotFound(why)
    } else {
        Read::Failed(format!(
            "GitHub returned an incomplete read: {}",
            if why.is_empty() { "no error given" } else { &why }
        ))
    }
}

struct ClosingCursor {
    after: String,
    node: String,
}

type ClosingAsk<'a> = (&'a IssueAsk, Option<ClosingCursor>, usize);

fn closing_query(batch: &[&IssueAsk], chunk: &[ClosingAsk]) -> (String, Value) {
    let mut repos: Vec<(&IssueAsk, Vec<String>)> = Vec::new();
    for r in batch {
        if !repos.iter().any(|(first, _)| first.repo.eq_ignore_ascii_case(&r.repo)) {
            repos.push((r, Vec::new()));
        }
    }
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (k, (r, after, _)) in chunk.iter().enumerate() {
        let after = match after {
            Some(cursor) => {
                params.push(format!("$a{k}: String!"));
                vars.insert(format!("a{k}"), json!(cursor.after));
                format!(" after: $a{k},")
            }
            None => String::new(),
        };
        let selection = format!(
            "id number createdAt repository {{ nameWithOwner }} closedByPullRequestsReferences(first: {CLOSING_PAGE},{after} {CLOSING_PRS}"
        );
        if let Some(node) = &r.node {
            params.push(format!("$id{k}: ID!"));
            vars.insert(format!("id{k}"), json!(node));
            fields.push(format!("i{k}: node(id: $id{k}) {{ ... on Issue {{ {selection} }} }}"));
        } else if let Some((_, issues)) = repos.iter_mut().find(|(first, _)| first.repo.eq_ignore_ascii_case(&r.repo)) {
            params.push(format!("$n{k}: Int!"));
            vars.insert(format!("n{k}"), json!(r.number));
            issues.push(format!("i{k}: issue(number: $n{k}) {{ {selection} }}"));
        }
    }
    for (j, (first, issues)) in repos.iter().enumerate() {
        let (owner, name) = first.repo.split_once('/').unwrap_or_default();
        params.push(format!("$o{j}: String!, $r{j}: String!"));
        vars.insert(format!("o{j}"), json!(owner));
        vars.insert(format!("r{j}"), json!(name));
        let issues = if issues.is_empty() { "nameWithOwner".to_string() } else { issues.join(" ") };
        fields.push(format!("r{j}: repository(owner: $o{j}, name: $r{j}) {{ {issues} }}"));
    }
    let query = format!("query ClosingPrs({}) {{ {} }}", params.join(", "), fields.join(" "));
    (query, Value::Object(vars))
}

/// The open pull requests one page of the closing read found, and the asks whose connection has
/// another page, each with the cursor to read it from.
fn closing_found<'a>(resp: &Value, chunk: &[ClosingAsk<'a>]) -> (Vec<(usize, ClosingPr)>, Vec<ClosingAsk<'a>>) {
    let mut out = Vec::new();
    let mut next = Vec::new();
    let data = &resp["data"];
    for group in std::iter::once(data)
        .chain(data.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with('r')).map(|(_, v)| v))
    {
        for (alias, issue) in group.as_object().into_iter().flatten() {
            let Some(at) = alias.strip_prefix('i').and_then(|k| k.parse::<usize>().ok()) else { continue };
            let Some((asked, cursor, index)) = chunk.get(at) else { continue };
            let Some(target) = closing_issue(issue) else { continue };
            let Some(node) = &target.node else { continue };
            let expected = cursor.as_ref().map(|c| &c.node).or(asked.node.as_ref());
            if expected.is_some_and(|id| id != node) {
                continue;
            }
            let found = &issue["closedByPullRequestsReferences"];
            for pr in found["nodes"].as_array().into_iter().flatten() {
                let (Some(name), Some(number), Some(url)) =
                    (pr["repository"]["nameWithOwner"].as_str(), pr["number"].as_u64(), pr["url"].as_str())
                else {
                    continue;
                };
                if pr["state"] == "OPEN"
                    && let Some(id) = pr["repository"]["id"].as_str()
                {
                    let pr = ChangeRef::github(&name.to_ascii_lowercase(), number);
                    out.push((
                        *index,
                        ClosingPr {
                            repo_id: id.to_owned(),
                            issue: (*asked).clone(),
                            target: target.clone(),
                            issue_created_at: issue["createdAt"].as_str().map(String::from),
                            pr,
                            url: url.to_string(),
                        },
                    ));
                }
            }
            if found["pageInfo"]["hasNextPage"] == true
                && let Some(cursor) = found["pageInfo"]["endCursor"].as_str()
            {
                next.push((*asked, Some(ClosingCursor { after: cursor.to_string(), node: node.clone() }), *index));
            }
        }
    }
    (out, next)
}

/// One query for a batch of reported issues, each under its own alias: by node id once a read has
/// verified one, else by `owner/repo` and number. No variable is named as an owner, so the call
/// runs as the scope its caller set, which names the repositories behind the node ids too.
fn issue_state_query(asks: &[&IssueAsk]) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (k, a) in asks.iter().enumerate() {
        match &a.node {
            Some(id) => {
                params.push(format!("$id{k}: ID!"));
                vars.insert(format!("id{k}"), json!(id));
                fields.push(format!("q{k}: node(id: $id{k}) {{ ...I }}"));
            }
            None => {
                let (owner, name) = a.repo.split_once('/').unwrap_or((&a.repo, ""));
                params.push(format!("$ro{k}: String!, $rn{k}: String!, $in{k}: Int!"));
                vars.insert(format!("ro{k}"), json!(owner));
                vars.insert(format!("rn{k}"), json!(name));
                vars.insert(format!("in{k}"), json!(a.number));
                fields.push(format!(
                    "q{k}: repository(owner: $ro{k}, name: $rn{k}) {{ issue(number: $in{k}) {{ ...I }} }}"
                ));
            }
        }
    }
    let query = format!("query ReportStates({}) {{ {} }} {ISSUE_FIELDS}", params.join(", "), fields.join(" "));
    (query, Value::Object(vars))
}

fn missing_nodes<'a>(resp: &'a Value, asks: &'a [&IssueAsk], prefix: char) -> impl Iterator<Item = usize> + 'a {
    asks.iter().enumerate().filter_map(move |(k, ask)| {
        (ask.node.is_some() && resp["data"].get(format!("{prefix}{k}")).is_some_and(Value::is_null)).then_some(k)
    })
}

fn issue_facts(issue: &Value) -> Option<IssueFacts> {
    let closed = match issue["state"].as_str()? {
        "OPEN" => false,
        "CLOSED" => true,
        _ => return None,
    };
    Some(IssueFacts {
        node_id: issue["id"].as_str()?.to_string(),
        repo_id: issue["repository"]["id"].as_str()?.to_string(),
        repo: issue["repository"]["nameWithOwner"].as_str()?.to_string(),
        number: issue["number"].as_u64()?,
        closed,
        closed_at: match issue.get("closedAt")? {
            Value::Null => None,
            Value::String(at) => Some(at.clone()),
            _ => return None,
        },
        created_at: issue["createdAt"].as_str()?.to_string(),
    })
}

/// What one alias of the batch says: the issue when GitHub answered it whole, not found when
/// GitHub said only that it could not find the repository, issue or node, and failed otherwise.
fn issue_state(resp: &Value, k: usize, ask: &IssueAsk) -> ReadOutcome {
    let alias = format!("q{k}");
    let errs: Vec<&Value> =
        resp["errors"].as_array().into_iter().flatten().filter(|e| e["path"][0] == alias.as_str()).collect();
    let answer = &resp["data"][&alias];
    let issue = if ask.node.is_some() { answer } else { &answer["issue"] };
    match issue_facts(issue) {
        Some(facts) if errs.is_empty() => ReadOutcome::Found(facts),
        None if issue.is_null() && !errs.is_empty() && errs.iter().all(|e| e["type"] == "NOT_FOUND") => {
            ReadOutcome::NotFound
        }
        _ => ReadOutcome::Failed,
    }
}

fn open_query(repos: &[(&str, &str)], names: &[(&str, &str)]) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = Vec::new();
    let mut vars = serde_json::Map::new();
    for (j, (owner, name)) in repos.iter().enumerate() {
        params.push(format!("$o{j}: String!, $r{j}: String!"));
        vars.insert(format!("o{j}"), json!(owner));
        vars.insert(format!("r{j}"), json!(name));
        fields.push(format!("r{j}: repository(owner: $o{j}, name: $r{j}) {{ {OPEN_PRS} }}"));
    }
    for (k, (owner, name)) in names.iter().enumerate() {
        params.push(format!("$p{k}: String!, $q{k}: String!"));
        vars.insert(format!("p{k}"), json!(owner));
        vars.insert(format!("q{k}"), json!(name));
        fields.push(format!("n{k}: repository(owner: $p{k}, name: $q{k}) {{ id nameWithOwner }}"));
    }
    (format!("query OpenPrs({}) {{ {} }}", params.join(", "), fields.join(" ")), Value::Object(vars))
}

fn open_found(resp: &Value, repos: &[(&str, &str)]) -> Vec<(usize, OpenChange)> {
    let mut out = Vec::new();
    for (alias, repo) in resp["data"].as_object().into_iter().flatten() {
        let Some(name) = repo["nameWithOwner"].as_str() else { continue };
        let Some(at) = alias.strip_prefix('r').and_then(|j| j.parse::<usize>().ok()) else { continue };
        let Some((owner, asked)) = repos.get(at) else { continue };
        for pr in repo["pullRequests"]["nodes"].as_array().into_iter().flatten() {
            let (Some(number), Some(url)) = (pr["number"].as_u64(), pr["url"].as_str()) else { continue };
            out.push((
                at,
                OpenChange {
                    asked: format!("{owner}/{asked}"),
                    pr: ChangeRef::github(&name.to_ascii_lowercase(), number),
                    url: url.to_string(),
                    title: pr["title"].as_str().unwrap_or_default().to_string(),
                    author: author(pr),
                },
            ));
        }
    }
    out
}

fn read_groups<T>(reads: impl Iterator<Item = impl Future<Output = T>>) -> impl Future<Output = Vec<T>> {
    stream::iter(reads.collect::<Vec<_>>()).buffer_unordered(8).collect()
}

impl GithubHost {
    async fn read_github(&self, refs: &[&ChangeRef]) -> Result<Vec<Read>> {
        let mut out = Vec::with_capacity(refs.len());
        let chunks = refs.chunks(BATCH);
        let count = chunks.len();
        let mut failed = Vec::new();
        for chunk in chunks {
            match owner_read(self.read_chunk(chunk)).await {
                Ok(reads) => out.extend(reads),
                Err(e) => {
                    let why = format!("{e:#}");
                    out.extend(chunk.iter().map(|_| Read::Failed(why.clone())));
                    failed.push(why);
                }
            }
        }
        check_batches("reconcile", count, failed)?;
        Ok(out)
    }

    async fn read_chunk(&self, chunk: &[&ChangeRef]) -> Result<Vec<Read>> {
        let repos: Vec<_> = chunk.iter().map(|r| r.repo.as_str()).collect();
        let batches = owner_batches(&*self.0, &repos).await;
        let mut failed = Vec::new();
        let mut out: Vec<_> = chunk.iter().map(|_| Read::Failed("GitHub returned no read".into())).collect();
        let reads = batches.iter().map(|batch| async move {
            let refs: Vec<_> = batch.indices.iter().map(|&i| chunk[i]).collect();
            let (query, vars) = batch_query(&refs);
            (batch, batch.run(self.read_batch(&query, vars, "reconcile")).await)
        });
        for (batch, result) in read_groups(reads).await {
            match result {
                Ok(resp) => {
                    for (k, &i) in batch.indices.iter().enumerate() {
                        out[i] = match batch_read(&resp, k) {
                            Read::NotFound(why) if batch.unresolved(&chunk[i].repo) => Read::Failed(why),
                            read => read,
                        };
                    }
                }
                Err(why) => {
                    for &i in &batch.indices {
                        out[i] = Read::Failed(why.clone());
                    }
                    failed.push(why);
                }
            }
        }
        check_batches("reconcile", batches.len(), failed)?;
        Ok(out)
    }

    async fn deleted(&self, r: &ChangeRef, id: &str, head: &str) -> Branch {
        let (owner, name) = owner_name(r);
        let read = match self.0.graphql(PR_BRANCH, json!({"owner": owner, "name": name, "number": r.number})).await {
            Ok(v) => v,
            Err(e) => return Branch::Unread(format!("{e:#}")),
        };
        if let Some(e) = errors(&read) {
            return Branch::Unread(e);
        }
        let p = &read["data"]["repository"]["pullRequest"];
        if id.is_empty() || p["id"] != id || p["headRefOid"] != head {
            return Branch::Unread("the pull request identity or head changed".into());
        }
        let branch = p["headRefName"].as_str().unwrap_or("of the PR").to_string();
        if p["state"] != "MERGED" {
            return Branch::NotMerged(branch);
        }
        if p["isCrossRepository"] == true {
            return Branch::Fork(branch);
        }
        let Some(id) = p["headRef"]["id"].as_str() else {
            return Branch::Gone(branch);
        };
        let tip = p["headRef"]["target"]["oid"].as_str().unwrap_or_default();
        if !tip.eq_ignore_ascii_case(p["headRefOid"].as_str().unwrap_or_default()) {
            return Branch::TipMoved { branch, tip: tip.into() };
        }
        let repo = format!("{owner}/{name}");
        match crate::github::as_repos(&[&repo], self.0.graphql(DELETE_REF, json!({"ref": id}))).await {
            Ok(v) => match errors(&v) {
                None => Branch::Deleted(branch),
                Some(why) => Branch::Failed { branch, why },
            },
            Err(e) => Branch::Failed { branch, why: format!("{e:#}") },
        }
    }
}

impl CodeHost for GithubHost {
    fn read<'a>(&'a self, refs: &'a [ChangeRef]) -> BoxFut<'a, Result<Vec<Read>>> {
        Box::pin(async move {
            let ours: Vec<&ChangeRef> = refs.iter().filter(|r| r.forge == Forge::Github).collect();
            let mut read = self.read_github(&ours).await?.into_iter();
            Ok(refs
                .iter()
                .map(|r| match r.forge {
                    Forge::Github => read.next().unwrap_or_else(|| Read::Failed("GitHub returned no read".into())),
                    _ => Read::Failed(not_github(r)),
                })
                .collect())
        })
    }

    fn view<'a>(&'a self, r: &'a ChangeRef) -> BoxFut<'a, Result<Viewed>> {
        Box::pin(async move {
            if r.forge != Forge::Github {
                bail!("{}", not_github(r));
            }
            let (owner, name) = owner_name(r);
            let query = format!(
                "{VIEW_PR} {} }} threads: pullRequest(number: $number) {{ ...T }} }} }} {THREAD_FIELDS}",
                checks("$number")
            );
            let resp = self.0.graphql(&query, json!({"owner": owner, "name": name, "number": r.number})).await?;
            Ok(viewed(&resp))
        })
    }

    fn merge<'a>(
        &'a self,
        r: &'a ChangeRef,
        id: &'a str,
        head: &'a str,
        how: Landing<'a>,
    ) -> BoxFut<'a, Result<Landed>> {
        Box::pin(async move {
            if r.forge != Forge::Github {
                bail!("{}", not_github(r));
            }
            let (query, vars) = match how {
                Landing::Queue { .. } => (ENQUEUE_PR, json!({"id": id, "head": head})),
                Landing::Merge { method } => (MERGE_PR, json!({"id": id, "head": head, "method": method})),
            };
            let resp = self.0.graphql(query, vars).await?;
            if let Some(e) = errors(&resp) {
                if e.contains("Head branch was modified") || e.contains("expectedHeadOid") {
                    return Ok(Landed::Changed(e));
                }
                return Ok(Landed::Refused(e));
            }
            Ok(match how {
                Landing::Queue { .. } => Landed::Queued {
                    position: resp["data"]["enqueuePullRequest"]["mergeQueueEntry"]["position"].as_u64(),
                },
                Landing::Merge { .. } => Landed::Merged {
                    commit: resp["data"]["mergePullRequest"]["pullRequest"]["mergeCommit"]["oid"]
                        .as_str()
                        .map(String::from),
                },
            })
        })
    }

    fn delete_branch<'a>(&'a self, r: &'a ChangeRef, id: &'a str, head: &'a str) -> BoxFut<'a, Branch> {
        Box::pin(async move {
            if r.forge != Forge::Github {
                return Branch::Unread(not_github(r));
            }
            self.deleted(r, id, head).await
        })
    }

    fn url(&self, r: &ChangeRef) -> String {
        format!("https://github.com/{}/pull/{}", r.repo, r.number)
    }

    fn requested_changes<'a>(&'a self, r: &'a ChangeRef) -> BoxFut<'a, Result<Option<RequestedChanges>>> {
        Box::pin(async move {
            if r.forge != Forge::Github {
                return Ok(None);
            }
            let (owner, name) = owner_name(r);
            let vars = json!({"owner": owner, "name": name, "number": r.number});
            let resp = self.0.graphql(REQUESTED_CHANGES, vars).await?;
            if let Some(e) = errors(&resp) {
                bail!("GitHub requested-changes query failed: {e}");
            }
            let pr = &resp["data"]["repository"]["pullRequest"];
            Ok(pr.is_object().then(|| requested_changes(pr)))
        })
    }

    fn closing_prs<'a>(&'a self, issues: &'a [IssueAsk]) -> BoxFut<'a, Result<Vec<ClosingPr>>> {
        Box::pin(async move {
            let fits = |r: &&IssueAsk| r.node.is_some() || (1..=i32::MAX as u64).contains(&r.number);
            let ours: Vec<_> = issues.iter().filter(fits).collect();
            let mut out = Vec::new();
            let mut failed = Vec::new();
            let mut batches = 0;
            for chunk in ours.chunks(BATCH) {
                let repos: Vec<_> = chunk.iter().map(|r| r.repo.as_str()).collect();
                let mut ordered = Vec::new();
                let groups = owner_batches(&*self.0, &repos).await;
                batches += groups.len();
                let reads = groups.iter().map(|batch| async move {
                    let refs: Vec<_> = batch.indices.iter().map(|&i| chunk[i]).collect();
                    let mut missing = Vec::new();
                    let mut found = batch.run(self.closing_batch(&refs, &batch.indices, &mut missing)).await?;
                    if batch.uses_app() && !missing.is_empty() {
                        let retry: Vec<_> = missing.iter().map(|&i| chunk[i]).collect();
                        match batch.with_login(self.closing_batch(&retry, &missing, &mut Vec::new())).await {
                            Ok(more) => found.extend(more),
                            Err(e) => tracing::warn!("GitHub closing pull requests retry failed: {e}"),
                        }
                    }
                    Ok::<_, String>(found)
                });
                for read in read_groups(reads).await {
                    match read {
                        Ok(found) => ordered.extend(found),
                        Err(e) => failed.push(e),
                    }
                }
                ordered.sort_by_key(|(i, _)| *i);
                out.extend(ordered.into_iter().map(|(_, pr)| pr));
            }
            check_batches("closing pull requests", batches, failed)?;
            Ok(out)
        })
    }

    fn open_changes<'a>(&'a self, repos: &'a [String], names: &'a [String]) -> BoxFut<'a, Result<OpenRead>> {
        Box::pin(self.read_open(repos, names))
    }

    fn issue_states<'a>(&'a self, asks: &'a [IssueAsk]) -> BoxFut<'a, Result<Vec<ReadOutcome>>> {
        Box::pin(async move {
            let mut out = vec![ReadOutcome::Failed; asks.len()];
            let mut failed = Vec::new();
            let mut batches = 0;
            for (chunk, answers) in asks.chunks(BATCH).zip(out.chunks_mut(BATCH)) {
                let sent: Vec<_> = chunk
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.node.is_some() || (1..=i32::MAX as u64).contains(&a.number))
                    .collect();
                let repos: Vec<_> = sent.iter().map(|(_, a)| a.repo.as_str()).collect();
                let groups = owner_batches(&*self.0, &repos).await;
                batches += groups.len();
                let reads = groups.iter().map(|batch| {
                    let asks: Vec<_> = batch.indices.iter().map(|&i| sent[i].1).collect();
                    async move { (batch, self.issue_batch(batch, &asks).await) }
                });
                for (batch, result) in read_groups(reads).await {
                    match result {
                        Ok(read) => {
                            for (&i, outcome) in batch.indices.iter().zip(read) {
                                answers[sent[i].0] = match outcome {
                                    ReadOutcome::NotFound if batch.unresolved(&sent[i].1.repo) => ReadOutcome::Failed,
                                    read => read,
                                };
                            }
                        }
                        Err(e) => failed.push(e),
                    }
                }
            }
            check_batches("reported issue", batches, failed)?;
            Ok(out)
        })
    }
}

fn check_batches(kind: &str, batches: usize, failed: Vec<String>) -> Result<()> {
    if !failed.is_empty() {
        let why = failed.join("; ");
        if failed.len() == batches {
            check_deadline()?;
            bail!("GitHub {kind} query failed: {why}");
        }
        tracing::warn!("GitHub {kind} query failed for a batch: {why}");
    }
    Ok(())
}

fn open_names(resp: &Value, names: &[(&str, &str)]) -> std::collections::HashMap<String, Named> {
    let mut out = std::collections::HashMap::new();
    for (k, (owner, name)) in names.iter().enumerate() {
        let alias = format!("n{k}");
        let asked = format!("{owner}/{name}").to_ascii_lowercase();
        let mut errs = resp["errors"].as_array().into_iter().flatten().filter(|e| e["path"][0] == alias.as_str());
        let repo = &resp["data"][&alias];
        match (repo["nameWithOwner"].as_str(), repo["id"].as_str()) {
            (Some(full), Some(id)) => {
                out.insert(asked, Named::Is { name: full.to_ascii_lowercase(), id: id.to_owned() });
            }
            _ if errs.any(|e| e["type"] == "NOT_FOUND") => {
                out.insert(asked, Named::Gone);
            }
            _ => {}
        }
    }
    out
}

impl GithubHost {
    /// One batch's closing read, every page as the identity its first page ran as, with a reason in
    /// place of a batch whose first page failed.
    async fn closing_batch(
        &self,
        chunk: &[&IssueAsk],
        indices: &[usize],
        missing: &mut Vec<usize>,
    ) -> std::result::Result<Vec<(usize, ClosingPr)>, String> {
        let mut out = Vec::new();
        let mut asks: Vec<ClosingAsk> = chunk.iter().zip(indices).map(|(r, &i)| (*r, None, i)).collect();
        for page in 0..CLOSING_PAGES {
            let (query, vars) = closing_query(chunk, &asks);
            let resp = match self.read_batch(&query, vars, "closing pull requests").await {
                Ok(resp) => resp,
                Err(e) if page == 0 => return Err(e),
                Err(e) => {
                    tracing::warn!("GitHub closing pull requests query failed past the first page: {e}");
                    break;
                }
            };
            if page == 0 {
                missing.extend(missing_nodes(&resp, chunk, 'i').map(|k| indices[k]));
            }
            let (found, next) = closing_found(&resp, &asks);
            out.extend(found);
            asks = next;
            if asks.is_empty() {
                break;
            }
            if page + 1 == CLOSING_PAGES {
                tracing::warn!(
                    "GitHub closing pull requests read stopped after {} per issue",
                    CLOSING_PAGE * CLOSING_PAGES
                );
            }
        }
        Ok(out)
    }

    async fn read_batch(&self, query: &str, vars: Value, kind: &str) -> std::result::Result<Value, String> {
        let resp = match owner_read(self.0.graphql(query, vars)).await {
            Ok(resp) if resp["data"].is_object() => resp,
            Ok(resp) => return Err(errors(&resp).unwrap_or_else(|| "no data".into())),
            Err(e) => return Err(format!("{e:#}")),
        };
        let other = resp["errors"].as_array().into_iter().flatten().filter(|e| e["type"] != "NOT_FOUND");
        let why: Vec<&str> = other.filter_map(|e| e["message"].as_str()).collect();
        if !why.is_empty() {
            tracing::warn!("GitHub {kind} query read in part: {}", why.join("; "));
        }
        Ok(resp)
    }

    async fn issue_batch(
        &self,
        batch: &crate::github::OwnerBatch,
        asks: &[&IssueAsk],
    ) -> std::result::Result<Vec<ReadOutcome>, String> {
        let (query, vars) = issue_state_query(asks);
        let resp = batch.run(self.read_batch(&query, vars, "reported issue")).await?;
        let mut out: Vec<_> = asks.iter().enumerate().map(|(k, a)| issue_state(&resp, k, a)).collect();
        if batch.uses_app() {
            let missing: Vec<_> = missing_nodes(&resp, asks, 'q').collect();
            if !missing.is_empty() {
                let retry: Vec<_> = missing.iter().map(|&i| asks[i]).collect();
                let (query, vars) = issue_state_query(&retry);
                let retried = batch.with_login(self.read_batch(&query, vars, "reported issue")).await;
                for (k, i) in missing.into_iter().enumerate() {
                    out[i] = match &retried {
                        Ok(resp) => issue_state(resp, k, asks[i]),
                        Err(_) => ReadOutcome::Failed,
                    };
                }
            }
        }
        Ok(out)
    }

    async fn read_open(&self, repos: &[String], names: &[String]) -> Result<OpenRead> {
        let valid: Vec<_> = repos
            .iter()
            .chain(names)
            .enumerate()
            .filter_map(|(i, repo)| crate::github_app::split_repo(repo).map(|key| (i, repo.as_str(), key)))
            .collect();
        let watched = valid.partition_point(|(i, ..)| *i < repos.len());
        if watched == 0 && !repos.is_empty() {
            return Ok(OpenRead::default());
        }
        let scope: Vec<_> = valid.iter().map(|(_, repo, _)| *repo).collect();
        let batches = owner_batches(&*self.0, &scope).await;
        let mut failed = Vec::new();
        let mut changes = Vec::new();
        let mut names = std::collections::HashMap::new();
        let reads = batches.iter().map(|batch| {
            let split = batch.indices.partition_point(|&i| i < watched);
            let keys: Vec<_> = batch.indices.iter().map(|&i| valid[i].2).collect();
            let (named, asked) = keys.split_at(split);
            let (query, vars) = open_query(named, asked);
            async move {
                let result = batch.run(self.read_batch(&query, vars, "open pull requests")).await;
                (batch, keys, split, result)
            }
        });
        for (batch, keys, split, result) in read_groups(reads).await {
            let (named, asked) = keys.split_at(split);
            match result {
                Ok(resp) => {
                    changes.extend(open_found(&resp, named).into_iter().map(|(i, c)| (batch.indices[i], c)));
                    names.extend(
                        open_names(&resp, asked)
                            .into_iter()
                            .filter(|(repo, named)| !matches!(named, Named::Gone) || !batch.unresolved(repo)),
                    );
                }
                Err(e) => failed.push(e),
            }
        }
        check_batches("open pull requests", batches.len(), failed)?;
        changes.sort_by_key(|(i, _)| *i);
        Ok(OpenRead { changes: changes.into_iter().map(|(_, c)| c).collect(), names })
    }
}

pub fn github_host(github: Arc<dyn GitHub>) -> Arc<dyn CodeHost> {
    Arc::new(GithubHost::new(github))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeGitHub, base_ref, github_pr, review_threads};

    fn head_checks(nodes: Value) -> Value {
        json!({"headRefOid": "abc", "commits": {"nodes": [{"commit": {"oid": "abc", "statusCheckRollup": {
            "contexts": {"pageInfo": {"hasNextPage": false}, "nodes": nodes}}}}]}})
    }

    fn contexts(required: bool) -> Value {
        json!([
            {"__typename": "CheckRun", "name": "check", "status": "COMPLETED", "conclusion": "SUCCESS", "isRequired": required},
            {"__typename": "StatusContext", "context": "DCO", "state": "PENDING", "isRequired": required},
            {"__typename": "CheckRun", "name": "mutants", "status": "QUEUED", "conclusion": null, "isRequired": false},
            {"__typename": "StatusContext", "context": "lint", "state": "ERROR", "isRequired": false},
            {"__typename": "CheckRun", "name": "bot", "status": "COMPLETED", "conclusion": "CANCELLED", "isRequired": false}
        ])
    }

    fn with_threads(base: Value, threads: Value) -> Value {
        json!({"baseRef": base, "reviewThreads": threads})
    }

    #[test]
    fn review_threads_block_only_where_the_base_requires_them_resolved() {
        let open = review_threads(&[false, true, false]);
        assert_eq!(blocking_threads(&with_threads(base_ref(false, true), open.clone())), Some(2), "ruleset");
        assert_eq!(blocking_threads(&with_threads(base_ref(true, false), open.clone())), Some(2), "classic rule");
        assert_eq!(blocking_threads(&with_threads(base_ref(false, false), open.clone())), Some(0), "advisory");
        let resolved = review_threads(&[true]);
        assert_eq!(blocking_threads(&with_threads(base_ref(true, true), resolved)), Some(0));
        let typed = json!({"refUpdateRule": null, "rules": {"pageInfo": {"hasNextPage": false}, "nodes": [
            {"type": "REQUIRED_REVIEW_THREAD_RESOLUTION", "parameters": null}
        ]}});
        assert_eq!(blocking_threads(&with_threads(typed, open.clone())), Some(2), "rule type");
        let unprotected = json!({"refUpdateRule": null, "rules": {"pageInfo": {"hasNextPage": false}, "nodes": []}});
        assert_eq!(blocking_threads(&with_threads(unprotected, open)), Some(0));
    }

    #[test]
    fn a_review_thread_read_that_cannot_tell_reports_none() {
        let open = review_threads(&[false]);
        let mut more_rules = base_ref(false, false);
        more_rules["rules"]["pageInfo"]["hasNextPage"] = json!(true);
        assert_eq!(blocking_threads(&with_threads(more_rules.clone(), open)), None, "a later rule may require it");
        assert_eq!(blocking_threads(&with_threads(more_rules, review_threads(&[true]))), Some(0));

        let mut more_threads = review_threads(&[true]);
        more_threads["pageInfo"]["hasNextPage"] = json!(true);
        assert_eq!(blocking_threads(&with_threads(base_ref(false, true), more_threads.clone())), None);
        assert_eq!(blocking_threads(&with_threads(base_ref(false, false), more_threads)), Some(0));

        let mut null_node = review_threads(&[false]);
        null_node["nodes"][0] = Value::Null;
        assert_eq!(blocking_threads(&with_threads(base_ref(false, true), null_node.clone())), None, "a null node");
        assert_eq!(blocking_threads(&with_threads(base_ref(false, false), null_node)), Some(0));

        assert_eq!(blocking_threads(&json!({"baseRef": null, "reviewThreads": review_threads(&[false])})), None);
        assert_eq!(blocking_threads(&json!({"baseRef": base_ref(true, true)})), None, "a read without threads");
    }

    #[test]
    fn an_error_under_the_threads_alias_keeps_the_read_and_leaves_the_threads_unknown() {
        let pr = github_pr("abc", "BLOCKED", false);
        let threads = with_threads(base_ref(false, true), review_threads(&[false]));
        let read = batch_read(&json!({"data": {"p0": {"pullRequest": pr.clone(), "threads": threads}}}), 0);
        let Read::Found(c) = read else { panic!("{read:?}") };
        assert_eq!(c.blocking_threads, Some(1));

        let resp = |path: Value| {
            json!({"data": {"p0": {"pullRequest": pr.clone(), "threads": null}},
                   "errors": [{"path": path, "message": "no access"}]})
        };
        let read = batch_read(&resp(json!(["p0", "threads", "reviewThreads"])), 0);
        let Read::Found(c) = read else { panic!("an error under the threads alias keeps the read: {read:?}") };
        assert_eq!((c.merge_state.as_str(), c.blocking_threads), ("BLOCKED", None));

        let read = batch_read(&resp(json!(["p0", "pullRequest", "mergeStateStatus"])), 0);
        assert!(matches!(read, Read::Failed(_)), "{read:?}");
    }

    #[test]
    fn the_view_reads_threads_and_an_error_under_them_leaves_the_count_unknown() {
        let mut pr = github_pr("abc", "BLOCKED", false);
        pr["files"] = json!({"pageInfo": {"hasNextPage": false}, "nodes": []});
        let threads = with_threads(base_ref(false, true), review_threads(&[false, true]));
        let ok = viewed(&json!({"data": {"repository": {"pullRequest": pr.clone(), "threads": threads}}}));
        let Viewed::Found(d) = ok else { panic!("{ok:?}") };
        assert_eq!(d.change.blocking_threads, Some(1));

        let resp = |path: Value| {
            json!({"data": {"repository": {"pullRequest": pr.clone(), "threads": null}},
                   "errors": [{"path": path, "message": "no access"}]})
        };
        let read = viewed(&resp(json!(["repository", "threads", "baseRef"])));
        let Viewed::Found(d) = read else { panic!("an error under threads keeps the read: {read:?}") };
        assert_eq!((d.change.merge_state.as_str(), d.change.blocking_threads), ("BLOCKED", None));

        let read = viewed(&resp(json!(["repository", "pullRequest", "mergeStateStatus"])));
        assert!(matches!(read, Viewed::Refused(ref e) if e == "no access"), "{read:?}");
    }

    #[test]
    fn the_batched_read_asks_for_review_threads_and_the_bases_rules() {
        let (query, _) = batch_query(&[&ChangeRef::github("acme/widgets", 7)]);
        assert!(query.contains("threads: pullRequest(number: $n0) { ...T }"), "{query}");
        assert!(
            query.contains("reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { isResolved } }"),
            "{query}"
        );
        assert!(query.contains("requiresConversationResolution"), "{query}");
        assert!(query.contains("requiredReviewThreadResolution"), "{query}");
    }

    #[test]
    fn checks_the_base_does_not_require_are_advisory_once_any_check_is_required() {
        let r = rollup(&head_checks(contexts(true))).unwrap();

        let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            r,
            Rollup {
                failing: vec![],
                pending: strings(&["DCO"]),
                settled: strings(&["bot (CANCELLED)"]),
                advisory: strings(&["mutants (QUEUED)", "lint (ERROR)"]),
                complete: true,
            }
        );
    }

    #[test]
    fn with_no_required_check_every_check_holds() {
        let r = rollup(&head_checks(contexts(false))).unwrap();

        assert_eq!(r.pending, ["DCO", "mutants"]);
        assert_eq!(r.failing, ["lint (ERROR)"]);
        assert!(r.advisory.is_empty(), "{r:?}");
    }

    #[tokio::test]
    async fn reads_github_refs_and_turns_other_forges_away() {
        let gh = Arc::new(FakeGitHub::default());
        gh.set_pr("acme/widgets", 7, github_pr(&"a".repeat(40), "CLEAN", false));
        let host = GithubHost::new(gh.clone());
        let lab = ChangeRef {
            forge: Forge::Gitlab { host: "gitlab.example.com".into() },
            ..ChangeRef::github("acme/widgets", 7)
        };
        let refs = [ChangeRef::github("acme/widgets", 7), lab.clone(), ChangeRef::github("acme/widgets", 8)];

        let reads = host.read(&refs).await.unwrap();

        assert!(matches!(&reads[0], Read::Found(c) if c.state == State::Open && c.merge_state == "CLEAN"));
        assert!(matches!(&reads[1], Read::Failed(why) if why.contains("not on GitHub")));
        assert!(matches!(&reads[2], Read::NotFound(_)));
        assert_eq!(gh.operations(), ["reconcile"]);
        assert!(host.view(&lab).await.is_err());
        assert_eq!(host.url(&refs[0]), "https://github.com/acme/widgets/pull/7");
    }

    #[tokio::test]
    async fn closing_reads_group_issues_by_repository_and_batch_past_a_hundred() {
        let gh = Arc::new(FakeGitHub::default());
        gh.set_pr("acme/widgets", 7, github_pr(&"a".repeat(40), "CLEAN", false));
        let mut merged = github_pr(&"b".repeat(40), "CLEAN", false);
        merged["state"] = json!("MERGED");
        gh.set_pr("acme/widgets", 8, merged);
        gh.set_closing("acme/widgets", 1, &[("acme/widgets", 7), ("acme/widgets", 8)]);
        gh.set_closing("acme/gadgets", 2, &[("acme/widgets", 7)]);
        gh.set_closing("acme/gadgets", 150, &[("acme/gadgets", 9)]);
        let host = GithubHost::new(gh.clone());
        let mut issues = vec![ask("acme/widgets", 1, None), ask("acme/gadgets", 2, None)];
        issues.extend((3..=150).map(|n| ask(if n % 2 == 0 { "acme/gadgets" } else { "acme/widgets" }, n, None)));

        let found = host.closing_prs(&issues).await.unwrap();

        assert_eq!(gh.operations(), ["closingPrs", "closingPrs"]);
        let first = &gh.calls()[0];
        assert_eq!(first["query"].as_str().unwrap().matches(": repository(").count(), 2);
        assert_eq!(first["query"].as_str().unwrap().matches(": issue(").count(), BATCH);
        assert_eq!(first["query"].as_str().unwrap().matches("createdAt").count(), BATCH);
        let pairs: Vec<(String, u64, String)> = found
            .iter()
            .map(|c| (c.issue.repo.clone(), c.issue.number, format!("{}#{}", c.pr.key(), c.pr.number)))
            .collect();
        assert_eq!(
            pairs,
            [
                ("acme/widgets".into(), 1, "acme/widgets#7".into()),
                ("acme/gadgets".into(), 2, "acme/widgets#7".into()),
                ("acme/gadgets".into(), 150, "acme/gadgets#9".into()),
            ]
        );
        assert_eq!(found[0].url, "https://github.com/acme/widgets/pull/7");
    }

    #[tokio::test]
    async fn closing_reads_page_only_the_issues_with_more_pull_requests() {
        let gh = Arc::new(FakeGitHub::default());
        let many: Vec<(&str, u64)> = (1..=230).map(|n| ("acme/widgets", n)).collect();
        gh.set_closing("acme/widgets", 1, &many);
        for n in 1..=50 {
            let mut merged = github_pr(&"b".repeat(40), "CLEAN", false);
            merged["state"] = json!("MERGED");
            gh.set_pr("acme/widgets", n, merged);
        }
        gh.set_closing("acme/gadgets", 2, &[("acme/gadgets", 999)]);
        let issues = [ask("acme/widgets", 1, None), ask("acme/gadgets", 2, None)];

        let found = GithubHost::new(gh.clone()).closing_prs(&issues).await.unwrap();

        assert_eq!(gh.operations(), ["closingPrs"; 3]);
        let first: Vec<u64> = found.iter().filter(|c| c.issue.number == 1).map(|c| c.pr.number).collect();
        assert_eq!(first, (51..=230).collect::<Vec<_>>(), "merged references fill pages but stay off the board");
        let second: Vec<u64> = found.iter().filter(|c| c.issue.number == 2).map(|c| c.pr.number).collect();
        assert_eq!(second, [999]);
        let later = &gh.calls()[1];
        assert_eq!(later["query"].as_str().unwrap().matches(": issue(").count(), 1);
        assert_eq!(
            later["variables"],
            json!({"o0": "acme", "r0": "widgets", "o1": "acme", "r1": "gadgets", "n0": 1, "a0": "100"})
        );
        let scope = crate::github::request_scope(&later["variables"]).unwrap();
        assert_eq!(scope.names, ["widgets", "gadgets"], "a later page asks for the first page's scope");
    }

    #[test]
    fn closing_pages_cannot_switch_to_another_issue_at_the_same_address() {
        let page = |id: &str| {
            json!({"data":{"r0":{"i0":{
                "id":id, "number": 1, "repository":{"nameWithOwner":"acme/widgets"},
                "closedByPullRequestsReferences":{
                    "pageInfo":{"hasNextPage":true,"endCursor":"next"},
                    "nodes":[{"number":2,"url":"https://github.com/acme/widgets/pull/2","state":"OPEN",
                              "repository":{"nameWithOwner":"acme/widgets","id":"R_widgets"}}]
                }
            }}}})
        };
        let issue = ask("acme/widgets", 1, None);
        let (first, more) = closing_found(&page("I_first"), &[(&issue, None, 0)]);
        assert_eq!(first[0].1.target.node.as_deref(), Some("I_first"));
        assert_eq!(more.len(), 1);
        let (found, next) = closing_found(&page("I_other"), &more);
        assert!(found.is_empty() && next.is_empty());
    }

    #[tokio::test]
    async fn every_closing_page_runs_as_the_identity_of_the_first_page() {
        for (script, who) in [
            (vec![Ok(Some("ghs_app".to_string())), Err("GitHub answered 502".to_string())], "ghs_app"),
            (vec![Err("GitHub answered 502".to_string()), Ok(Some("ghs_app".to_string()))], "user"),
        ] {
            let gh = Arc::new(FakeGitHub::default());
            let many: Vec<(&str, u64)> = (1..=250).map(|n| ("acme/widgets", n)).collect();
            gh.set_closing("acme/widgets", 1, &many);
            gh.set_identities(script);

            let found = GithubHost::new(gh.clone()).closing_prs(&[ask("acme/widgets", 1, None)]).await.unwrap();

            assert_eq!(found.len(), 250);
            let ran: Vec<Value> = gh.calls().iter().map(|c| c["as"].clone()).collect();
            assert_eq!(ran, vec![json!(who); 3]);
            assert_eq!(gh.identity_reads(), 1, "later pages reuse the first page's identity");
        }
    }

    #[tokio::test]
    async fn closing_reads_stop_paging_an_issue_after_five_pages() {
        let gh = Arc::new(FakeGitHub::default());
        let many: Vec<(&str, u64)> = (1..=600).map(|n| ("acme/widgets", n)).collect();
        gh.set_closing("acme/widgets", 1, &many);

        let found = GithubHost::new(gh.clone()).closing_prs(&[ask("acme/widgets", 1, None)]).await.unwrap();

        assert_eq!(gh.operations(), ["closingPrs"; CLOSING_PAGES]);
        assert_eq!(found.len(), CLOSING_PAGE * CLOSING_PAGES);
    }

    #[tokio::test]
    async fn an_issue_number_graphql_cannot_hold_stays_out_of_the_closing_query() {
        let gh = Arc::new(FakeGitHub::default());
        gh.set_closing("acme/widgets", 1, &[("acme/widgets", 7)]);
        let issues = [ask("acme/widgets", 3_000_000_000, None), ask("acme/widgets", 1, None)];

        let found = GithubHost::new(gh.clone()).closing_prs(&issues).await.unwrap();

        assert_eq!(found.iter().map(|c| c.pr.number).collect::<Vec<_>>(), [7]);
        assert_eq!(gh.calls()[0]["variables"], json!({"o0": "acme", "r0": "widgets", "n0": 1}));
    }

    fn ask(repo: &str, number: u64, node: Option<&str>) -> IssueAsk {
        IssueAsk { repo: repo.into(), number, node: node.map(String::from) }
    }

    #[tokio::test]
    async fn issue_states_retry_only_missing_app_nodes_with_the_login() {
        let gh = Arc::new(FakeGitHub::default());
        gh.set_identities(vec![Ok(Some("app".into()))]);
        gh.set_issue("acme/widgets", crate::fake::github_issue(4, "Open", &[], "2026-11-17T11:59:00Z"));
        gh.set_issue("acme/gadgets", crate::fake::github_issue(5, "Closed", &[], "2026-11-17T11:58:00Z"));
        gh.update_issue("acme/gadgets", 5, json!({"state": "CLOSED", "closedAt": "2026-11-17T12:30:00Z"}));
        gh.set_issue("acme/widgets", crate::fake::github_issue(6, "Broken", &[], "2026-11-17T11:59:00Z"));
        gh.alias_repo("acme/old", "acme/widgets");
        gh.forbid_repo("acme/secret");
        gh.fault(
            crate::fake::Rule::on("reportStates.issue")
                .target("acme/widgets#6")
                .fail(crate::fake::Failure::refused("timeout")),
        );
        let node = gh.issue("acme/gadgets", 5).unwrap()["id"].as_str().unwrap().to_string();
        let asks = [
            ask("acme/old", 4, None),
            ask("acme/elsewhere", 5, Some(&node)),
            ask("acme/widgets", 9, None),
            ask("acme/gone", 1, None),
            ask("acme/secret", 2, None),
            ask("acme/widgets", 6, None),
            ask("acme/widgets", 3_000_000_000, None),
            ask("acme/widgets", 7, Some("I_deleted")),
        ];

        let reads = GithubHost::new(gh.clone()).issue_states(&asks).await.unwrap();

        assert_eq!(gh.operations(), ["reportStates", "reportStates"]);
        let calls = gh.calls();
        assert_eq!(calls[1]["variables"], json!({"id0":"I_deleted"}));
        assert_eq!(calls[1]["as"], "user");
        let call = &calls[0];
        assert_eq!(call["as"], "app");
        assert_eq!(call["scope"]["owner"], "acme");
        assert!(call["scope"]["names"].as_array().unwrap().contains(&json!("elsewhere")), "{call}");
        assert!(!call["variables"].to_string().contains("3000000000"), "{}", call["variables"]);
        let ReadOutcome::Found(open) = &reads[0] else { panic!("{:?}", reads[0]) };
        assert_eq!((open.repo.as_str(), open.number, open.closed), ("acme/widgets", 4, false));
        assert_eq!(open.created_at, "2026-11-17T11:59:00Z");
        assert_eq!(open.repo_id, "R_acme/widgets");
        let ReadOutcome::Found(closed) = &reads[1] else { panic!("{:?}", reads[1]) };
        assert_eq!((closed.node_id.as_str(), closed.closed), (node.as_str(), true));
        assert_eq!(closed.closed_at.as_deref(), Some("2026-11-17T12:30:00Z"));
        assert_eq!(
            reads[2..],
            [
                ReadOutcome::NotFound,
                ReadOutcome::NotFound,
                ReadOutcome::Failed,
                ReadOutcome::Failed,
                ReadOutcome::Failed,
                ReadOutcome::NotFound
            ],
            "a missing issue or repository is not found, and lost access or a broken read failed"
        );
    }

    #[tokio::test]
    async fn an_issue_state_read_that_returns_no_data_fails_every_ask() {
        let gh = Arc::new(FakeGitHub::default());
        gh.fault(crate::fake::Rule::on("reportStates").fail(crate::fake::Failure::refused("rate limited")));
        let asks = [ask("acme/widgets", 4, None)];

        let e = GithubHost::new(gh.clone()).issue_states(&asks).await.unwrap_err();

        assert!(format!("{e:#}").contains("rate limited"), "{e:#}");
        assert_eq!(GithubHost::new(gh).issue_states(&[]).await.unwrap(), []);
    }

    #[test]
    fn an_issue_answer_missing_a_field_is_a_failed_read() {
        let resp = json!({"data": {"q0": {"issue": {"id": "I_4", "number": 4, "state": "OPEN",
            "createdAt": "2026-11-17T11:59:00Z", "repository": {"nameWithOwner": "acme/widgets"}}},
            "q1": {"issue": null}}});
        assert_eq!(issue_state(&resp, 0, &ask("acme/widgets", 4, None)), ReadOutcome::Failed);
        assert_eq!(issue_state(&resp, 1, &ask("acme/widgets", 5, None)), ReadOutcome::Failed, "no error says why");
        let closed = json!({"data": {"q0": {"issue": {"id": "I_4", "number": 4, "state": "CLOSED",
            "createdAt": "2026-11-17T11:59:00Z", "repository": {"id": "R_1", "nameWithOwner": "acme/widgets"}}}}});
        assert_eq!(issue_state(&closed, 0, &ask("acme/widgets", 4, None)), ReadOutcome::Failed, "no closedAt");
        let mut odd = closed.clone();
        odd["data"]["q0"]["issue"]["closedAt"] = json!(1_763_380_740);
        assert_eq!(issue_state(&odd, 0, &ask("acme/widgets", 4, None)), ReadOutcome::Failed, "closedAt not a time");
    }

    #[tokio::test]
    async fn open_reads_name_each_repository_and_strip_a_bot_suffix() {
        let gh = Arc::new(FakeGitHub::default());
        let mut pr = github_pr(&"a".repeat(40), "CLEAN", false);
        pr["title"] = json!("fix: a thing");
        pr["author"] = json!({"__typename": "Bot", "login": "acme-agents[bot]"});
        gh.set_pr("acme/widgets", 7, pr);
        let mut closed = github_pr(&"b".repeat(40), "CLEAN", false);
        closed["state"] = json!("CLOSED");
        gh.set_pr("acme/widgets", 8, closed);
        let repos = ["acme/widgets".to_string(), "acme/gadgets".to_string(), "not a repo".to_string()];

        gh.alias_repo("acme/gizmos", "Acme/Widgets");
        let names = ["acme/gizmos".to_string(), "acme/missing".to_string()];

        let read = GithubHost::new(gh.clone()).open_changes(&repos, &names).await.unwrap();
        let found = read.changes;

        assert_eq!(gh.operations(), ["openPrs"]);
        assert_eq!(
            gh.calls()[0]["variables"],
            json!({"o0": "acme", "r0": "widgets", "o1": "acme", "r1": "gadgets", "p0": "acme", "q0": "gizmos",
                   "p1": "acme", "q1": "missing"})
        );
        assert!(
            matches!(read.names.get("acme/gizmos"), Some(Named::Is { name, id }) if name == "acme/widgets" && !id.is_empty())
        );
        assert_eq!(read.names.get("acme/missing"), Some(&Named::Gone));
        let scope = crate::github::request_scope(&gh.calls()[0]["variables"]).unwrap();
        assert_eq!(scope.names, ["widgets", "gadgets"], "the standard variables name the watched repositories");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].pr, ChangeRef::github("acme/widgets", 7));
        assert_eq!(found[0].url, "https://github.com/acme/widgets/pull/7");
        assert_eq!(found[0].title, "fix: a thing");
        assert_eq!(found[0].author, Some(Author { login: "acme-agents".into(), bot: true }));
        assert_eq!(
            GithubHost::new(gh.clone()).open_changes(&["bad".into()], &names).await.unwrap(),
            OpenRead::default()
        );
        assert_eq!(gh.operations().len(), 1, "no query for no valid repository");
        let only_names = GithubHost::new(gh.clone()).open_changes(&[], &names).await.unwrap();
        assert_eq!(only_names.names, read.names);
        assert!(only_names.changes.is_empty());
        assert!(!gh.calls()[1]["query"].as_str().unwrap().contains("pullRequests("));
    }

    struct SecondFails(Arc<FakeGitHub>, std::sync::atomic::AtomicUsize);

    impl crate::github::GitHub for SecondFails {
        fn graphql<'a>(&'a self, query: &'a str, variables: Value) -> BoxFut<'a, Result<Value>> {
            Box::pin(async move {
                if self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 1 {
                    bail!("gh api graphql failed: timed out");
                }
                self.0.graphql(query, variables).await
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_owner_deadline_keeps_completed_pages_and_batches() {
        use crate::fake::{Gate, Rule};

        let gh = Arc::new(FakeGitHub::default());
        let host = GithubHost::new(gh.clone());
        let many: Vec<_> = (1..=101).map(|n| ("acme/widgets", n)).collect();
        gh.set_closing("acme/widgets", 1, &many);
        gh.fault(Rule::on("closingPrs").call(2).gate(&Gate::new()));
        let issues = [ask("acme/widgets", 1, None)];
        let found = owner_read(host.closing_prs(&issues)).await.unwrap();
        assert_eq!(found.len(), CLOSING_PAGE);

        gh.set_issue("acme/widgets", crate::fake::github_issue(1, "Open", &[], "2026-11-17T11:59:00Z"));
        gh.fault(Rule::on("reportStates").call(2).gate(&Gate::new()));
        let asks = vec![ask("acme/widgets", 1, None); BATCH + 1];
        let reads = owner_read(host.issue_states(&asks)).await.unwrap();
        assert!(reads[..BATCH].iter().all(|r| matches!(r, ReadOutcome::Found(_))));
        assert_eq!(reads[BATCH], ReadOutcome::Failed);

        gh.set_pr("acme/widgets", 1, github_pr(&"a".repeat(40), "CLEAN", false));
        gh.fault(Rule::on("reconcile").call(2).gate(&Gate::new()));
        let refs = vec![ChangeRef::github("acme/widgets", 1); 2 * BATCH + 1];
        let reads = owner_read(host.read(&refs)).await.unwrap();
        assert_eq!(reads.len(), refs.len());
        assert!(reads[..BATCH].iter().all(|r| matches!(r, Read::Found(_))));
        assert!(reads[BATCH..].iter().all(|r| matches!(r, Read::Failed(_))));
    }

    #[tokio::test]
    async fn a_failed_closing_batch_keeps_the_batches_that_read() {
        let gh = Arc::new(FakeGitHub::default());
        gh.set_closing("acme/widgets", 1, &[("acme/widgets", 7)]);
        let issues: Vec<IssueAsk> = (1..=101).map(|n| ask("acme/widgets", n, None)).collect();

        let found = GithubHost::new(Arc::new(SecondFails(gh.clone(), 0.into()))).closing_prs(&issues).await.unwrap();
        assert_eq!(found.iter().map(|c| c.pr.number).collect::<Vec<_>>(), [7]);

        let one = &issues[100..];
        let failing = SecondFails(gh, 1.into());
        assert!(GithubHost::new(Arc::new(failing)).closing_prs(one).await.is_err(), "every batch failed");
    }

    fn thread(id: &str, author: &str, body: &str, resolved: bool, outdated: bool, replies: &[(&str, &str)]) -> Value {
        let last = replies.last().map_or(
            json!({"body": body, "author": {"login": author}}),
            |(a, b)| json!({"body": b, "author": {"login": a}}),
        );
        json!({
            "id": id, "isResolved": resolved, "isOutdated": outdated, "path": "src/lib.rs",
            "line": if outdated { Value::Null } else { json!(12) }, "originalLine": 9,
            "opening": {"totalCount": 1 + replies.len(), "nodes": [{
                "url": format!("https://github.com/acme/widgets/pull/7#discussion_{id}"),
                "body": body, "author": {"login": author}
            }]},
            "latest": {"nodes": [last]}
        })
    }

    fn review(id: &str, author: &str, bot: bool, state: &str, body: &str) -> Value {
        json!({
            "id": id, "state": state, "body": body,
            "url": format!("https://github.com/acme/widgets/pull/7#pullrequestreview-{id}"),
            "author": {"__typename": if bot { "Bot" } else { "User" }, "login": author}
        })
    }

    fn pr(threads: Vec<Value>, reviews: Vec<Value>) -> Value {
        json!({"reviewThreads": {"nodes": threads}, "latestOpinionatedReviews": {"nodes": reviews}})
    }

    const CODERABBIT: &str = "_⚠️ Potential issue_ | _🟠 Major_\n\n<!-- metadata -->\n**Guard the empty list.**\n\n\
<picture><img src=\"https://example.com/x.png\"></picture>The loop reads `items[0]` first.\n\n\
<details>\n<summary>🤖 Prompt for AI Agents</summary>\n\nIn src/lib.rs fix the loop.\n</details>";

    #[test]
    fn a_coderabbit_thread_is_cleaned_into_a_summary_excerpt_and_reply() {
        let summary_review =
            "**Actionable comments posted: 1**\n\n<details><summary>Review details</summary>table</details>";
        let changes = requested_changes(&pr(
            vec![thread("T1", "coderabbitai", CODERABBIT, false, false, &[("potto", "Fixed in <b>abc123</b>.")])],
            vec![review("R1", "coderabbitai", true, "CHANGES_REQUESTED", summary_review)],
        ));

        assert_eq!(changes.total, 1, "the bot's summary review is redundant beside its own thread");
        let item = &changes.items[0];
        assert_eq!(item.id, "T1");
        assert_eq!(item.summary, "Guard the empty list.");
        assert_eq!(
            item.excerpt,
            "_⚠️ Potential issue_ | _🟠 Major_ **Guard the empty list.** The loop reads `items[0]` first."
        );
        assert_eq!((item.path.as_deref(), item.line), (Some("src/lib.rs"), Some(12)));
        assert_eq!(item.url, "https://github.com/acme/widgets/pull/7#discussion_T1");
        assert_eq!(item.author.as_deref(), Some("coderabbitai"));
        assert!(!item.outdated);
        assert_eq!(item.reply, Some(ChangeReply { author: Some("potto".into()), body: "Fixed in abc123.".into() }));
    }

    #[test]
    fn only_unresolved_threads_count_and_outdated_ones_are_flagged() {
        let changes = requested_changes(&pr(
            vec![
                thread("T1", "alice", "Rename this.", true, false, &[]),
                thread("T2", "alice", "Old line still wrong.", false, true, &[]),
            ],
            vec![review("R1", "alice", false, "CHANGES_REQUESTED", "")],
        ));

        assert_eq!(changes.total, 1);
        let item = &changes.items[0];
        assert_eq!((item.id.as_str(), item.outdated, item.line), ("T2", true, Some(9)));
        assert_eq!(item.reply, None);
    }

    #[test]
    fn a_review_with_no_inline_threads_falls_back_to_a_top_level_item() {
        let changes = requested_changes(&pr(
            vec![],
            vec![
                review("R1", "alice", false, "CHANGES_REQUESTED", ""),
                review("R2", "bob", false, "APPROVED", "Looks good."),
                review("R3", "carol", false, "CHANGES_REQUESTED", "Please split this PR. It does two things."),
            ],
        ));

        assert_eq!(changes.total, 2);
        let [a, c] = changes.items.as_slice() else { panic!("{changes:?}") };
        assert_eq!(
            (a.id.as_str(), a.summary.as_str(), a.path.as_deref(), a.line),
            ("R1", "Requested changes", None, None)
        );
        assert_eq!(a.url, "https://github.com/acme/widgets/pull/7#pullrequestreview-R1");
        assert_eq!(
            (c.summary.as_str(), c.excerpt.as_str()),
            ("Please split this PR.", "Please split this PR. It does two things.")
        );
    }

    #[test]
    fn a_human_review_body_beside_its_threads_stays_as_its_own_item() {
        let changes = requested_changes(&pr(
            vec![thread("T1", "alice", "Rename this.", false, false, &[])],
            vec![review("R1", "alice", false, "CHANGES_REQUESTED", "Also add a test.")],
        ));

        let ids: Vec<&str> = changes.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["R1", "T1"]);

        let repeated = requested_changes(&pr(
            vec![thread("T1", "alice", "Rename this.", false, false, &[])],
            vec![review("R1", "alice", false, "CHANGES_REQUESTED", "Rename this.")],
        ));
        assert_eq!(repeated.total, 1, "a review body that repeats its own thread is not a second item");
    }

    #[test]
    fn items_cap_at_twenty_and_keep_the_total() {
        let threads = (0..25).map(|i| thread(&format!("T{i}"), "alice", "Fix.", false, false, &[])).collect();
        let changes = requested_changes(&pr(threads, vec![]));

        assert_eq!(changes.total, 25);
        assert_eq!(changes.items.len(), REQUESTED_CHANGES_CAP);
        assert_eq!(changes.items[19].id, "T19");
    }

    #[tokio::test]
    async fn view_reads_pr_author_for_bots_users_and_missing_accounts() {
        let gh = Arc::new(FakeGitHub::default());
        let host = GithubHost::new(gh.clone());
        let cases = [
            (
                1,
                json!({"__typename": "Bot", "login": "acme-agents"}),
                Some(Author { login: "acme-agents".into(), bot: true }),
            ),
            (
                2,
                json!({"__typename": "Bot", "login": "acme-agents[bot]"}),
                Some(Author { login: "acme-agents".into(), bot: true }),
            ),
            (
                3,
                json!({"__typename": "User", "login": "acme-agents"}),
                Some(Author { login: "acme-agents".into(), bot: false }),
            ),
            (4, Value::Null, None),
        ];
        for (n, author, expected) in cases {
            let mut pr = github_pr("1111111111111111111111111111111111111111", "CLEAN", false);
            pr["author"] = author;
            gh.set_pr("acme/widgets", n, pr);
            let Viewed::Found(detail) = host.view(&ChangeRef::github("acme/widgets", n)).await.unwrap() else {
                panic!("expected PR #{n}");
            };
            assert_eq!(detail.author, expected, "PR #{n}");
        }
    }
}
