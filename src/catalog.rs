use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::types::{doc_block, is_identifier, property_key, sanitize_identifier, signature};
use crate::upstream::{T3_NAMESPACE, ToolDef, qualified};
use crate::wf_pr::WATCH_GUIDANCE;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub kind: &'static str,
    pub server: String,
    pub description: String,
    pub signature: String,
    pub input_schema: Value,
}

pub struct Catalog {
    pub entries: Vec<Entry>,
    pub t3_names: BTreeSet<String>,
    pub upstream_names: BTreeMap<String, BTreeSet<String>>,
    namespaces: Vec<String>,
    pub json: String,
}

const WAKE_RESULT: &str = r#"{ handle: string; delivery: "noted" | "sent" | "queued" | "board"; detail?: string; card?: string; options?: string[]; warning?: string; closed?: boolean; snoozedUntil?: string; readyWhen?: string }"#;
const MERGE_SIGNATURE: &str = r#"wf.merge(input: { repo: string; pr?: number; head: string; method?: "merge" | "squash" | "rebase" }): Promise<{ repo: string; pr: number; head: string } & ({ status: "queued"; position: number | null; approval: string | null } | { status: "merged"; commit: string | null; method?: "merge" | "squash" | "rebase" } | { status: "waiting"; mergeState: string; approval: string; reason?: string; unconfirmed?: boolean } | { status: "refused"; reason: string })>;"#;
const CARD: &str = r#"{ id: string; kind: string; label: string | null; ticket: string | null; link: string | null; text: string; handle: string | null; options: string[]; at: string; atLocal: string; resolved?: string; resolution?: string | null; token: string; approval?: string; ask?: string; cause?: string; snoozedUntil?: string; readyWhen?: string; watch?: { cause: "busyStall" | "awaitingAnswer"; since: string }; repo: string | null; project: { id: string; title: string | null } | null; run?: { epic: string }; asked?: { id: string; text: string; at: string; atLocal: string; answer?: { text: string; by: string; at: string; atLocal: string } }[] }"#;

const NEW_ISSUE: &str = r#"{ id: string; url: string; repo: string; number: number; label: string; title: string | null; note: string | null; thread: string; threadLink: string | null; threadTitle: string | null; at: string; atLocal: string; dismissed: boolean; dismissedAt: string | null; dismissedAtLocal: string | null; restoredAt: string | null; github: { state: "open" | "closed" | "unknown"; checkedAt: string | null; stale: { since: string; last: string; reason: "failed" | "notFound" | "identity" } | null; nodeId: string | null; repoId: string | null; repo: string | null; number: number | null; closedAt: string | null; history: { state: "open" | "closed" | "unknown"; seenAt: string }[] }; checkedAtLocal: string | null }"#;
const ISSUE_WIRING: &str = "{ ok: boolean; blockedBy: { ref: string; status: \"linked\" | \"alreadyLinked\" | \"error\"; error?: string }[]; parent: { ref: string; status: \"linked\" | \"alreadyLinked\" | \"error\"; error?: string } | null; labels: { name: string; status: \"added\" | \"createdAndAdded\" | \"alreadyApplied\" | \"error\"; error?: string }[]; errors: { op: string; target: string; message: string; permission: boolean }[] }";
const ISSUE_STATUS: &str = "{ set: true; changed: boolean; issue: string; status: string; previous: string | null } | { set: false; issue: string; reason: \"noStatuses\" | \"unknownStatus\" | \"kept\" | \"closed\" | \"otherIssue\" | \"openPr\" | \"deferred\" | \"failed\"; message: string; status?: string | null; available?: string[]; permission?: boolean }";
const SKIPPED: &str = "{ instanceId: string; reason: string }";
const ISSUE_REF: &str = "{ repo: string; number: number; label: string; url: string; title: string | null }";
const FLOW_ISSUE: &str = "{ repo: string; number: number; label: string; url: string; title: string; priority: \"high\" | \"medium\" | \"low\" | null; milestone: { title: string; dueOn: string | null } | null; createdAt: string; parent: { repo: string; number: number; label: string; url: string; title: string | null } | null; unblockedBy: { repo: string; number: number; label: string; url: string; title: string | null }[]; wait: { kind: string; actor: string; hold: string; next: string; targets: object[]; advisory?: object[] } }";
const GRAPH_NODE: &str = "{ id: string; repo: string; number: number; label: string; url: string; title: string | null; state: \"open\" | \"closed\" | null; tracked: boolean; labels: string[]; priority: \"high\" | \"medium\" | \"low\" | null; milestone: { title: string; dueOn: string | null } | null; track: string; trackBy: \"label\" | \"epic\" | \"milestone\" | \"component\" | \"independent\"; parent: string | null; subIssues: string[]; moreSubIssues: boolean; blockedBy: string[]; moreBlockers: boolean; unlocks: string[]; flowList: \"queue\" | \"blocked\" | \"skipped\" | null; ready: boolean; external: boolean; ticket: { thread: string | null; link: string | null; status: string } | null; warnings: { kind: \"cycle\" | \"unresolved\" | \"blockedLabel\"; message: string; raw?: string }[]; optIn?: { on: boolean; inFlow: boolean; locked?: string } }";
const PR_STACK_BLOCK: &str = "{ repo: string; number: number; label: string; url: string; branch?: string; baseBranch?: string; pr?: number; basePr?: number; part?: string }";
const FLOW_CAPACITY: &str = "{ flow: object; tickets: object; execution: object; room: number; free: number; heldBy: string | null; runningWorkers: number; pendingLaunches: number; watchers: number; offers: number; eligible: number; runs: object[]; idleReleaseMinutes: number }";
const FILE_CONFLICT_BLOCK: &str = "{ repo: string; number: number; label: string; url: string; files: string[] }";
const OPEN_PR_BLOCK: &str =
    "{ repo: string; number: number; url: string; draft: boolean; author: string | null; title?: string }";
const GRAPH_EDGE: &str = "{ from: string; to: string; kind: \"blockedBy\" | \"parent\" | \"prStack\" | \"fileConflict\" | \"codeDep\"; source: \"github\" | \"body\" | \"git\" | \"code\"; branch?: string; baseBranch?: string; pr?: number; basePr?: number; part?: string; files?: string[]; modules?: string[]; symbols?: string[] }";
const RUN_TARGET: &str = "{ kind: \"lane\"; lane: string } | { kind: \"epic\"; epic: string }";
const MAP_TARGET: &str = "{ kind: \"map\"; site: string; key: string }";
const RUN_TICKET: &str = "{ label: string; thread?: string; link?: string; status: string; blocked?: true }";
const RUN_CHILD: &str = "{ site: string; key: string; url: string; title?: string; status: \"running\" | \"start\" | \"ready\" | \"waiting\" | \"stalled\" | \"skipped\" | \"done\"; reason?: \"external\" | \"blockerUnread\" | \"cycle\" | \"inRun\" | \"launchFailed\" | \"parents\" | \"unapproved\" | \"unconfirmed\" | \"unread\" | \"unresolved\" | \"left\" | \"fileConflict\"; on?: string[]; why: string; ticket?: { label: string; thread?: string; link?: string; status: string; blocked?: true } }";
const RUN_ISSUE: &str =
    "{ id: string; repo: string; number: number; label: string; url: string; title: string; node?: string }";
const RUN_ENTRY: &str = "{ id: string; repo: string; number: number; label: string; url: string; title: string; node?: string; status: \"running\" | \"start\" | \"ready\" | \"waiting\" | \"stalled\" | \"skipped\" | \"done\"; reason?: \"closed\" | \"external\" | \"running\" | \"cycle\" | \"skipped\" | \"inRun\" | \"parentTicket\" | \"uncovered\" | \"unread\" | \"outside\" | \"epic\"; on?: string[]; why: string }";
const RUN_STATE: &str = "\"active\" | \"paused\" | \"cancelled\" | \"done\"";
const RUN_ARGS: &str = "{ lane?: string; epic?: string; slots?: number; project?: string }";
const MAP_PREVIEW: &str = "{ membership: string; start: object[] }";

const THEME_FILE: &str = "{ version: 1; name: string; appearance: \"light\" | \"dark\"; canvas: string; accent: string; colors?: Record<string, string>; variants?: { light?: { canvas?: string; accent?: string; colors?: Record<string, string> }; dark?: { canvas?: string; accent?: string; colors?: Record<string, string> } }; source?: { kind: string; label?: string; pack?: { extension: string; version: string; palette: string } } }";
const STORED_THEME: &str = "{ id: string; name: string; file: THEME_FILE; updatedAt: string; version: string; proposal?: { thread: string | null; basedOn: string | null; at: string } }";
const THEME_MODE: &str =
    "{ id: string; name: string; picked: boolean; file: THEME_FILE | null; palette: Record<string, string> }";

const FLOW_TICKET: &str = "{ label: string; repo: string; number: number; url: string; thread: string | null; link: string | null; node?: string; uncounted?: \"pullRequest\" | \"watchesRun\" | \"notInFlow\" | \"paused\" | \"idle\" }";

