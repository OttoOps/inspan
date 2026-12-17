---
status: accepted
date: 2026-12-16
---

# Search Jira for a map's backlinks

## Context

A Jira map run ([#1201](https://github.com/OttoOps/inspan/issues/1201))
needs every child of a map. A child can say it belongs to the map only in its
own description, with `Part of DEMO-100` or a Flow `Parent: DEMO-100`, and
not be listed on the map or linked to it natively.
[#1203](https://github.com/OttoOps/inspan/issues/1203) asks for a reverse
lookup that finds those children, through both routes
[ADR 0067](0067-read-jira-through-the-users-jira-cli.md) and
[ADR 0068](0068-read-jira-through-an-approved-agent-connector.md) built for
reads, bounded, paginated, and never reported complete when it isn't.

Two facts about jira-cli shape the CLI route. `jira issue list --raw` prints
only the issues, with no total, no `isLast` and no `self`, and Jira may send
fewer issues than a page asks for while more remain. And on Jira Cloud it calls
`/rest/api/3/search/jql` without the page token, so it answers every
`--paginate <from>:<limit>` with the first page; only Server and Data Center
page by `from`, and an offset drifts when an issue stops matching between
pages. A search that ends with no results makes jira-cli exit 1 with
`No result found for given query`. JQL compares issue keys of one project by
number (`issuekey > P-100`), and every page of the search is in one project.

## Considered options

1. Search the map's project for issues whose description names the map's key,
   with JQL, a page at a time, judging the result with the read's verdict
   model; ask a thread's connector when the service has no access.
2. Search every project on the site.
3. Read every issue the map links or lists, and skip the reverse lookup.

## Decision

Chosen option 1.

- **The query.** `project = "<PROJECT>" AND description ~ "\"<KEY>\""`,
  ordered by key. A key, a wiki link `[KEY|<browse URL>]` and a browse URL
  all hold the key, so one text match covers them. The search returns
  candidates only, each issue once by key and never the map itself: whoever
  uses it reads each candidate and confirms its parent. The project and key
  are checked as a Jira key before they reach the JQL, and the site as
  `resolve` gives it, so a search can't name another site or project.
- **Through the CLI.** The service runs `<cli> issue list --project
  <PROJECT> --jql <query> --order-by key --reverse --paginate 0:100 --raw`,
  under the same site binding, login check, private config copy and cleared
  `JIRA_*` variables as a read. It pages by key, not offset: each page after
  the first adds `AND key > "<the last key in the project so far>"` to the
  query, so it pages on Jira Cloud too, and an issue that stops matching
  moves no other past a page. It reads at most 5 pages, at most 16 MiB each,
  and keeps at most 200 candidates. Only an empty page is Jira's last, since
  a short one proves nothing. A page that adds no new issue means the CLI
  ignored the key bound, and stops the search. After each page the service
  binds the CLI again: a config reload or a change to the CLI's own config
  file during a page stops the search there as `partial`, so no later page
  runs on access that was taken away and a page read under it never ends the
  search as `complete`. Exit 1 with
  `No result found for given query` and no HTTP status reads as an empty
  page. When the CLI answers, the service drops the map's connector search
  request and answer, as a read does. A search through the CLI keeps nothing
  in memory, so it has no `stale` result: a Jira it can't reach makes it
  `inaccessible`.
- **Through a connector.** With no access, a search made on behalf of a
  thread stores a search request (`js-<n>`) in its own table, beside read
  requests, under the same rules: one open request per map, at most 256, the
  thread's link binding, a wake that names the JQL, re-sent after a restart,
  dropped when the link closes or rejoins. The agent pages through the
  search itself and answers through the same `wf.jira.answer` call, with
  `{ request, ref, site, issues, isLast }`, or `httpStatus` or `error`, and
  sets `isLast` only when Jira said no more issues remain. When a page fails
  after earlier pages came back, it sends the issues it has with `isLast:
  false` and that page's `httpStatus` or `error`, so the verdicts below hold
  for a connector as they do for the CLI; the
  request's `js-` id tells the service it answers a search. The service refuses an
  answer with an issue from another project, a `self` URL on another site or
  for another issue, or over 1 MiB, and keeps the search it makes of an
  accepted answer for 5 minutes, then serves it as `stale` while it asks
  again, as for reads.
- **Verdicts.** A search is `complete` only when Jira's last page came back
  (or the connector says `isLast`), nothing was cut, at most 200 candidates
  were found, and every issue had a key in the project. Otherwise it is
  `partial` with a `candidates` gap (`truncated`, or `absent` for issues it
  left out), and a cut answer adds a `response` gap. A page refused with 401
  or 403 is `denied` and `inaccessible` on any page. A page refused with 400
  or 404 is `missing`, and any other failure `unreachable`: `inaccessible`
  when it is the first page, and `partial` with that reason when earlier
  pages were read.

Option 2 queries projects the map never named, so a search could reach
issues the user didn't scope it to. Option 3 misses exactly the children the
reverse lookup is for.

## Consequences

- Good: a child that names its map only in its own description is found.
- Good: a capped, cut, refused or unpageable search is never `complete`, so
  it is never read as "no children".
- Bad: every CLI search costs one more call, for the empty page that ends
  it.
- Bad: CLI search results carry no `self`, so only the read that confirms a
  candidate checks which site answered it.
- Bad: a child in another project than its map isn't found by the search.
- Bad: the text match finds every issue that mentions the map, so each
  candidate costs a read to confirm.
- Neutral: `wf.jira.answer` takes `issues` and `isLast` for the new `js-`
  request kind, and refuses them for a read request, as it refuses `issue`
  for a search. One call keeps the `execute` catalog within its size budget
  and gives an agent one call to learn.