fn builtin(name: &str, kind: &'static str, description: &str, sig: &str, input: Value) -> Entry {
    Entry {
        name: name.into(),
        kind,
        server: kind.into(),
        description: description.into(),
        signature: format!("{}{sig}", doc_block(description, "")),
        input_schema: input,
    }
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

fn run_args(start: bool) -> Value {
    let mut props = json!({"lane": {"type": "string", "description": "a graph lane name (a node's track)"},
               "epic": {"type": "string", "description": "an epic (owner/name#N or GitHub URL) or a Jira map key/URL"},
               "slots": {"type": "integer", "minimum": 1, "description": "the run's own slot count; default flow.maxTickets, at most maxActiveWork"},
               "project": {"type": "string", "description": "a Jira map only: chosen T3 project id/title for same-project children"}});
    if start {
        props["membership"] = json!({"type": "string", "description": "a Jira map only: the membership its wf.flow.preview returned; the start throws once the map gains or loses a child"});
        props["allowOpenPrs"] = json!({"type": "array", "items": {"type": "string"}, "description": "explicitly approved open PR refs (owner/name#N) to proceed past when starting a GitHub epic run"});
    }
    obj(props, &[])
}

fn run_id() -> Value {
    obj(json!({"run": {"type": "string", "description": "the run id, such as run-1"}}), &["run"])
}

fn run_child() -> Value {
    obj(
        json!({
            "run": {"type": "string", "description": "the run id, such as run-1"},
            "child": {"type": "string", "description": "the child's Jira key (such as PROJ-2) or browse URL"}
        }),
        &["run", "child"],
    )
}

fn with_identity(mut props: Value) -> Value {
    let issue = json!({
        "type": "string",
        "description": "GitHub issue (<owner>/<repo>#<n> or URL), GitLab issue URL (https://<host>/<group>/<project>/-/issues/<n>), or Jira key/URL (PROJ-123 or https://<host>/browse/PROJ-123)"
    });
    props["issue"] = issue.clone();
    props["parentIssue"] = issue;
    props["part"] = json!({"type": "string", "description": "n/N, such as \"1/4\""});
    props["profile"] = profile_prop();
    props
}

fn profile_prop() -> Value {
    json!({"type": "string", "description": "a work profile name from the workflow config's profiles"})
}

pub fn builtins() -> Vec<Entry> {
    let report_fields = format!(
        "added: boolean; restored?: true; reason?: \"reported\" | \"ticket\"; issue?: {NEW_ISSUE}; ticket?: {{ label: string; thread: string | null; link: string | null; done: boolean }}"
    );
    let filed_issue = format!(
        "{{ id: string | null; inputIndex: number; repo: string; number: number; label: string; url: string; title: string; body: string; parent: string | null; blockedBy: string[]; labels: string[]; reported: {{ {report_fields}; message?: string; error?: string }} | null; wiring: {ISSUE_WIRING} | null; issueStatus?: {ISSUE_STATUS} }}"
    );
    let kinds = json!(["note", "event", "gate", "blocker", "report", "handoff", "closed"]);
    let link = obj(
        with_identity(json!({"parent": {"type": "string"}, "label": {"type": "string"}, "role": {"type": "string"},
               "down": {"type": "integer"}, "miss": {"type": "integer"}, "stall": {"type": "integer"},
               "launchId": {"type": "string"}})),
        &["parent", "label", "role"],
    );
    vec![
        builtin(
            "mem.get",
            "mem",
            "Read a JSON value from this session's namespace; null when absent.",
            "mem.get(key: string): Promise<unknown | null>;",
            obj(json!({"key": {"type": "string"}}), &["key"]),
        ),
        builtin(
            "mem.set",
            "mem",
            "Store a JSON value (up to 1 MB) under key. Survives restarts.",
            "mem.set(key: string, value: unknown): Promise<null>;",
            obj(json!({"key": {"type": "string"}, "value": {}}), &["key", "value"]),
        ),
        builtin(
            "mem.del",
            "mem",
            "Delete a key; true when it existed.",
            "mem.del(key: string): Promise<boolean>;",
            obj(json!({"key": {"type": "string"}}), &["key"]),
        ),
        builtin(
            "mem.list",
            "mem",
            "Keys in the namespace, sorted, optionally starting with prefix.",
            "mem.list(prefix?: string): Promise<string[]>;",
            obj(json!({"prefix": {"type": "string"}}), &[]),
        ),
        builtin(
            "mem.ns",
            "mem",
            "The same get/set/del/list API on another namespace, shared across threads (for example \"work:widgets#41\"). Synchronous.",
            "mem.ns(name: string): { get; set; del; list };",
            obj(json!({"name": {"type": "string"}}), &["name"]),
        ),
        builtin(
            "vars",
            "mem",
            "A plain object restored before each execute and saved after it, per session (default: your thread). Assign fields; keep it JSON-serializable.",
            "vars: Record<string, unknown>;",
            json!({}),
        ),
        builtin(
            "wf.init",
            "wf",
            "Start this thread with a role: overseer, ticket or worker. A role the overseer role lists as a child (ticket by default) with no open link joins the board (parent \"board\"), labeled from its board launch, `label`, or its T3 title, so its gates become board cards; root: true keeps it a standalone root. Other roles start as roots. A thread the board launched clears its own pending launch, matched by thread id. Optional issue, parentIssue and part are stored on the board link it joins. profile names a work profile and is stored on the link the thread joins or already holds, so wf.slot resolves review, passes and models through it for this thread and its children; a thread with no link throws on profile.",
            "wf.init(input: { role: string; label?: string; root?: boolean; issue?: string; parentIssue?: string; part?: string; profile?: string }): Promise<{ thread: string; role: string; root: boolean; parent?: string; label?: string; profile?: string | null; watcher: string }>;",
            obj(
                with_identity(
                    json!({"role": {"type": "string"}, "label": {"type": "string"}, "root": {"type": "boolean"}}),
                ),
                &["role"],
            ),
        ),
        builtin(
            "wf.openChild",
            "wf",
            "Prepare a link to a child thread you are about to launch. It never refuses a child for lack of maxActiveWork execution slots; each open worker takes one until its ticket has been idle for flow.idleReleaseMinutes. Paste the returned brief verbatim at the end of the child's launch brief; the child binds the link with wf.join, whose call there carries any issue, parentIssue and part given here. pr stores the PR description format on the child's link, so wf.pr can check a worker's opened event without the ticket, and pr.method lets inspan merge on the board's \"merge\" answer without the ticket. issue and parentIssue (GitHub issue ref, GitLab issue URL, or Jira key/URL) name the child's issue and its epic, and part (n/N, such as \"1/4\") which of the epic's PRs it is; wf.board() and the board return all three. profile names a work profile the join carries onto the child's link for its wf.slot calls (unchecked here; a name the config no longer has warns there and resolves the base slots). plan (a wf.split id) binds a worker to PR n of its part n/N.",
            "wf.openChild(input: { role: string; label: string; issue?: string; parentIssue?: string; part?: string; profile?: string; plan?: string; pr?: { format?: string; sections?: Record<string, string[]>; passes?: string[]; mergeOnly?: boolean; method?: \"merge\" | \"squash\" | \"rebase\" } }): Promise<{ brief: string; params: { down: number; miss: number; stall: number } }>;",
            obj(
                with_identity(json!({"role": {"type": "string"}, "label": {"type": "string"}, "plan": {"type": "string"}, "pr": {
                    "type": "object",
                    "additionalProperties": false,
                    "description": "the PR description format wf.pr checks a worker's opened event against",
                    "properties": {
                        "format": {"type": "string", "description": "the format skill the Publishing line must name; \"pr\" also requires the pr skill's sections. Required unless mergeOnly or method is set"},
                        "sections": {"type": "object", "additionalProperties": {"type": "array", "items": {"type": "string"}},
                                     "description": "more headings the description needs, each with the text it must hold"},
                        "passes": {"type": "array", "items": {"type": "string"}, "description": "the PR's own passes from the split"},
                        "mergeOnly": {"type": "boolean", "description": "a targeted fix PR: its ready event wakes the ticket"},
                        "method": {"type": "string", "enum": ["merge", "squash", "rebase"], "description": "the repo's merge method; with it, inspan merges the PR in code on the user's \"merge\" answer to its merge card"}
                    }
                }})),
                &["role", "label"],
            ),
        ),
        builtin(
            "wf.join",
            "wf",
            "Join the link a parent opened (the call is in your launch brief). The watcher then nudges you after `down` idle minutes with no gate open. A rejoin without issue, parentIssue, part or profile keeps the ones the link has. profile is the work profile the link carries: wf.slot resolves through this thread's link profile, else its parent link's, unless the call names one. A worker link with no issue takes one from the closing-issue references (Closes #N) of its PR at the next GitHub reconcile.",
            "wf.join(input: { parent: string; label: string; role: string; down?: number; miss?: number; stall?: number; issue?: string; parentIssue?: string; part?: string; profile?: string; launchId?: string }): Promise<{ parent: string; label: string; params: { down: number; miss: number; stall: number } }>;",
            link,
        ),
        builtin(
            "wf.send",
            "wf",
            "Send to your parent. note: stored, never wakes, reaches the parent as a digest line at its next wake. event/gate/blocker/report wake it per link policy (overseer links turn events into notes); wake overrides the policy. gate also opens a gate (no nudges until cleared). handoff/closed close the link. With parent \"board\": note/event go to the board's feed, gate/blocker/report become a decision card (delivery \"board\", card id, its buttons as options), handoff/closed mark the ticket done. options (gate/blocker/report) sets the card's buttons instead of parsing the body: one line each, 1-60 chars, unique ignoring case, at most 8; a bad entry fails the send. A gate card with no buttons returns a warning. A blocker needs ask (one question of at most 300 chars naming the choices; answers in options, evidence in an optional body) or an **ACTION NEEDED:** line in body, else it fails; ask (blocker only) becomes its opening **ACTION NEEDED:** line, shown as the card's ask and never cut by bodyCap. cause (blocker only, 1-120 chars, one line) names a shared failure, repository and branch first, such as a failing check on main: the board groups open blockers with the same cause (ignoring case and spacing), across repositories, as linked cards each answered on its own; a thread parent gets a closing Cause: line. readyAt (gate/blocker) is a future ISO 8601 time, rounded up to a second: the board card starts snoozed until then (out of Needs you, any gate the send opened left open, nudges and escalations held) and comes back on its own; the result carries snoozedUntil. readyWhen (needs readyAt, at most 500 chars) is the condition the thread checks itself, shown on the card; once it holds, ask again with fresh numbers: a new gate from the same thread that reaches the board replaces its gate card, snoozed or not, showing at once unless it has its own readyAt. A new blocker never replaces an earlier one, so send an ask to be re-asked as a gate. To a thread parent an ask makes no card and is not held: it follows the wake policy, with Ready at: and Ready when: lines after the body in wf.show and any wake. When a ticket's handoff/closed closes its link and its GitHub issue is closed, in a repository with planning statuses, the Status moves to Done, or Not planned when GitHub closed it as not planned, returned as issueStatus; a failed move never fails the send. If the issue is still open, inspan never closes it: it opens a board report card naming it, answered \"closed it\" (checks it is closed, resolves the card, settles the Status) or \"launch again\" (launches a new ticket; any other reply launches one with the reply as what remains), and returns openIssue with the issue and card id. plan (gate only): this ticket's wf.split id, kept with its card.",
            &format!(
                "wf.send(input: {{ kind: \"note\" | \"event\" | \"gate\" | \"blocker\" | \"report\" | \"handoff\" | \"closed\"; body: string; cause?: never; gate?: string; wake?: boolean; options?: string[]; readyAt?: string; readyWhen?: string; plan?: string }} | {{ kind: \"blocker\"; ask: string; body?: string; cause?: string; wake?: boolean; options?: string[]; readyAt?: string; readyWhen?: string }} | {{ kind: \"blocker\"; body: string; cause?: string; wake?: boolean; options?: string[]; readyAt?: string; readyWhen?: string }}): Promise<{WAKE_RESULT} & {{ issueStatus?: {ISSUE_STATUS}; openIssue?: {{ issue: string; card: string }} }}>;"
            ),
            {
                let mut schema = obj(
                    json!({"kind": {"enum": kinds}, "body": {"type": "string"}, "ask": {"type": "string", "maxLength": 300}, "cause": {"type": "string", "maxLength": 120},
                        "gate": {"type": "string"}, "wake": {"type": "boolean"},
                        "options": {"type": "array", "items": {"type": "string"}, "maxItems": 8},
                        "readyAt": {"type": "string"}, "readyWhen": {"type": "string", "maxLength": 500},
                        "plan": {"type": "string"}}),
                    &["kind"],
                );
                schema["anyOf"] = json!([
                    {"required": ["body"], "not": {"anyOf": [{"required": ["ask"]}, {"required": ["cause"]}]}},
                    {"required": ["ask"], "properties": {"kind": {"const": "blocker"}}},
                    {"required": ["body"], "properties": {"kind": {"const": "blocker"}}}
                ]);
                schema
            },
        ),
        builtin(
            "wf.reply",
            "wf",
            "Send to one of your children (by label or thread id); a closed link needs reopen: true. Give to, ask, or both; with ask and no to, it goes to the worker that card relays now, even after a pool move. ask names a question the user asked on a board card that child sent past you (the ask id from \"The user asks about <id>\"): the reply carries the user's decision, so once it is sent (or queued for the child's turn end) inspan resolves the card and returns its id as settled. An ask on no open card from that child under you throws before anything is sent.",
            &format!("wf.reply(input: {{ to: string; body: string; reopen?: boolean; ask?: string }} | {{ to?: string; body: string; reopen?: boolean; ask: string }}): Promise<{WAKE_RESULT} & {{ settled?: string }}>;"),
            {
                let mut schema = obj(
                    json!({"to": {"type": "string"}, "body": {"type": "string"}, "reopen": {"type": "boolean"}, "ask": {"type": "string"}}),
                    &["body"],
                );
                schema["anyOf"] = json!([{"required": ["to"]}, {"required": ["ask"]}]);
                schema
            },
        ),
        builtin(
            "wf.cardReply",
            "wf",
            "Answer the user's question on an open board card. When the user asks about a card (an [inspan reply] that opens \"The user asks about <id>\" and names an ask id), the card stays open, marked asked, and this attaches your answer to that question for the user to read on the card before picking an answer. It never resolves the card or moves its gate: the card resolves when the user picks an answer, when a ticket sends the worker the card relays its answer with wf.reply({ ask, body }), when the gate is cleared or superseded, or when the ticket hands off. Only the card's ticket, or the worker it relays, can answer on it. A second call replaces the answer to the same question. Throws when the card is not open or has no question with that ask id.",
            "wf.cardReply(input: { card: string; ask: string; body: string }): Promise<{ card: string; question: string; answered: true }>;",
            obj(json!({"card": {"type": "string"}, "ask": {"type": "string"}, "body": {"type": "string"}}), &["card", "ask", "body"]),
        ),
        builtin(
            "wf.reviveCard",
            "wf",
            "Put a card the user answered back on the board, with your answer. When an [inspan reply] that opens \"The user says <text> about <id>\" is really a question needing a follow-up before the gate can move, call this instead of answering only in your thread: the card returns to Needs you with the same text and options, the user's text as an asked question with your answer under it (as wf.cardReply shows one), its earlier resolution reading revived: <text> instead of answered: <text>. It keeps its id unless another open card holds it now; the result names its id. It resolves as any card does. Only the card's ticket, or the worker it relays, can revive it, within 24 hours of the answer. Card ids are reused, so when two answered cards with that id are yours in that window, pass msg, the handle in the reply's header (msg=m42). Throws for a card not yours, resolved over 24 hours ago, whose gate was cleared, reopened or superseded, whose thread handed off, or not answered by a reply sent to you (dismissed, settled, superseded, merged, or already revived).",
            "wf.reviveCard(card: string, input: { answer: string; msg?: string }): Promise<{ card: string; revived: string; question: string; options: string[] }>;",
            obj(json!({"card": {"type": "string"}, "answer": {"type": "string"}, "msg": {"type": "string"}}), &["card", "answer"]),
        ),
        builtin(
            "wf.exception",
            "wf",
            "Ask for one owner decision in Needs You from any thread. Use githubPush when the GitHub App cannot push a working branch, including a workflow edit. Give the project origin, exact branch, full local and remote commit ids (before = new for creation), intended login and reason. Only the owner's click can run it. Never switch accounts or include credentials. For a process exception name one action and precise target. Wait for the wake, then call wf.exception.take.",
            "wf.exception(input: { kind: \"process\"; action: string; target: string; reason: string } | { kind: \"githubPush\"; repo: string; branch: string; head: string; before: string; login: string; reason: string }): Promise<{ status: \"pending\"; card: string; request: string; expiresAt: string }>;",
            json!({"oneOf":[
                obj(json!({"kind":{"const":"process"},"action":{"type":"string","maxLength":240},"target":{"type":"string","maxLength":240},"reason":{"type":"string","maxLength":600}}), &["kind","action","target","reason"]),
                obj(json!({"kind":{"const":"githubPush"},"repo":{"type":"string"},"branch":{"type":"string","maxLength":200},"head":{"type":"string","pattern":"^[0-9a-f]{40}$"},"before":{"type":"string","pattern":"^(new|[0-9a-f]{40})$"},"login":{"type":"string"},"reason":{"type":"string","maxLength":600}}), &["kind","repo","branch","head","before","login","reason"])
            ]}),
        ),
        builtin(
            "wf.exception.take",
            "wf",
            "Claim this thread's process exception once within an hour. Only granted authorizes one attempt at exactly the returned scope. Recheck the target. For githubPush this only reads the result. Verify the remote and never repeat the push.",
            "wf.exception.take(input: { request: string }): Promise<{ request: string; status: \"granted\"; scope: { kind: \"process\"; action: string; target: string; reason: string } } | { request: string; status: \"stopped\" | \"rejected\"; detail: string } | { request: string; status: \"pending\" | \"denied\" | \"expired\" | \"used\" | \"cancelled\" | \"pushing\" | \"pushed\" | \"unchanged\" | \"unconfirmed\" }>;",
            obj(json!({"request":{"type":"string"}}), &["request"]),
        ),
        builtin(
            "wf.exception.cancel",
            "wf",
            "Withdraw this thread's open request if it is no longer needed or its target changed. Cannot approve or restore a request.",
            "wf.exception.cancel(input: { request: string }): Promise<{ status: \"cancelled\"; request: string }>;",
            obj(json!({"request":{"type":"string"}}), &["request"]),
        ),
        builtin(
            "wf.gate",
            "wf",
            "Open a gate while you wait on a person ({open: \"merge\"}); the watcher does not nudge you until {clear: true}.",
            "wf.gate(input: { open: string } | { clear: true }): Promise<{ gate: string | null }>;",
            obj(json!({"open": {"type": "string"}, "clear": {"type": "boolean"}}), &[]),
        ),
        builtin(
            "wf.pause",
            "wf",
            "Pause a link the work is meant to sit on: your own parent link, or a child's ({child: label or thread id}). The watcher sends a paused link no nudges, escalations or reports, and the board shows it as paused, not idle. A paused board ticket holds no maxActiveWork execution slot, and a paused worker no slot of its own, so a pause can let the flow pick again. {paused: false} resumes it with a fresh nudge count.",
            "wf.pause(input?: { child?: string; paused?: boolean }): Promise<{ label: string; paused: boolean }>;",
            obj(json!({"child": {"type": "string"}, "paused": {"type": "boolean"}}), &[]),
        ),
        builtin(
            "wf.close",
            "wf",
            "Close a child link without a handoff (by label or thread id); the watcher stops watching it.",
            "wf.close(input: { child: string }): Promise<{ closed: string }>;",
            obj(json!({"child": {"type": "string"}}), &["child"]),
        ),
        builtin(
            "wf.inbox",
            "wf",
            "Unread notes from your children, oldest first; marks them read.",
            "wf.inbox(): Promise<{ handle: string; at: string; label: string; kind: string; head: string }[]>;",
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.show",
            "wf",
            "One stored message in full, by handle (\"m12\").",
            "wf.show(handle: string): Promise<{ handle: string; kind: string; from: string; to: string; at: string; body: string }>;",
            obj(json!({"handle": {"type": "string"}}), &["handle"]),
        ),
        builtin(
            "wf.board",
            "wf",
            "Your parent link and one object per child link, with live T3 status. all: include closed links. parent: show that node's tree instead, each child with its workers (parent: \"board\" is the whole inspan board, no caller needed).",
            "wf.board(input?: { all?: boolean; parent?: string }): Promise<{ parent: { thread: string; label: string; closed: boolean; gate: string | null; profile: string | null } | null; children: { label: string; role: string; thread: string; link: string | null; status: string; asks: number; background: number; gate: string | null; paused: boolean; issue: string | null; parentIssue: string | null; part: string | null; profile: string | null; lastUp: string; nudges: number; unread: number; last: { handle: string; kind: string; head: string } | null }[] }>;",
            obj(json!({"all": {"type": "boolean"}, "parent": {"type": "string"}}), &[]),
        ),
        builtin(
            "wf.adopt",
            "wf",
            "Take over a retiring thread's open child links, pending links and queued messages.",
            "wf.adopt(input: { from: string }): Promise<{ adopted: string[]; pending: string[] }>;",
            obj(json!({"from": {"type": "string"}}), &["from"]),
        ),
        builtin(
            "wf.sweep",
            "wf",
            "Before finishing: open child links, never-joined links (dropped now), and whether your own parent link is still open.",
            "wf.sweep(): Promise<{ open: string[]; dropped: string[]; parentOpen: boolean }>;",
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.launchTicket",
            "wf",
            "Launch an inspan-ticket thread for a GitHub, GitLab or Jira issue on the Inspan board. project (id or title) picks the T3 project; else GitHub/GitLab match by origin remote and Jira or unmatched hosts use trackers config. Resolves models.ticket from args, project/repo overrides, .inspan.json/AGENTS.md, user workflow.json, legacy board.* keys, or default; pools add pool and reason. Unmapped/ambiguous project, invalid model/profile, or launch failure throws with an error card. Links store canonical issue slug, parentIssue, part and profile; duplicate open/pending issues and maxTicketsTotal throw. With flow on and launch not off, a GitHub epic or Jira map (project resolved first) launches as watcher: epicRun is { card, preview } with a gate card (null means no card ID returned, check wf.flow.runs() before waiting, run: { epic, site?, key?, membership? }) answered \"start run\" or \"split serially\" (preview required for a partial map or a destination too long for the card), { run } if already running, or { unread } when Jira could not be read (plain ticket). A complete Jira map with unrouted children and none to start or wait returns { preview } without card. No card will follow. Other tickets with nothing runnable launch plain. Moves GitHub Status to In progress as issueStatus.",
            &"wf.launchTicket(input: { issue: string; parentIssue?: string; part?: string; project?: string; title?: string; model?: string; effort?: string; profile?: string }): Promise<{ ok: true; label: string; thread: string; link: string | null; projectId: string; title: string; instanceId: string; model: string; effort: string | null; modelSource: \"argument\" | \".inspan.json\" | \".t3-workflow.json\" | \"AGENTS.md\" | `user${string}` | \"board\" | \"default\" | `profile ${string}`; pool?: string; reason?: string; epicRun?: { card?: string | null; preview: object } | { run: string } | { unread: string }; issueStatus?: ISSUE_STATUS }>;".replace("ISSUE_STATUS", ISSUE_STATUS),
            obj(
                json!({"issue": {"type": "string", "description": "GitHub issue (<owner>/<repo>#<n> or URL), GitLab issue URL (https://<host>/<group>/<project>/-/issues/<n>), or Jira key/URL (PROJ-123 or https://<host>/browse/PROJ-123)"},
                       "parentIssue": {"type": "string", "description": "GitHub issue ref, GitLab issue URL, or Jira key/URL"},
                       "part": {"type": "string", "description": "n/N, such as \"1/4\""},
                       "project": {"type": "string"}, "title": {"type": "string"}, "model": {"type": "string"}, "effort": {"type": "string"},
                       "profile": profile_prop()}),
                &["issue"],
            ),
        ),
        builtin(
            "wf.dispatch",
            "wf",
            "Launch a thread in a T3 project (id or title) to carry out a request, on the models.ticket slot resolved for that project as wf.launchTicket resolves it (pools included). The brief is the request word for word plus a board link, so the thread joins the board as a ticket labeled \"<project title>: <title>\" (title defaults to the request's first words), with \" (2)\" and up added when that label is taken. When the caller is the scratch thread of a board question (Ask), that question records dispatched: { thread, link, projectId, project, label }. An unknown project throws and launches nothing; an unavailable model, a board at the maxTicketsTotal cap, or a failed launch throws and leaves an error card. profile works as on wf.launchTicket.",
            "wf.dispatch(input: { project: string; request: string; title?: string; profile?: string }): Promise<{ ok: true; label: string; thread: string; link: string | null; projectId: string; title: string; instanceId: string; model: string; effort: string | null; modelSource: \"argument\" | \".inspan.json\" | \".t3-workflow.json\" | \"AGENTS.md\" | `user${string}` | \"board\" | \"default\" | `profile ${string}`; pool?: string; reason?: string }>;",
            obj(
                json!({"project": {"type": "string", "description": "T3 project id or title"},
                       "request": {"type": "string", "description": "what the launched thread should do, passed word for word"},
                       "title": {"type": "string", "description": "short topic for the board label"},
                       "profile": profile_prop()}),
                &["project", "request"],
            ),
        ),
        builtin(
            "wf.issue",
            "wf",
            &format!("Report a GitHub issue this thread just filed, so it shows on the board's new-issues list with a link back to this thread and when it was filed. Needs no parent link. A dropped ticket launch can bring the report back with restored: true. An issue already on the list, dismissed or not, or with a board ticket, adds nothing: added is false, and reason and message say why. With blockedBy, parent, track or priority and sync not false (it defaults to true then), it also wires native blocked-by links (addBlockedBy), the sub-issue parent (addSubIssue) and track:/priority: labels idempotently, creating missing labels. Existing links and labels succeed; GitHub and permission errors go in wiring.errors. From the list the user launches a ticket for it (as wf.launchTicket does) or dismisses it. With planning statuses, a newly reported issue with no Status (or Backlog) is set to Backlog unless sync is false, returned as issueStatus; it never fails the call. {WATCH_GUIDANCE}"),
            &format!(
                "wf.issue(input: {{ url: string; title?: string; note?: string; blockedBy?: string[]; parent?: string; track?: string; priority?: \"high\" | \"medium\" | \"low\"; sync?: boolean }}): Promise<{{ {report_fields}; message: string; wiring?: {ISSUE_WIRING}; issueStatus?: {ISSUE_STATUS} }}>;"
            ),
            obj(
                json!({
                    "url": {"type": "string", "description": "https://github.com/<owner>/<repo>/issues/<n> or <owner>/<repo>#<n>"},
                    "title": {"type": "string", "maxLength": 300},
                    "note": {"type": "string", "maxLength": 2000},
                    "blockedBy": {"type": "array", "items": {"type": "string"}, "description": "Issues that block this one: #N, owner/repo#N, or GitHub issue URL"},
                    "parent": {"type": "string", "description": "Parent epic issue: #N, owner/repo#N, or GitHub issue URL"},
                    "track": {"type": "string", "description": "Flow track slug; ensures and applies label \"track: <track>\""},
                    "priority": {"type": "string", "enum": ["high", "medium", "low"], "description": "Priority; ensures and applies label \"priority: <priority>\""},
                    "sync": {"type": "boolean", "description": "Wire native GitHub links and labels (defaults to true when blockedBy, parent, track, or priority is provided)"}
                }),
                &["url"],
            ),
        ),
        builtin(
            "wf.issueStatus",
            "wf",
            "Set a GitHub issue's native Status (its planning status, such as Backlog, Todo, In progress, In review, Done, Not planned) by name, matched case-insensitively against the repository's planningStatuses, through the setIssueStatus mutation. Needs no caller thread or link. Never throws on GitHub's side: no planning statuses, an unknown status name, or a failed read or write returns set: false with a reason (noStatuses, unknownStatus, failed) and a message. An issue already at that status is not written again (changed: false). Only a malformed issue ref or an empty status throws.",
            "wf.issueStatus(input: { url: string; status: string }): Promise<{ set: true; changed: boolean; issue: string; status: string; previous: string | null } | { set: false; issue: string; reason: \"noStatuses\" | \"unknownStatus\" | \"failed\"; message: string; available?: string[]; permission?: boolean }>;",
            obj(
                json!({
                    "url": {"type": "string", "description": "https://github.com/<owner>/<repo>/issues/<n> or <owner>/<repo>#<n>"},
                    "status": {"type": "string", "description": "Planning status name, such as \"In progress\" (case-insensitive)"}
                }),
                &["url", "status"],
            ),
        ),
        builtin(
            "wf.fileIssues",
            "wf",
            "Create a batch of GitHub issues forming a dependency DAG in one call. Items may carry symbolic local ids (such as \"P0\") that other items' blockedBy and parent reference, alongside external refs (#N, owner/repo#N, or URL). Validates every item, sorts topologically across parent and blockedBy edges, and rejects cycles or invalid references before any GitHub write. Creates issues in that order, writes the canonical ## Flow block (Parent, Blocked by, Track, Priority, Touches) with resolved #N (owner/repo#N across repos) into each body, wires native addBlockedBy, addSubIssue and labels (track:, priority:, flow.optIn.label when queue is true, plus custom labels) unless sync is false, and reports the issues to the board's new-issues list when called from a thread (unless report is false). Permission and wiring errors are reported in each item's wiring and the top-level errors, never swallowed. With planning statuses, each created issue is set to Backlog, or Todo when queue is true, unless sync is false, returned as the item's issueStatus.",
            &format!(
                "wf.fileIssues(input: {{ repo?: string; parent?: string; track?: string; priority?: \"high\" | \"medium\" | \"low\"; labels?: string[]; queue?: boolean; report?: boolean; sync?: boolean; issues: {{ id?: string; repo?: string; title: string; body?: string; blockedBy?: string[]; parent?: string; track?: string; priority?: \"high\" | \"medium\" | \"low\"; touches?: string[]; labels?: string[]; queue?: boolean; note?: string }}[] }}): Promise<{{ ok: boolean; order: string[]; issues: ({filed_issue})[]; byId: Record<string, {{ repo: string; number: number; label: string; url: string }}>; errors: {{ issue: string; op: string; target: string; message: string; permission: boolean }}[] }}>;"
            ),
            obj(
                json!({
                    "repo": {"type": "string", "description": "Default GitHub repo (owner/name) for items that omit repo"},
                    "parent": {"type": "string", "description": "Default parent (local id or GitHub issue ref)"},
                    "track": {"type": "string", "description": "Default flow track slug"},
                    "priority": {"type": "string", "enum": ["high", "medium", "low"], "description": "Default priority"},
                    "labels": {"type": "array", "items": {"type": "string"}, "description": "Default GitHub labels added to every created issue"},
                    "queue": {"type": "boolean", "description": "Default flow queue opt-in (applies config flow.optIn.label when set)"},
                    "report": {"type": "boolean", "description": "Record created issues on the board's new-issues list (default true when a caller thread is present)"},
                    "sync": {"type": "boolean", "description": "Wire native GitHub blockedBy, sub-issue links, and labels (default true)"},
                    "issues": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["title"],
                            "properties": {
                                "id": {"type": "string", "description": "Symbolic local id for blockedBy/parent references within this batch"},
                                "repo": {"type": "string", "description": "GitHub repo (owner/name); falls back to top-level repo"},
                                "title": {"type": "string", "maxLength": 300},
                                "body": {"type": "string", "description": "Markdown body; canonical ## Flow block is appended or replaced with resolved #N refs"},
                                "blockedBy": {"type": "array", "items": {"type": "string"}, "description": "Local ids or external GitHub issue refs"},
                                "parent": {"type": "string", "description": "Local id or external GitHub issue ref; falls back to top-level parent"},
                                "track": {"type": "string"},
                                "priority": {"type": "string", "enum": ["high", "medium", "low"]},
                                "touches": {"type": "array", "items": {"type": "string"}, "description": "Repo-relative paths written to ## Flow Touches:"},
                                "labels": {"type": "array", "items": {"type": "string"}},
                                "queue": {"type": "boolean", "description": "When true, applies config flow.optIn.label if configured"},
                                "note": {"type": "string", "maxLength": 2000}
                            }
                        }
                    }
                }),
                &["issues"],
            ),
        ),
        builtin(
            "wf.pick",
            "wf",
            "Pick a provider instance from a configured pool for one launch; the result and its reason name the driver, model and effort chosen (the pool's, or in a mixed pool the member's own). Skips members T3 reports disabled or constrained, members that do not list the model or offer the effort, and members marked limited; a member with a reserve is a last resort, picked only when every other is out. Under strategy cheapest, the lowest-cost runnable members take every launch, by weight among themselves. avoidDriver skips members of that driver (such as codex or claudeAgent; reason \"same driver as caller\"), so a reviewer from a mixed pool runs on another provider than the worker. avoidFamily skips members whose model is of that family (claude, gpt, gemini and so on; a model id names its own family), whatever the driver (reason \"same family as caller\"); with both, a member whose family its model id shows is judged by family alone, so avoidDriver then skips only that driver's members of unknown family. avoidFamilies and avoidDrivers take sets adding to the singular forms; known-unlike members beat unclassified ones, and picking an unclassified member sets warning. needs lists capability tags (vision, imagegen, local-files and so on) every picked member must have, from its capabilities in config.json or its model's (reason \"lacks <tag>\"); a role's modelSelection from wf.slot(\"role\") carries them. Pass modelSelection to t3_thread_launch, then report the thread with wf.picked. Throws, naming the pool, when no member can run or, in a pool that is not mixed, a member is not an instance of its driver; nothing is launched.",
            &format!(
                "wf.pick(input: {{ pool: string; avoidDriver?: string; avoidFamily?: string; avoidDrivers?: string[]; avoidFamilies?: string[]; needs?: string[] }}): Promise<{{ pool: string; pick: number; instanceId: string; driver: string; model: string; effort: string | null; options: {{ id: string; value: string }}[]; reason: string; skipped: {SKIPPED}[]; warning?: string; modelSelection: {{ instanceId: string; model: string; options?: {{ id: string; value: string }}[] }} }}>;"
            ),
            obj(
                json!({"pool": {"type": "string"},
                       "avoidDriver": {"type": "string", "description": "skip members of this driver, such as the caller's"},
                       "avoidFamily": {"type": "string", "description": "skip members of this model family, such as the caller's"},
                       "avoidDrivers": {"type": "array", "items": {"type": "string"}, "description": "skip members of any of these drivers"},
                       "avoidFamilies": {"type": "array", "items": {"type": "string"}, "description": "skip members of any of these model families, such as every family the work under review was built on"},
                       "needs": {"type": "array", "items": {"type": "string"}, "description": "capability tags, such as imagegen, that every picked member must have"}}),
                &["pool"],
            ),
        ),
        builtin(
            "wf.pickPanel",
            "wf",
            "Pick a panel, such as blind judges: seats on distinct models across at least minFamilies model families, all or nothing. spec is a pool name, { model, effort?, provider? }, { pool }, or a list of them in order of preference; role (ticket, worker, reviewer) takes that model slot instead (repo and profile as in wf.slot). Seats go to the earliest entry of each new family until minFamilies, then to the earliest remaining models; a pool fills one seat per model it can run, picked by its strategy. A model spec is picked like a priority pool of the instances offering it (its seat's pool is null). avoidFamilies skips those families. Every seat records its own pick: report each launch with wf.picked. Throws, recording no pick and debiting no credit, when the panel cannot be filled, naming the seats and families found and every skip with its reason.",
            &format!(
                "wf.pickPanel(input: {{ role?: \"ticket\" | \"worker\" | \"reviewer\"; spec?: string | {{ model: string; effort?: string; provider?: string }} | {{ pool: string }} | (string | {{ model: string; effort?: string; provider?: string }} | {{ pool: string }})[]; seats: number; minFamilies: number; avoidFamilies?: string[]; repo?: string; profile?: string }}): Promise<{{ seats: {{ seat: number; source: string; pool: string | null; pick: number; instanceId: string; driver: string; model: string; family: string | null; effort: string | null; options: {{ id: string; value: string }}[]; reason: string; skipped: {SKIPPED}[]; modelSelection: {{ instanceId: string; model: string; options?: {{ id: string; value: string }}[] }} }}[]; families: string[]; from: string; skipped: {{ source: string; instanceId?: string; model?: string; reason: string }}[]; warnings: string[] }}>;"
            ),
            obj(
                json!({"role": {"type": "string", "enum": ["ticket", "worker", "reviewer"], "description": "take this model slot's pool, list or model"},
                       "spec": {"description": "a pool name, a model spec { model, effort?, provider? }, { pool }, or a list of them"},
                       "seats": {"type": "integer", "minimum": 1, "maximum": 16},
                       "minFamilies": {"type": "integer", "minimum": 1, "description": "at most seats"},
                       "avoidFamilies": {"type": "array", "items": {"type": "string"}, "description": "model families (or model ids) to leave off the panel"},
                       "repo": {"type": "string", "description": "with role: the repository whose slots apply"},
                       "profile": profile_prop()}),
                &["seats", "minFamilies"],
            ),
        ),
        builtin(
            "wf.picked",
            "wf",
            "Record the thread a wf.pick launched, so the pool counts the pick as launched and inspan doctor --repair does not give it back. The board can then offer to move that thread to another member of its pool when it stops on a usage limit, unless the thread is a subagent. A thread launched without a recorded pick never gets that offer. Throws when the pick is unknown or already launched another thread.",
            "wf.picked(input: { pick: number; thread: string }): Promise<{ pick: number; pool: string; instanceId: string; thread: string }>;",
            obj(json!({"pick": {"type": "integer"}, "thread": {"type": "string"}}), &["pick", "thread"]),
        ),
        builtin(
            "wf.split",
            "wf",
            "Resolve a ticket's PR split from the workflow data into a stored plan for its approval: the lead's model from T3, each PR's worker and reviewer with what selected them, settings and approval effects. Never picks a pool account. Pass id as wf.send's plan.",
            "wf.split(input: { prs: { title: string; branch: string; scope: string; acceptance: string; subIssue?: string; dependsOn?: string[]; profile?: string; files?: string[]; passes?: string[] }[]; settings: Record<string, string | { value: string; inferred?: boolean }>; approval: string[]; repo?: string }): Promise<{ id: string; markdown: string; profiles: (string | null)[] }>;",
            obj(
                json!({"prs": {"type": "array", "minItems": 1, "maxItems": 20, "items": {"type": "object"}},
                       "settings": {"type": "object"},
                       "approval": {"type": "array", "minItems": 1, "items": {"type": "string"}},
                       "repo": {"type": "string"}}),
                &["prs", "settings", "approval"],
            ),
        ),
        builtin(
            "wf.split.launched",
            "wf",
            "Check a launched worker against its split plan and store it. verified waits on T3's executedModel. line stays out of issue and PR comments.",
            "wf.split.launched(input: { plan: string; pr: number; thread: string; pick?: number }): Promise<{ differences: string[]; asPlanned: boolean; verified: boolean; line: string }>;",
            obj(
                json!({"plan": {"type": "string"}, "pr": {"type": "integer", "minimum": 1},
                       "thread": {"type": "string"}, "pick": {"type": "integer"}}),
                &["plan", "pr", "thread"],
            ),
        ),
        builtin(
            "wf.pools",
            "wf",
            "Each configured pool with its members: driver, model and effort, weight, reserve (the member's own, else instances.<id>.reserve, else 0) and reserveInherited (true when the member sets none), cost, state (ready, limited, disabled, constrained, missing-model, missing-effort, or unknown when T3 did not answer), why, the limit's reset time (ISO and local), running threads, pick count and last pick. A mixed pool has null pool-level driver, model and effort, and a member's driver is null there when T3 did not answer. error names a member that is not an instance of the pool's driver, or says T3 did not answer. warnings flags a member that is the only one able to run the pool's model (in a mixed pool, the only one of its driver able to run its model), and suggests a reserve when it has none.",
            "wf.pools(): Promise<{ pool: string; mixed: boolean; driver: string | null; model: string | null; effort: string | null; strategy: \"weighted\" | \"priority\" | \"cheapest\" | \"headroom\"; moveOnLimit: \"ask\" | \"auto\" | \"never\"; error: string | null; warnings: string[]; members: { instanceId: string; driver: string | null; model: string; effort: string | null; weight: number; reserve: number; reserveInherited: boolean; cost: number; state: string; reason: string | null; limitedUntil: string | null; limitedUntilLocal: string | null; limitReason: string | null; usageLeft: number | null; usageResetsAt: string | null; usageResetsAtLocal: string | null; running: number | null; picks: number; lastPick: string | null; lastPickLocal: string | null }[] }[]>;",
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.usageStats",
            "wf",
            "How board ticket launches are routed now and over a recent window (models.ticket, else legacy board keys, else the default). In mode pool, each member carries its wf.pools state and a status: ready, reserve (usage at or below its reserve), unread (a reserve, no usage reading), limited, disabled or unknown (T3 did not answer), with reason; its picks, share (per shareBasis), weightShare, and reasons and skips by kind. Top-level reasons counts picks by kind, series has 24 buckets, recent the latest 20 picks, former picks of instances no longer in the pool. In mode single, members holds the one instance (share 1), and status reserve is a warning only. running lists active threads per instance, or is null with runningError. window is \"all\" or a count of m, h or d (default 24h). tokens and tokenSeries are null while no token source reports counts.",
            "wf.usageStats(input?: { window?: string }): Promise<{ window: string; since: string | null; sinceLocal: string | null; at: string; mode: \"pool\" | \"single\"; source: string; pool: string | null; strategy: \"weighted\" | \"priority\" | \"cheapest\" | \"headroom\" | null; error: string | null; warnings: string[]; picks: number; shareBasis: \"picks\" | \"weight\" | \"single\"; members: { instanceId: string | null; driver: string | null; model: string | null; effort: string | null; weight?: number; reserve?: number | null; reserveInherited?: boolean; cost?: number; state: string; status: \"ready\" | \"reserve\" | \"unread\" | \"limited\" | \"disabled\" | \"unknown\"; reason: string | null; limitedUntil: string | null; limitedUntilLocal: string | null; limitReason: string | null; usageLeft?: number | null; usageResetsAt?: string | null; usageResetsAtLocal?: string | null; running: number | null; picks: number; lastPick?: string | null; lastPickLocal?: string | null; share: number | null; weightShare?: number | null; reasons?: Record<string, number>; skips?: Record<string, number>; tokens: { input: number; output: number; runs: number } | null }[]; reasons: Record<string, number>; series: { start: string; bucketMinutes: number; buckets: { start: string; counts: Record<string, number> }[] } | null; tokens: { input: number; output: number; runs: number; byInstance: Record<string, { input: number; output: number; runs: number }>; byProvider: Record<string, { input: number; output: number; runs: number }> } | null; tokenSeries: { start: string; bucketMinutes: number; buckets: { start: string; input: Record<string, number>; output: Record<string, number> }[] } | null; recent: { at: string; atLocal: string; instanceId: string; kind: string; reason: string; thread: string | null }[]; former: { instanceId: string; picks: number }[]; running: { instanceId: string; threads: number }[] | null; runningError: string | null }>;",
            obj(json!({"window": {"type": "string"}}), &[]),
        ),
        builtin(
            "wf.reviewDuplicates",
            "wf",
            "Suggests likely duplicate review findings to confirm; opt-in per repo.",
            "wf.reviewDuplicates(input: { repo: string; pr?: number; branch?: string; findings: object[]; offset?: number; cursor?: string }): Promise<object>;",
            obj(
                json!({"repo": {"type": "string"}, "pr": {"type": "integer"}, "branch": {"type": "string"},
                       "findings": {"type": "array", "items": {"type": "object"}}, "timeoutMs": {"type": "integer"}, "offset": {"type": "integer"}, "cursor": {"type": "string"}}),
                &["repo", "findings"],
            ),
        ),
        builtin(
            "wf.status",
            "wf",
            "The service's own state, as the board header shows it: version, T3 connection, watcher, the release check, and skills, comparing the installed Inspan workflow skills and recorded setup steps with this release. skills.current is false when the skills are behind, edited, missing, installed by npx skills, or an automatic setup step is missing; present is false when no skills are installed; fixes lists the commands to run, in order. Reads the skills fresh on each call.",
            &format!(
                "wf.status(): Promise<{{ version: string; t3: {{ connected: boolean; lastError: string | null }}; tokenExpiresAt: string | null; tokenExpiresIso: string | null; watcher: {{ lastPass: string | null; lastPassAt: string | null; alive: boolean }}; openLinks: \"desktop\" | \"tab\"; update: {{ current: string; latest: string; available: boolean; notes: string; command: string }} | null; skills: {SKILLS} }}>;"
            ),
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.theme.read",
            "wf",
            "Read the board's color theme so you can write a theme file for wf.theme.propose. active.light and active.dark name the theme each mode paints (picked: false means no pick, so each skin keeps its own colors and the entry describes the skin board.layout names), with its theme file (null for Dispatch and Workspace, which have none) and every role's resolved color in palette. builtins and themes are the library; a theme with proposal is an agent's draft the user has not picked, edited or deleted. execute cuts results over 24,000 characters, so return only the fields you need. roles lists the roles colors and variants.<mode>.colors may set; derived roles are computed. bands gives each signal family's hue band and roles, contrast every pair the check measures with its min ratio, and rules the checks a proposal must pass.",
            &format!(
                "wf.theme.read(): Promise<{{ version: 1; defaultTheme: string; maxThemes: number; pick: {{ light: string | null; dark: string | null }} | null; active: {{ light: {THEME_MODE}; dark: {THEME_MODE} }}; builtins: {{ id: string; name: string; exact: boolean; file: {THEME_FILE} | null }}[]; themes: {STORED_THEME}[]; roles: string[]; derived: string[]; opaque: string[]; sourceKinds: string[]; chromaFloor: number; bands: {{ family: string; band: string; from: number; to: number; roles: string[]; saturated: string[] }}[]; interruptHolders: string[]; contrast: {{ pair: string; fg: string; bg: string; min: number; under: string[] }}[]; rules: string[] }}>;"
            )
            .replace("THEME_FILE", THEME_FILE),
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.theme.propose",
            "wf",
            "Propose a theme to the user. theme is a whole theme file ({ version: 1, name, appearance, canvas, accent, colors?, variants?, source? }); basedOn optionally names the theme it changes. It is checked as the board checks a saved theme. A passing file is saved to the library as a new draft under an id made from its name (never over an existing theme; a session's thread revises its own draft), with proposal: { thread, basedOn, at } (thread null over 200 characters) and source { kind: \"ai\" } when it has none. A proposal never changes the active theme: the user applies a draft by picking it on the board. A failing file is saved nowhere and returns status \"refused\" with every problem (path, message) and refusal (mode, role, pair, ratio, min), to fix and propose again. Throws when basedOn names no theme or a new draft would not fit the library.",
            &format!(
                "wf.theme.propose(input: {{ theme: {THEME_FILE}; basedOn?: string }}): Promise<{{ status: \"proposed\"; theme: {STORED_THEME}; active: {{ light: string | null; dark: string | null }}; rev: string | null }} | {{ status: \"refused\"; error: string; problems: {{ path: string; message: string }}[]; refusals: {{ mode: \"light\" | \"dark\"; role: string; pair?: string; ratio?: number; min?: number; message: string }}[] }}>;"
            )
            .replace("THEME_FILE", THEME_FILE),
            obj(json!({"theme": {"type": "object"}, "basedOn": {"type": "string"}}), &["theme"]),
        ),
        builtin(
            "wf.jira.answer",
            "wf",
            "Answer a Jira read or search request, as its wake says.",
            "wf.jira.answer(input: { request: string; ref: string; site: string; issue?: object; truncated?: string[]; issues?: object[]; isLast?: boolean; httpStatus?: number; error?: \"noConnector\" | \"failed\"; cloudId?: string }): Promise<{ status: \"accepted\" | \"refused\"; reason?: string; detail?: string; read?: object; search?: object }>;",
            obj(
                json!({"request": {"type": "string"}, "ref": {"type": "string"}, "site": {"type": "string"},
                       "issue": {"type": "object"}, "truncated": {"type": "array", "items": {"type": "string"}},
                       "issues": {"type": "array", "items": {"type": "object"}}, "isLast": {"type": "boolean"},
                       "httpStatus": {"type": "integer"},
                       "error": {"type": "string", "enum": ["noConnector", "failed"]},
                       "cloudId": {"type": "string"}}),
                &["request", "ref", "site"],
            ),
        ),
        builtin(
            "wf.slot",
            "wf",
            "One Inspan workflow slot, looked up by the step that uses it: review before opening a PR, passes when publishing, delivery for delivery stages and gates, models when launching. It resolves for your thread's T3 instance and project as your own session would see it: defaults, the user workflow.json, the repo's AGENTS.md Agent workflow block, the repo's .inspan.json (or legacy .t3-workflow.json), and the skills your agent's config folder has enabled. Each skill carries how to run it (the Skill tool, or the inline SKILL.md to read) or why it is skipped. For delivery, files filters steps by their paths globs and reports unmatched steps in skipped. review, passes and models resolve through a work profile from the config's profiles: the profile argument (an unknown name throws), else the profile on this thread's link, else its parent's, else the first route whose paths globs match one of files, else the base slots; profile in the result names it and its source, or is null. review also carries args (null when unset) and model, the models.reviewer slot with its modelSelection (null when unset, so the review skill uses its own default). A pool reviewer's modelSelection adds avoidFamily and avoidDriver (avoidFamilies and avoidDrivers for a set) to pass to wf.pick. A models.reviewer list resolves to the first entry that can run whose family (else driver) differs from the caller's, or models.worker's without a caller, with chain, chosen, skipped (each with its reason), reason, caller, and warning when every runnable entry is like the caller; a lone reviewer like the caller is taken with that warning. avoidFamilies and avoidDrivers (review and models only) replace the caller's family and driver with a set; an entry that cannot be told apart from the set is skipped unless none can run. A models.ticket or models.worker list resolves to its first entry that can run, with the same chain, chosen, skipped and reason, and spec and modelSelection from it. When no entry can run, modelSelection is null and problem names each entry's reason. role takes role, a name from the repo's .inspan.json roles (an unknown name throws), and returns a models-shaped entry plus the declared fields, via, binding and info. It resolves through the user's binding (repos[\"owner/name\"].roles), else its tier through the user's tiers, else built-in tiers, else its side; source and via name the step, binding is the user's binding or null, and info says why it fell through to its side. Its needs (capability tags such as imagegen) skip list entries that lack one (lacks) and pass to wf.pick through a pool's modelSelection; when nothing meets them, problem and needsProblem say so and modelSelection is null. line is the one-line summary; warnings names config problems. repo overrides the project's workspace root, for example with your worktree.",
            &format!(
                "wf.slot(name: \"role\", input: {{ role: string; repo?: string; instance?: string; skills?: string[]; files?: string[]; profile?: string }}): Promise<{}>;\nwf.slot(name: \"review\" | \"passes\" | \"delivery\" | \"models\" | \"credentials\", input?: {{ repo?: string; instance?: string; skills?: string[]; files?: string[]; profile?: string; avoidFamilies?: string[]; avoidDrivers?: string[] }}): Promise<{}>;",
                role_result(),
                slot_result()
            ),
            obj(
                json!({"name": {"enum": ["review", "passes", "delivery", "models", "credentials", "role"]}, "repo": {"type": "string"},
                       "instance": {"type": "string"}, "skills": {"type": "array", "items": {"type": "string"}},
                       "files": {"type": "array", "items": {"type": "string"}}, "profile": {"type": "string"},
                       "avoidFamilies": {"type": "array", "items": {"type": "string"}},
                       "avoidDrivers": {"type": "array", "items": {"type": "string"}},
                       "role": {"type": "string"}}),
                &["name"],
            ),
        ),
        builtin(
            "wf.renewal",
            "wf",
            "A command failed: pass its output, and the service matches it against the credentials slot's patterns. Returns the renewal skill to run, then retry the command once, or null when no pattern matches. skipped is true when the matching renewal skill no longer resolves; carry on as if none were configured.",
            &format!(
                "wf.renewal(input: {{ output: string; repo?: string; instance?: string }}): Promise<{{ match: string; skill: {SLOT_SKILL}; how: string; skipped: boolean; reason?: string; warnings: string[] }} | null>;"
            ),
            obj(
                json!({"output": {"type": "string"}, "repo": {"type": "string"}, "instance": {"type": "string"}}),
                &["output"],
            ),
        ),
        builtin(
            "wf.skill",
            "wf",
            "Any skill, looked up by name as the slots resolve theirs: the session-listed skills you pass in skills, then ~/.claude/skills, ~/.agents/skills, the project's .claude/skills, ~/.codex/skills, the Gemini config skills, the enabled Claude plugins and the Codex plugin cache, as your thread's T3 instance and project see them, reading a bounded prefix of each SKILL.md and leaving out any whose prefix cannot be read. A namespaced name (plugin:skill) matches only that plugin's skill. status is ok, ambiguous (the first match is returned, others lists the rest) or missing (others lists same-named skills in another namespace). invoke is skill, or inline with a readable path when the caller's harness has no Skill tool (Antigravity), the skill is in the Gemini folder, or it turns off model invocation; a session-listed skill not on disk has a null path, stays skill, and is a skip for a caller with no Skill tool. how says which: Skill tool, inline: read <path> and apply it, or skip with the reason. Throws, to retry, when T3 cannot say which instance and driver your thread runs on; with no caller thread it resolves as a Skill-tool harness. repo overrides the project's workspace root, such as with your worktree.",
            &format!(
                "wf.skill(input: {{ name: string; repo?: string; skills?: string[] }}): Promise<{} & {{ how: string; warnings: string[] }}>;",
                SLOT_SKILL.trim_end_matches(" | null")
            ),
            obj(
                json!({"name": {"type": "string"}, "repo": {"type": "string"},
                       "skills": {"type": "array", "items": {"type": "string"}}}),
                &["name"],
            ),
        ),
        builtin(
            "wf.slots",
            "wf",
            "Every Inspan workflow slot at once, as setup and the board need them, in the shape `inspan slots --json` prints. A role's step uses wf.slot instead. profile, or a route matching files, overlays that work profile on review, passes and models, as wf.slot does, and profile names the one that applied. profiles lists every configured profile with what it sets and the review, passes and models it resolves to; routes lists the path routes in match order (the repo's .inspan.json first, then the user workflow.json). roles lists the declared roles compactly (the declared fields, via, binding, source, spec, problem, needsProblem, profileProblems for each work profile that cannot meet a side role's needs, note and warning, texts cut to 200 characters, and chosen and chain for a bound list); wf.slot(\"role\") gives one in full.",
            &format!(
                "wf.slots(input?: {{ repo?: string; instance?: string; skills?: string[]; files?: string[]; profile?: string }}): Promise<{{ repo: string; config: string | null; repoConfig?: string | null; userRepo?: string; userProject?: string; review: object; passes: object; credentials: object; delivery: object; models: {{ ticket: object; worker: object; reviewer: object }}; profile: {PROFILE} | null; profiles: {{ name: string; source: string; sets: string[]; summary: string; review: object; passes: object; models: {{ ticket: object; worker: object; reviewer: object }} }}[]; routes: {{ paths: string[]; profile: string; source: string }}[]; roles: {{ slot: string; role: string; description: string; side: \"worker\" | \"reviewer\"; tier: string | null; needs: string[]; seats: number; minFamilies: number; catalog: string; via: string; binding: object | object[] | null; info: string[]; source: string; chain?: {{ spec: object; problem?: string }}[]; chosen?: number | null; spec: {{ model?: string; effort?: string; provider?: string; pool?: string }} | null; problem?: string; needsProblem?: string; profileProblems?: {{ profile: string; problem: string }}[]; note?: string | null; warning?: string }}[]; problems: string[]; warnings: string[]; context: {{ instance: string | null; driver: string | null; claudeDir: string; codexHome: string; folderFrom: \"reported\" | \"recorded\" | \"default\"; config: string }} }}>;"
            ),
            obj(
                json!({"repo": {"type": "string"}, "instance": {"type": "string"}, "skills": {"type": "array", "items": {"type": "string"}},
                       "files": {"type": "array", "items": {"type": "string"}}, "profile": {"type": "string"}}),
                &[],
            ),
        ),
        builtin(
            "wf.flow",
            "wf",
            "The project flow's ready queue and dependency graph, read live from GitHub across the covered repositories (flow.repos, else the GitHub remotes of active T3 projects, adjusted by flow.includeRepos and flow.excludeRepos). With flow.maxTickets set, queue lists in launch order (priority label high, medium, low, none; then milestone due date, none last; then oldest) each covered open issue matching flow.optIn (label and/or milestone) with no open or unresolved blocker (native blocked-by links, ## Flow blocks and prose such as Depends on, Blocked by or After, prStack edges from stacked open PRs, worktree branch ancestry, or ticket part n/N chains), no \"blocked\" or \"blocked: external\" label, no open board ticket on it or its parent, no unowned open pull request (draft or ready, same-repo or fork) closing or referencing it, and, with flow.serializeFileConflicts, no file overlap with a running ticket. blocked lists matching issues one of those holds, each with its open blockers and openPrs. skipped lists ready issues skipped on a launch card, out of queue until their labels or blockers change. running is the open board tickets for open covered issues; each takes a flow slot unless uncounted says why not: pullRequest (it has no recorded issue and its label names a pull request), watchesRun (an epic's watcher), notInFlow (its issue neither matches flow.optIn nor is a member of an active or paused run), paused or idle (nothing has run in it or its open workers for flow.idleReleaseMinutes; it counts again once it runs); more reasons may be added. active is the flow slots in use, counted against maxTickets (the running tickets with no uncounted, plus unpaused tickets the flow can neither tie to a repository nor rule out, which leaves out epic watchers, idle tickets and tickets recorded against an issue outside GitHub). free is the least of maxTickets minus active and capacity.room. Without flow.maxTickets, enabled is false and the lists are empty, and without graph nothing is read. graph: true adds graph, the dependency graph of GET /api/flow (read even with no flow block): nodes for open covered issues, active board tickets (tracked: true) and the issues they point at; edges (codeDep, from the local checkout, is advisory: it never holds readiness or launches, raises no cycle warning, and is skipped on queue-only reads); and warnings for cycles, unresolved references and \"blocked\" labels with no open blocker. A node lists blockedBy, unlocks, parent and subIssues as \"owner/name#N\" ids, flowList, ready, external (labelled \"blocked: external\", or every open hard blocker is outside the covered repos), track and trackBy (\"label\" from track:<name>, *-track, area:<name> or ## Flow Track:; else \"epic\", \"milestone\", \"component\" for 2+ connected nodes, or \"independent\"), ticket, warnings, and with flow.optIn, optIn: on (has the label), inFlow (matches the whole filter) and locked (why the board cannot toggle it). Each listed issue's wait names why it is not running, who acts and what to open; capacity splits the room by limit. runs lists the flow runs as wf.flow.runs() does, omitted when none. Read-only; throws when gh cannot read a covered repo.",
            &format!(
                "wf.flow(input?: {{ graph?: boolean }}): Promise<{{ enabled: boolean; launch: \"ask\" | \"auto\" | \"off\" | null; maxTickets: number; maxTicketsTotal: number; active: number; free: number; running: {FLOW_TICKET}[]; queue: {FLOW_ISSUE}[]; blocked: ({FLOW_ISSUE} & {{ blockers: {ISSUE_REF}[]; moreBlockers: boolean; external: boolean; blockedLabel?: boolean; unresolved?: string[]; prStack?: {PR_STACK_BLOCK}[]; fileConflicts?: {FILE_CONFLICT_BLOCK}[]; openPrs?: {OPEN_PR_BLOCK}[] }})[]; skipped: {FLOW_ISSUE}[]; capacity: {FLOW_CAPACITY}; runs?: Awaited<ReturnType<typeof wf.flow.runs>>; graph?: {{ nodes: {GRAPH_NODE}[]; edges: {GRAPH_EDGE}[]; warnings: {{ kind: \"cycle\" | \"unresolved\" | \"blockedLabel\"; message: string; nodes: string[]; raw?: string }}[] }} }}>;"
            ),
            obj(json!({"graph": {"type": "boolean"}}), &[]),
        ),
        builtin(
            "wf.flow.next",
            "wf",
            "Pick the first ready issue without a card. Launch mode \"ask\" offers a launch or skip card, \"auto\" calls wf.launchTicket and posts a feed event, and \"off\" or no flow.maxTickets disables the queue. Active runs launch first within their slots and report run. Active and paused runs get no launch cards. Open cards hold slots. Picks respect maxTicketsTotal and maxActiveWork as in wf.flow. offered lists open cards and retired lists cards closed this pass. The top-level reason explains an empty picked list. A failed live file conflict check posts an event and leaves the issue queued with reason and retryable: true on the pick. Other retryable failures and cap refusals also stay queued. Other launch failures skip the issue until its labels or blockers change. Throws when gh cannot read a covered repo.",
            "wf.flow.next(): Promise<{ launch: \"ask\" | \"auto\" | \"off\" | null; free: number; picked: { label: string; url: string; title: string; priority: \"high\" | \"medium\" | \"low\" | null; why: string; card?: string; run?: string; launched?: object; error?: string; reason?: string; retryable?: true }[]; offered: { label: string; card: string }[]; retired?: string[]; reason?: string }>;",
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.flow.discover",
            "wf",
            "Read a Jira map for the calling thread, which must be the open board ticket whose issue is the map. Whatever the service can't read itself (the map, its backlink search, each candidate child) becomes a Jira read or search request to this thread, answered with wf.jira.answer. Starts nothing, offers nothing and writes nothing to Jira. status is waiting (answer asked, then call again: later layers are asked only once the map and its search are answered), incomplete (failed says why) or complete (call wf.flow.preview). waitsOn names another thread that was asked first. retry: true asks again for every failed, refused or partial answer, which is otherwise served for 5 minutes. membershipConfirmed false means wf.flow.start would refuse the map. next says what to call.",
            "wf.flow.discover(input: { epic: string; retry?: boolean }): Promise<{ status: \"waiting\" | \"incomplete\" | \"complete\"; membershipConfirmed: boolean; next: string; target: { kind: \"jiraMap\"; site: string; key: string; url: string }; asked: { part: \"map\" | \"backlinks\" | \"candidate\"; key: string; url: string; request: string; handle?: string; waitsOn?: string }[]; failed: { part: \"map\" | \"backlinks\" | \"candidate\"; key: string; url: string; verdict: string; reason?: string; why: string }[]; read: { part: \"map\" | \"backlinks\" | \"candidate\"; key: string; url: string; fetchedAt?: string }[] }>;",
            obj(
                json!({"epic": {"type": "string", "description": "the Jira map's key or browse URL"},
                       "retry": {"type": "boolean", "description": "ask again for failed, refused and partial answers"}}),
                &["epic"],
            ),
        ),
        builtin(
            "wf.flow.preview",
            "wf",
            "Preview, changing nothing, a flow run over a lane (a graph node's track) or an epic: its open sub-issues (owner/name#N or a GitHub issue URL), or a Jira map's children (a Jira key or browse URL; returns a jiraMap preview). optIn lists the issues the run would label with flow.optIn.label; start lists those it launches at once, in queue order, up to free (the run's slots, default flow.maxTickets and at most maxActiveWork, capped by maxTicketsTotal minus the open board tickets it counts, epic watchers out, and by the free execution slots); wait lists the rest with why and on (the open blockers each waits on, or a free slot); skipped lists those left out, with reason: closed, external, running (has a ticket), cycle, skipped (on a launch card), inRun (another open run holds it), parentTicket, uncovered, unread, outside (the flow.optIn milestone filter) or epic (a lane run leaves an epic to its sub-issues; an epic run takes a nested epic's open sub-issues instead). In an epic run, parentTicket comes only from another epic's ticket. wf.flow.start plans with the same code. codeDep edges never hold an issue; fileConflict edges only with flow.serializeFileConflicts. Throws when the flow is off, the lane or epic is not in the graph, or the epic has more sub-issues than one GitHub read returns (100).",
            &format!(
                "wf.flow.preview(input: {RUN_ARGS}): Promise<{{ target: {RUN_TARGET}; slots: number; free: number; optIn: {RUN_ISSUE}[]; start: {RUN_ENTRY}[]; wait: {RUN_ENTRY}[]; skipped: {RUN_ENTRY}[] }} | {MAP_PREVIEW}>;"
            ),
            run_args(false),
        ),
        builtin(
            "wf.flow.start",
            "wf",
            "Start a flow run over a lane, a GitHub epic's sub-issues, or a Jira map's children: opt in the preview's optIn issues, store its start and wait issues as the run's members (surviving a restart), and run a flow pick at once. While active, the pick launches members as blockers close and slots free, even with flow.launch ask and no launch card; issues outside every run keep flow.launch. Launches count against maxTicketsTotal and wait for an execution slot under maxActiveWork; the run's watchers (open tickets on its epic, nested epic, or Jira map) hold neither until it is done or cancelled. An epic run records its nested epics in nested, holds them out of global picks while open, and keeps members queued while the epic or a nested epic has its own ticket. It tells each open board ticket on the epic or Jira map (its watcher) with an [inspan reply] when it starts, finishes or is cancelled (plus once per unresolved child decision on a Jira map), resolves the run card, and lists those tickets in watchers. Throws when flow.launch is off or nothing can run. A Jira map needs its preview's membership, throws once that changes, and keeps one run (reused: true).",
            &format!(
                "wf.flow.start(input: {RUN_ARGS} & {{ membership?: string; allowOpenPrs?: string[] }}): Promise<{{ run: {{ id: string; target: {RUN_TARGET} | {MAP_TARGET}; jira?: object[]; epicNode?: string; members: {RUN_ISSUE}[]; optedIn: string[]; nested?: {RUN_ISSUE}[]; slots: number; state: {RUN_STATE}; startedAt: string; updatedAt: string }}; preview: object; optIn: {{ issue: string; status: string; error: string | null }}[]; pick: object; watchers?: string[]; reused?: true }}>;"
            ),
            run_args(true),
        ),
        builtin(
            "wf.flow.runs",
            "wf",
            "The flow runs with their progress, oldest first: active and paused runs, the 10 latest finished GitHub and map runs each, and cancelled runs still holding issues (held). A member's status is running (has a ticket), ready (queued for a run slot), waiting (on a blocker), stalled (no open ticket, last ticket closed by a handoff or closed message, issue still in the flow), skipped (external, or skipped on a card) or done (no ticket, out of the flow). progress.blocked counts running members whose ticket holds an open blocker or gate card. A run is done once every member is done or skipped, so a stalled member holds it; an epic run also waits until each sub-issue that had a ticket at its start is closed on GitHub. A Jira map run lists map, not members: the map's board tickets as watchers, and its children planned from the map's last read against the current board. wf.flow() and GET /api/flow list the same runs.",
            &format!(
                "wf.flow.runs(): Promise<{{ id: string; target: {RUN_TARGET} | {MAP_TARGET}; slots: number; state: {RUN_STATE}; startedAt: string; updatedAt: string; progress: {{ total: number; running: number; blocked: number; ready: number; waiting: number; skipped: number; stalled: number; done: number }}; members: {RUN_ENTRY}[]; nested?: {RUN_ISSUE}[]; held?: string[]; map?: {{ url: string; title?: string; watchers: {RUN_TICKET}[]; children: {RUN_CHILD}[] }} }}[]>;"
            ),
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.flow.pause",
            "wf",
            "Pause an active flow run: it launches nothing until wf.flow.resume, and its members raise no launch cards meanwhile. Running tickets carry on. Throws when the run is not active.",
            "wf.flow.pause(input: { run: string }): Promise<{ run: object }>;",
            run_id(),
        ),
        builtin(
            "wf.flow.resume",
            "wf",
            "Resume a paused flow run and run a flow pick at once. Throws when the run is not paused.",
            "wf.flow.resume(input: { run: string }): Promise<{ run: object; pick: object }>;",
            run_id(),
        ),
        builtin(
            "wf.flow.cancel",
            "wf",
            "Cancel an active or paused flow run: it launches nothing more, and the issues the run opted in itself lose the flow.optIn.label again, except those with a running ticket (optOut lists each outcome). An issue whose label stays on (GitHub failed, or the issue closed or turned external) stays out of the picks, and cancelling again retries it. Running tickets carry on. The run's other issues go back to flow.launch. Throws when the run is done, or cancelled already with nothing left to retry.",
            "wf.flow.cancel(input: { run: string }): Promise<{ run: object; optOut?: { issue: string; status: string; error: string | null }[] }>;",
            run_id(),
        ),
        builtin(
            "wf.flow.retry",
            "wf",
            "Retry a Jira map run's child whose launch failed, whose ticket stalled, or that was dropped by hand: clears that state so the run plans it again, and runs a flow pick when the run is active. Throws when the run is not an open map run, the child is not an approved member, a ticket or launch holds it, or it has not failed, stalled, or been dropped.",
            "wf.flow.retry(input: { run: string; child: string }): Promise<{ run: object; child: string; pick?: object }>;",
            run_child(),
        ),
        builtin(
            "wf.flow.drop",
            "wf",
            "Drop a Jira map run's child whose launch failed or whose ticket stalled: marks it dropped from the run without changing Jira, holds children it blocks as blockerDropped, and runs a flow pick when the run is active so the run can finish if no open work remains. Throws when the run is not an open map run, the child is not an approved member, a ticket or launch holds it, or it has neither failed nor stalled.",
            "wf.flow.drop(input: { run: string; child: string }): Promise<{ run: object; child: string; pick?: object }>;",
            run_child(),
        ),
        builtin(
            "wf.merge",
            "wf",
            "Merge a GitHub pull request through the service's gh login, or a GitLab merge request on a host under forges through its glab login, only at the approved head commit (refused when the head differs). With a merge queue or GitLab merge trains, a mergeable PR is enqueued or joins the train, and one not yet mergeable is recorded and returns waiting. Without one, it merges directly with method, or the repo's default (on GitLab, the merge request's squash setting; squash is GitLab's only per-merge method). GitLab HTTP 405 returns waiting with a reason. If GitLab may have scheduled a merge, waiting with unconfirmed: true means check GitLab before retrying. Throws when gh or glab cannot reach the forge.",
            MERGE_SIGNATURE,
            obj(
                json!({"repo": {"type": "string", "description": "owner/name, <host>/<full path> for a GitLab host listed under forges, or a merge request URL"},
                       "pr": {"type": "integer", "description": "the PR number or merge request iid; optional with a merge request URL"},
                       "head": {"type": "string", "description": "the approved head commit, full 40-character SHA"},
                       "method": {"enum": ["merge", "squash", "rebase"]}}),
                &["repo", "head"],
            ),
        ),
        builtin(
            "wf.pr",
            "wf",
            &format!("A worker reports its PR. opened (with publishing, and checks \"none\" when no CI runs) checks the Publishing line and forge description against wf.openChild's format, returning rewrite when gaps exist. On GitHub repos routed through githubApp, opened and ready also verify the forge author is the configured App bot, returning refused (expectedAuthor, actualAuthor, reason) on mismatch before merge. updated records a new head and drops stale merge cards. ready checks PR state, checks, and delivery slot to open the merge card (waiting while checks run, failing on failed checks). None wakes the ticket; each logs a handled-for-you digest line. Unhandled cases go to the ticket (status ticket with why). Non-refused opened moves the worker link's GitHub issue to In review (issueStatus). An unlinked thread with an open wf.issue report may send opened or updated without publishing, returning status loose (ready is refused). {WATCH_GUIDANCE}"),
            &"wf.pr(input: { event: \"opened\" | \"updated\" | \"ready\"; repo: string; pr?: number; head: string; publishing?: string; checks?: \"pending\" | \"none\"; body?: string; issue?: string }): Promise<{ status: \"open\" | \"rewrite\" | \"recorded\" | \"gated\" | \"waiting\" | \"failing\" | \"refused\" | \"ticket\" | \"loose\" | \"superseded\"; pr?: string; issue?: string; watchGuidance?: string; handle?: string; message?: string; missing?: string[]; dropped?: string[]; card?: string; options?: string[]; head?: string; pending?: string; checks?: string; reason?: string; expectedAuthor?: string; actualAuthor?: string | null; why?: string; detail?: string; issueStatus?: ISSUE_STATUS }>;".replace("ISSUE_STATUS", ISSUE_STATUS),
            obj(
                json!({"event": {"enum": ["opened", "updated", "ready"]}, "repo": {"type": "string", "description": "owner/name, <host>/<full path> for a GitLab host listed under forges, or a merge request URL"},
                       "pr": {"type": "integer", "description": "the PR number or merge request iid; optional with a merge request URL"}, "head": {"type": "string", "description": "the PR's head commit SHA"},
                       "publishing": {"type": "string", "description": "opened: the Publishing line"},
                       "checks": {"enum": ["pending", "none"], "description": "opened: none in a repo that runs no CI on PRs"},
                       "body": {"type": "string", "description": "what changed, for the ticket's digest"},
                       "issue": {"type": "string", "description": "a thread with no inspan link: the reported issue this PR is for"}}),
                &["event", "repo", "head"],
            ),
        ),
        builtin(
            "wf.cards",
            "wf",
            "The board's open decision cards, oldest first: gates, blockers, reports and escalations from ticket threads, with reply options (the sender's, else parsed from the text) and the ticket's repo and project. all: include resolved cards, with resolved (local time) and resolution. context (a saved context's id or name) or projects (project ids, or old repo or title values) keeps only those projects' cards, matched as the board page matches them; an empty list keeps every card.",
            &format!(
                "wf.cards(input?: {{ all?: boolean; context?: string; projects?: string[] }}): Promise<{CARD}[]>;"
            ),
            obj(
                json!({"all": {"type": "boolean"}, "context": {"type": "string"}, "projects": {"type": "array", "items": {"type": "string"}}}),
                &[],
            ),
        ),
        builtin(
            "wf.answer",
            "wf",
            "Answer a board card for the user, as a board button does: sends the ticket an [inspan reply] 'The user says \"<text>\" about <id>: <card text>' and resolves the card. Text that is not one of the card's options, \"hold\", or a \"merge\" answer, and that ends with ? or opens with a question word (what, why, how, when, where, who, which, can, could, should, would, is, are, does, do, will, explain, clarify), is a question: the ticket gets 'The user asks about <id> ...' to answer with wf.cardReply, the card stays open marked asked, and the result carries asked: true. A card holds at most 20 questions; one more throws. On an epic or Jira map run card (one with run), \"start run\" starts the run as wf.flow.start({ epic, membership? }) does and returns { card, started } instead of the wake result.",
            &format!(
                "wf.answer(id: string, text: string): Promise<{WAKE_RESULT} | ({WAKE_RESULT} & {{ card: string; asked: true }}) | {{ card: string; started: object }}>;"
            ),
            obj(json!({"id": {"type": "string"}, "text": {"type": "string"}}), &["id", "text"]),
        ),
        builtin(
            "wf.feed",
            "wf",
            "The board's activity feed: the latest notes and events from ticket and worker threads, newest first, each with its ticket's repo and project. context (a saved context's id or name) or projects (project ids, or old repo or title values) keeps only the rows of those projects, matched as the board page matches them: up to limit matching rows from the latest 200.",
            "wf.feed(input?: { limit?: number; context?: string; projects?: string[] }): Promise<{ handle: string; at: string; iso: string; label: string; kind: string; head: string; ticket: string | null; repo: string | null; project: { id: string; title: string | null } | null }[]>;",
            obj(
                json!({"limit": {"type": "integer"}, "context": {"type": "string"}, "projects": {"type": "array", "items": {"type": "string"}}}),
                &[],
            ),
        ),
        builtin(
            "wf.waiting.add",
            "wf",
            "Add an item to your waiting list (decisions the user owes). Ids cycle a1..a9, b1..d9, skipping open ones.",
            "wf.waiting.add(input: { text: string; from?: string; link?: string }): Promise<{ id: string }>;",
            obj(json!({"text": {"type": "string"}, "from": {"type": "string"}, "link": {"type": "string"}}), &["text"]),
        ),
        builtin(
            "wf.waiting.resolve",
            "wf",
            "Resolve an open waiting-list item.",
            "wf.waiting.resolve(id: string, note?: string): Promise<{ id: string; text: string; resolved: true }>;",
            obj(json!({"id": {"type": "string"}, "note": {"type": "string"}}), &["id"]),
        ),
        builtin(
            "wf.waiting.list",
            "wf",
            "Your open waiting-list items, oldest first.",
            "wf.waiting.list(): Promise<{ id: string; text: string; from: string | null; link: string | null; at: string }[]>;",
            obj(json!({}), &[]),
        ),
    ]
}

const TYPESAFE_QUESTION: &str = r#"{ type: "noul"; instructions?: unknown; criteria?: { true?: unknown; false?: unknown } } | { type: "choice"; instructions?: unknown; criteria: Record<string, unknown> } | { type: "score"; instructions?: unknown; criteria: unknown[] } | { type: "box"; instructions?: unknown }"#;
const TYPESAFE_ANSWER: &str = r#"{ type: "noul"; noul: number } | { type: "choice"; choice: string; confidence: number; probabilities: Record<string, number> } | { type: "score"; score: number; confidence: number; legend: Record<string, unknown>; probabilities: Record<string, number> } | { type: "box"; box: { top: number; bottom: number; left: number; right: number }; confidence: number | null }"#;

pub fn typesafe_ask() -> Entry {
    let signature = format!(
        "typesafe.ask(input: {{ state: string | object | unknown[]; questions: Record<string, {TYPESAFE_QUESTION}>; model?: string; assets?: Record<string, {{ format: \"png\" | \"jpg\" | \"jpeg\"; data_base64: string }}>; images?: boolean; longContext?: boolean; timeoutMs?: number }}): Promise<{{ model: string; answers: Record<string, {TYPESAFE_ANSWER}>; usage: {{ input_tokens: number; output_tokens: number }} }}>;"
    );
    builtin(
        "typesafe.ask",
        "typesafe",
        "Ask TypeSafe's Jev model a bounded question set through the System One API and get one typed answer per question name, with no T3 thread. Listed only while the user has turned on both typesafe.enabled and typesafe.sandbox. The service sends the request with its own key to the configured TypeSafe host; the input carries content only, never a URL, header or key, and any other field is refused. The state and every question leave the machine, and each call is billed and counted in the usage record. A call ends within the shortest of timeoutMs, the run's timeout_ms and typesafe.timeoutSecs, retries included. images allows assets and box questions, longContext allows long-context requests; both are off unless set. A failure throws an Error named TypesafeError whose code is disabled, no_key, unauthorized, insufficient_credits, rate_limited (with retryAfterMs when TypeSafe sent one), overloaded, invalid, too_large, timeout, transport, status or bad_response.",
        &signature,
        obj(
            json!({"state": {"description": "the content to judge: a string, an object or an array"},
                   "questions": {"type": "object", "description": "question name to a noul, choice, score or box question", "additionalProperties": {"type": "object"}},
                   "model": {"type": "string", "description": "a TypeSafe model ID; default typesafe.model"},
                   "assets": {"type": "object", "description": "image name to { format, data_base64 }; needs images", "additionalProperties": {"type": "object"}},
                   "images": {"type": "boolean", "description": "allow assets and box questions"},
                   "longContext": {"type": "boolean", "description": "allow a long-context request"},
                   "timeoutMs": {"type": "integer", "minimum": 1, "description": "a shorter deadline for this call"}}),
            &["state", "questions"],
        ),
    )
}

const SKILLS: &str = "{ release: string; installed: string | null; present: boolean; current: boolean; fix: string | null; foreign: { tool: string; lock: string | null; commit: string | null; skills: string[]; matchesRelease: boolean; differingFiles: number } | null; missingSteps: { id: string; kind: \"auto\" | \"interview\"; since: string; slot?: string; fix: string }[]; configState: \"absent\" | \"legacy\" | \"recorded\" | \"problem\" | null; problem?: string; fixes: string[]; error?: string }";

const SLOT_SKILL: &str = "{ ref: string; status: \"ok\" | \"ambiguous\" | \"missing\"; name?: string; path?: string | null; where?: string; invoke?: \"skill\" | \"inline\"; others?: string[]; how?: string } | null";

const SLOT_MODEL: &str = "{ slot: string; source: string; spec: { model?: string; effort?: string; provider?: string; pool?: string } | null; note?: string | null; problem?: string; modelSelection: { instanceId: string; model: string; options?: { id: string; value: string }[] } | { pool: string; avoidFamily?: string; avoidFamilies?: string[]; avoidDriver?: string; avoidDrivers?: string[]; needs?: string[]; pick: string } | null; chain?: { spec: { model?: string; effort?: string; provider?: string; pool?: string }; note?: string | null; problem?: string; lacks?: string[] }[]; chosen?: number | null; skipped?: { index: number; spec: { model?: string; effort?: string; provider?: string; pool?: string }; reason: string }[]; reason?: string; warning?: string; caller?: { from: string; family: string | null; families?: string[]; driver: string | null; drivers?: string[] } | null; avoidFamily?: string; avoidFamilies?: string[]; avoidDriver?: string; avoidDrivers?: string[] }";

const PROFILE: &str =
    "{ name: string; source: \"argument\" | \"link\" | \"parent\" | \"route\"; matchedPaths?: string[] }";

const DELIVERY_STEP: &str = "{ id: string; kind: \"builtin\" | \"skill\" | \"manual\"; skill?: SlotSkill; prompt?: string; gate: \"always\" | \"chain\" | \"never\"; scope: \"pr\" | \"ticket\" | \"post-handoff\"; paths?: string[]; watch?: boolean }";

fn slot_result() -> String {
    "{ slot: string; source?: string; line: string; warnings: string[]; skill?: SlotSkill; note?: string; skills?: (SlotSkill)[]; renewals?: { match: string; skill: SlotSkill }[]; steps?: DeliveryStep[]; closeAfter?: \"pr\" | \"ticket\" | \"all\"; skipped?: { id: string; reason: string; paths?: string[] }[]; mode?: string; problem?: string; args?: string | null; model?: SlotModel | null; ticket?: SlotModel; worker?: SlotModel; reviewer?: SlotModel; profile?: Profile | null }"
        .replace("DeliveryStep", DELIVERY_STEP)
        .replace("Profile", PROFILE)
        .replace("SlotSkill", SLOT_SKILL)
        .replace("SlotModel", SLOT_MODEL)
}

fn role_result() -> String {
    "SlotModel & { role: string; description: string; side: \"worker\" | \"reviewer\"; tier: string | null; needs: string[]; seats: number; minFamilies: number; catalog: string; via: string; binding: object | object[] | null; info: string[]; needsProblem?: string; lacks?: string[]; line: string; warnings: string[]; profile: Profile | null }"
        .replace("Profile", PROFILE)
        .replace("SlotModel", SLOT_MODEL)
}

const CALL_SIGNATURE: &str = "call(name: string, input?: object): Promise<unknown>;";

fn display_name(ns: &str, tool: &str) -> String {
    if is_identifier(tool) { format!("{ns}.{tool}") } else { format!("{ns}[{}]", property_key(tool)) }
}

fn push_member(s: &mut String, signature: &str, display: &str, member: &str) {
    for line in signature.lines() {
        s.push_str("  ");
        match line.strip_prefix(display) {
            Some(rest) => {
                s.push_str(member);
                s.push_str(rest);
            }
            None => s.push_str(line),
        }
        s.push('\n');
    }
}

pub fn aliases(tools: &[&str]) -> Vec<(String, Option<String>)> {
    let exact: BTreeSet<&str> = tools.iter().copied().collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let sanitized: Vec<String> = tools.iter().map(|t| sanitize_identifier(t)).collect();
    for (t, a) in tools.iter().zip(&sanitized) {
        if a != t {
            *counts.entry(a.clone()).or_default() += 1;
        }
    }
    tools
        .iter()
        .zip(sanitized)
        .map(|(t, a)| {
            let free = a != *t && counts[&a] == 1 && !exact.contains(a.as_str()) && a != "call";
            (t.to_string(), free.then_some(a))
        })
        .collect()
}

impl Catalog {
    pub fn build(t3_tools: &[Value]) -> Catalog {
        Catalog::build_with(t3_tools, &[])
    }

    pub fn build_with(t3_tools: &[Value], upstreams: &[(String, Vec<ToolDef>)]) -> Catalog {
        let upstream_count: usize = upstreams.iter().map(|(_, t)| t.len()).sum();
        let mut entries = Vec::with_capacity(t3_tools.len() + upstream_count + 24);
        let mut t3_names = BTreeSet::new();
        for tool in t3_tools {
            let Some(name) = tool["name"].as_str() else { continue };
            let description = tool["description"].as_str().unwrap_or_default().to_string();
            let input = tool.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object"}));
            let display = format!("t3.{}", sanitize_identifier(name));
            let sig = signature(&display, &description, &input, tool.get("outputSchema"));
            t3_names.insert(name.to_string());
            entries.push(Entry {
                name: name.into(),
                kind: "t3",
                server: T3_NAMESPACE.into(),
                description,
                signature: sig,
                input_schema: input,
            });
        }
        let mut upstream_names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut namespaces = Vec::new();
        for (ns, tools) in upstreams {
            if ns == T3_NAMESPACE || upstream_names.contains_key(ns) {
                continue;
            }
            namespaces.push(ns.clone());
            let names = upstream_names.entry(ns.clone()).or_default();
            for tool in tools {
                if !names.insert(tool.name.clone()) {
                    continue;
                }
                let display = display_name(ns, &tool.name);
                let mut sig = signature(&display, &tool.description, &tool.input_schema, tool.output_schema.as_ref());
                if tool.name == "call" {
                    sig.insert_str(doc_block(&tool.description, "").len() + display.len() + 1, "\"call\", ");
                }
                entries.push(Entry {
                    name: qualified(ns, &tool.name),
                    kind: "mcp",
                    server: ns.clone(),
                    description: tool.description.clone(),
                    signature: sig,
                    input_schema: tool.input_schema.clone(),
                });
            }
        }
        entries.extend(builtins());
        let json = serde_json::to_string(&entries).expect("catalog serializes");
        Catalog { entries, t3_names, upstream_names, namespaces, json }
    }

    pub fn with_notes(mut self, notes: &[(String, String)]) -> Catalog {
        if notes.is_empty() {
            return self;
        }
        for (ns, note) in notes {
            let description = format!("{ns} needs a login: {note}");
            self.entries.push(Entry {
                name: ns.clone(),
                kind: "status",
                server: ns.clone(),
                signature: format!("// {description}"),
                description,
                input_schema: json!({"type": "object"}),
            });
        }
        self.json = serde_json::to_string(&self.entries).expect("catalog serializes");
        self
    }

    pub fn json_with(&self, extra: &[Entry]) -> String {
        let all: Vec<&Entry> = self.entries.iter().chain(extra).collect();
        serde_json::to_string(&all).expect("catalog serializes")
    }

    pub fn tools_of(&self, ns: &str) -> Vec<&str> {
        let prefix_len = ns.len() + 1;
        self.entries.iter().filter(|e| e.kind == "mcp" && e.server == ns).map(|e| &e.name[prefix_len..]).collect()
    }

    pub fn declarations(&self) -> String {
        let mut s = String::from("declare const t3: {\n");
        for e in self.entries.iter().filter(|e| e.kind == "t3") {
            for line in e.signature.lines() {
                s.push_str("  ");
                s.push_str(line.strip_prefix("t3.").unwrap_or(line));
                s.push('\n');
            }
        }
        s.push_str(&format!("  {CALL_SIGNATURE}\n}};\n"));
        for ns in &self.namespaces {
            s.push_str(&format!("declare const {ns}: {{\n"));
            for e in self.entries.iter().filter(|e| e.kind == "mcp" && e.server == *ns) {
                let tool = &e.name[ns.len() + 1..];
                if tool == "call" {
                    continue;
                }
                push_member(&mut s, &e.signature, &display_name(ns, tool), &property_key(tool));
            }
            s.push_str(&format!("  {CALL_SIGNATURE}\n}};\n"));
        }
        s.push_str(&format!("declare const tools: {{\n  {CALL_SIGNATURE}\n}};\n"));
        for e in self.entries.iter().filter(|e| !matches!(e.kind, "t3" | "mcp" | "status")) {
            s.push_str(&e.signature);
            s.push('\n');
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_result_parenthesizes_nullable_skill_array() {
        let sig = slot_result();
        assert!(!sig.contains("| null[]"), "{sig}");
        assert!(sig.contains(&format!("skills?: ({SLOT_SKILL})[]")), "{sig}");
    }
}
