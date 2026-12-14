use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};

use crate::types::{doc_block, is_identifier, property_key, sanitize_identifier, signature};
use crate::upstream::{T3_NAMESPACE, ToolDef, qualified};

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
const MERGE_SIGNATURE: &str = r#"wf.merge(input: { repo: string; pr?: number; head: string; method?: "merge" | "squash" | "rebase" }): Promise<{ repo: string; pr: number; head: string } & ({ status: "queued"; position: number | null; approval: string | null } | { status: "merged"; commit: string | null; method?: "merge" | "squash" | "rebase" } | { status: "waiting"; mergeState: string; approval: string; reason?: string } | { status: "refused"; reason: string })>;"#;
const CARD: &str = r#"{ id: string; kind: string; label: string | null; ticket: string | null; link: string | null; text: string; handle: string | null; options: string[]; at: string; atLocal: string; resolved?: string; resolution?: string | null; token: string; approval?: string; ask?: string; cause?: string; snoozedUntil?: string; readyWhen?: string; watch?: { cause: "busyStall" | "awaitingAnswer"; since: string }; repo: string | null; project: { id: string; title: string | null } | null; run?: { epic: string }; asked?: { id: string; text: string; at: string; atLocal: string; answer?: { text: string; by: string; at: string; atLocal: string } }[] }"#;

const NEW_ISSUE: &str = "{ id: string; url: string; repo: string; number: number; label: string; title: string | null; note: string | null; thread: string; threadLink: string | null; threadTitle: string | null; at: string; atLocal: string; dismissed: boolean; dismissedAt: string | null; dismissedAtLocal: string | null; restoredAt: string | null }";
const ISSUE_WIRING: &str = "{ ok: boolean; blockedBy: { ref: string; status: \"linked\" | \"alreadyLinked\" | \"error\"; error?: string }[]; parent: { ref: string; status: \"linked\" | \"alreadyLinked\" | \"error\"; error?: string } | null; labels: { name: string; status: \"added\" | \"createdAndAdded\" | \"alreadyApplied\" | \"error\"; error?: string }[]; errors: { op: string; target: string; message: string; permission: boolean }[] }";
const FILED_ISSUE: &str = "{ id: string | null; inputIndex: number; repo: string; number: number; label: string; url: string; title: string; body: string; parent: string | null; blockedBy: string[]; labels: string[]; reported: { added: boolean; reason?: \"reported\" | \"ticket\"; issue?: NEW_ISSUE; ticket?: { label: string; thread: string | null; link: string | null; done: boolean }; message?: string; error?: string } | null; wiring: ISSUE_WIRING | null; issueStatus?: ISSUE_STATUS }";
const ISSUE_STATUS: &str = "{ set: true; changed: boolean; issue: string; status: string; previous: string | null } | { set: false; issue: string; reason: \"noStatuses\" | \"unknownStatus\" | \"kept\" | \"closed\" | \"otherIssue\" | \"failed\"; message: string; status?: string | null; available?: string[]; permission?: boolean }";
const SKIPPED: &str = "{ instanceId: string; reason: string }";
const ISSUE_REF: &str = "{ repo: string; number: number; label: string; url: string; title: string | null }";
const FLOW_ISSUE: &str = "{ repo: string; number: number; label: string; url: string; title: string; priority: \"high\" | \"medium\" | \"low\" | null; milestone: { title: string; dueOn: string | null } | null; createdAt: string; parent: { repo: string; number: number; label: string; url: string; title: string | null } | null; unblockedBy: { repo: string; number: number; label: string; url: string; title: string | null }[] }";
const GRAPH_NODE: &str = "{ id: string; repo: string; number: number; label: string; url: string; title: string | null; state: \"open\" | \"closed\" | null; tracked: boolean; labels: string[]; priority: \"high\" | \"medium\" | \"low\" | null; milestone: { title: string; dueOn: string | null } | null; track: string; trackBy: \"label\" | \"epic\" | \"milestone\" | \"component\" | \"independent\"; parent: string | null; subIssues: string[]; moreSubIssues: boolean; blockedBy: string[]; moreBlockers: boolean; unlocks: string[]; flowList: \"queue\" | \"blocked\" | \"skipped\" | null; ready: boolean; external: boolean; ticket: { thread: string | null; link: string | null; status: string } | null; warnings: { kind: \"cycle\" | \"unresolved\" | \"blockedLabel\"; message: string; raw?: string }[]; optIn?: { on: boolean; inFlow: boolean; locked?: string } }";
const PR_STACK_BLOCK: &str = "{ repo: string; number: number; label: string; url: string; branch?: string; baseBranch?: string; pr?: number; basePr?: number; part?: string }";
const FILE_CONFLICT_BLOCK: &str = "{ repo: string; number: number; label: string; url: string; files: string[] }";
const GRAPH_EDGE: &str = "{ from: string; to: string; kind: \"blockedBy\" | \"parent\" | \"prStack\" | \"fileConflict\" | \"codeDep\"; source: \"github\" | \"body\" | \"git\" | \"code\"; branch?: string; baseBranch?: string; pr?: number; basePr?: number; part?: string; files?: string[]; modules?: string[]; symbols?: string[] }";
const RUN_TARGET: &str = "{ kind: \"lane\"; lane: string } | { kind: \"epic\"; epic: string }";
const RUN_ISSUE: &str =
    "{ id: string; repo: string; number: number; label: string; url: string; title: string; node?: string }";
const RUN_ENTRY: &str = "{ id: string; repo: string; number: number; label: string; url: string; title: string; node?: string; status: \"running\" | \"start\" | \"ready\" | \"waiting\" | \"stalled\" | \"skipped\" | \"done\"; reason?: \"closed\" | \"external\" | \"running\" | \"cycle\" | \"skipped\" | \"inRun\" | \"parentTicket\" | \"uncovered\" | \"unread\" | \"outside\" | \"epic\"; on?: string[]; why: string }";
const RUN_STATE: &str = "\"active\" | \"paused\" | \"cancelled\" | \"done\"";
const RUN_ARGS: &str = "{ lane?: string; epic?: string; slots?: number }";

const THEME_FILE: &str = "{ version: 1; name: string; appearance: \"light\" | \"dark\"; canvas: string; accent: string; colors?: Record<string, string>; variants?: { light?: { canvas?: string; accent?: string; colors?: Record<string, string> }; dark?: { canvas?: string; accent?: string; colors?: Record<string, string> } }; source?: { kind: string; label?: string; pack?: { extension: string; version: string; palette: string } } }";
const STORED_THEME: &str = "{ id: string; name: string; file: THEME_FILE; updatedAt: string; version: string; proposal?: { thread: string | null; basedOn: string | null; at: string } }";
const THEME_MODE: &str =
    "{ id: string; name: string; picked: boolean; file: THEME_FILE | null; palette: Record<string, string> }";

const FLOW_TICKET: &str =
    "{ label: string; repo: string; number: number; url: string; thread: string | null; link: string | null }";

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

fn run_args() -> Value {
    obj(
        json!({"lane": {"type": "string", "description": "a graph lane name (a node's track)"},
               "epic": {"type": "string", "description": "an epic, as owner/name#N or a GitHub issue URL"},
               "slots": {"type": "integer", "minimum": 1, "description": "the run's own slot count; default flow.maxTickets, at most maxActiveWork"}}),
        &[],
    )
}

fn run_id() -> Value {
    obj(json!({"run": {"type": "string", "description": "the run id, such as run-1"}}), &["run"])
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
            "Prepare a link to a child thread you are about to launch. It never refuses a child for lack of maxActiveWork execution slots; each open worker takes one. Paste the returned brief, verbatim, at the end of the child's launch brief; the child binds the link with wf.join, whose call in the brief carries any issue, parentIssue and part given here. pr stores the PR description format on the child's link, so wf.pr can check a worker's opened event without the ticket, and pr.method lets inspan merge the PR on the board's \"merge\" answer without the ticket. issue and parentIssue (a GitHub issue ref, GitLab issue URL, or Jira key/URL) name the issue the child works and the epic it belongs to, and part (n/N, such as \"1/4\") says which of the epic's PRs it is; wf.board() and the board return all three. profile names a work profile for the child: the join call carries it onto the child's link, so the child's wf.slot calls resolve through it (it is not checked against the config here; a name the config no longer has warns there and resolves the base slots).",
            "wf.openChild(input: { role: string; label: string; issue?: string; parentIssue?: string; part?: string; profile?: string; pr?: { format?: string; sections?: Record<string, string[]>; passes?: string[]; mergeOnly?: boolean; method?: \"merge\" | \"squash\" | \"rebase\" } }): Promise<{ brief: string; params: { down: number; miss: number; stall: number } }>;",
            obj(
                with_identity(json!({"role": {"type": "string"}, "label": {"type": "string"}, "pr": {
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
            "Send to your parent. note: stored, never wakes, reaches the parent as a digest line at its next wake. event/gate/blocker/report wake it per link policy (overseer links turn events into notes). gate also opens a gate (no nudges until cleared). handoff/closed close the link. wake overrides the policy. With parent \"board\": note/event go to the board's feed, gate/blocker/report become a decision card (delivery \"board\", card id, and the card's reply buttons as options), handoff/closed mark the ticket done. options (gate/blocker/report only) sets the card's buttons in place of parsing the body: each one line, 1-60 chars, unique ignoring case, at most 8; a bad entry fails the send. A blocker needs ask, the decision as one question of at most 300 chars with the choices named (pass its answers as options and the evidence as body, which may then be omitted), or an **ACTION NEEDED:** line in body; a blocker with neither fails. inspan stores and sends the blocker with ask as its opening **ACTION NEEDED:** line, so the board shows it as the card's ask, and a parent's bodyCap never cuts that line. ask applies only to blocker. cause (blocker only) is a short stable name for a shared failure, such as the failing check or test on main, 1-120 chars on one line: the board shows open blockers with the same cause, compared ignoring case and spacing, as one group whose cards link each other, each still answered on its own, and a thread parent gets it as the message's closing Cause: line. Causes group across repositories, so start a repository's failure with the repository and branch. A gate card with no buttons also returns a warning. readyAt (gate/blocker only) is an ISO 8601 time, rounded up to a whole second, that must be in the future: the card the ask makes on the board starts snoozed until then, out of Needs you and its count, with any gate the send opened left open and the watcher holding nudges and escalations about the link, and comes back on its own at that time; the result carries the card's snoozedUntil. readyWhen (needs readyAt, at most 500 characters) is the condition the asking thread checks itself, shown on the snoozed card; the board never runs it. Once it holds, ask again with the fresh numbers: a new gate from the same thread that reaches the board replaces its gate card, snoozed or not, so the new card shows at once unless it carries its own readyAt. A blocker is a card of its own: a new blocker never replaces an earlier one, so an ask to be re-asked is better sent as a gate. An ask that goes to a thread parent makes no card and is not held until readyAt: it follows the link's usual wake policy, with Ready at: and Ready when: lines after the body in the stored message (wf.show) and in the wake the send makes, if any. When a ticket's handoff/closed closes its link and its GitHub issue is closed, in a repository with planning statuses, the issue's Status moves to Done, or Not planned when GitHub closed it as not planned, returned as issueStatus; a failed move never fails the send. When that close finds the GitHub issue still open, in any repository, inspan never closes it: it opens a board report card for the ticket naming the issue, answered \"closed it\" (checks the issue is closed, then resolves the card and settles the Status) or \"launch again\" (launches a new ticket for the issue; any other reply launches it with the reply as what remains), and returns openIssue with the issue and card id.",
            &format!(
                "wf.send(input: {{ kind: \"note\" | \"event\" | \"gate\" | \"blocker\" | \"report\" | \"handoff\" | \"closed\"; body: string; cause?: never; gate?: string; wake?: boolean; options?: string[]; readyAt?: string; readyWhen?: string }} | {{ kind: \"blocker\"; ask: string; body?: string; cause?: string; wake?: boolean; options?: string[]; readyAt?: string; readyWhen?: string }} | {{ kind: \"blocker\"; body: string; cause?: string; wake?: boolean; options?: string[]; readyAt?: string; readyWhen?: string }}): Promise<{WAKE_RESULT} & {{ issueStatus?: {ISSUE_STATUS}; openIssue?: {{ issue: string; card: string }} }}>;"
            ),
            {
                let mut schema = obj(
                    json!({"kind": {"enum": kinds}, "body": {"type": "string"}, "ask": {"type": "string", "maxLength": 300}, "cause": {"type": "string", "maxLength": 120},
                        "gate": {"type": "string"}, "wake": {"type": "boolean"},
                        "options": {"type": "array", "items": {"type": "string"}, "maxItems": 8},
                        "readyAt": {"type": "string"}, "readyWhen": {"type": "string", "maxLength": 500}}),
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
            "Send to one of your children (by label or thread id). A closed link needs reopen: true. Give to, ask, or both. With ask and no to, the reply goes to the worker that card relays now, even after a pool move. ask names a question the user asked on a board card that child sent past you (the ask id from \"The user asks about <id>\"): the reply carries the user's decision on that card, so once the reply is sent (or queued for the child's turn end) inspan resolves the card and returns its id as settled. An ask on no open card from that child under you throws before anything is sent.",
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
            "Answer the user's question on an open board card. When the user asks about a card on the board (an [inspan reply] that opens \"The user asks about <id>\" and names an ask id), the card stays open, marked asked, and this call attaches your answer to that question, so the user reads it on the card and then picks an answer there. It never resolves the card or moves its gate: the card resolves when the user picks an answer, when a ticket sends the worker the card relays its answer with wf.reply({ ask, body }), when the gate is cleared or superseded, or when the ticket hands off. Only the card's ticket, or the worker it relays, can answer on it. A second call replaces the answer to the same question. Throws when the card is not open or has no question with that ask id.",
            "wf.cardReply(input: { card: string; ask: string; body: string }): Promise<{ card: string; question: string; answered: true }>;",
            obj(json!({"card": {"type": "string"}, "ask": {"type": "string"}, "body": {"type": "string"}}), &["card", "ask", "body"]),
        ),
        builtin(
            "wf.reviveCard",
            "wf",
            "Put a card the user answered back on the board, with your answer to it. When an [inspan reply] that opens \"The user says <text> about <id>\" is really a question that needs a follow-up before the gate can move, call this in place of answering only in your thread: the card returns to Needs you with the same text and options, the user's text as an asked question with your answer under it (as wf.cardReply shows one), and the earlier resolution reads revived: <text> in place of answered: <text>. The revived card keeps its id unless another open card holds it now; the result names the id it has. It resolves as any card does, such as answered: <option> when the user picks one. Only the card's ticket, or the worker it relays, can revive it, and only within 24 hours of the answer. Card ids are reused, so when two answered cards with that id are yours within the window, pass msg, the handle in the [inspan reply]'s header (msg=m42). Throws for a card that is not yours, was resolved over 24 hours ago, belongs to a gate that was cleared, reopened or superseded by a newer gate, or to a thread that handed off, or was not answered by a reply sent to you (dismissed, settled, superseded, merged, or already revived).",
            "wf.reviveCard(card: string, input: { answer: string; msg?: string }): Promise<{ card: string; revived: string; question: string; options: string[] }>;",
            obj(json!({"card": {"type": "string"}, "answer": {"type": "string"}, "msg": {"type": "string"}}), &["card", "answer"]),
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
            "Launch an inspan-ticket thread for a GitHub, GitLab, or Jira issue that reports to the Inspan board (the root overseer). When project (id or title) is given it selects the T3 project directly; otherwise GitHub and GitLab refs match the T3 project whose workspace origin remote has that host and repo path, and Jira keys or unmatched GitLab/Jira hosts fall back to the user config's trackers mappings. The model resolves through the models.ticket slot for the issue's project in this order: launch arguments (model/effort), the repo's .inspan.json (or its legacy .t3-workflow.json) and AGENTS.md, the user workflow.json's models.ticket, legacy board.* ticket keys, and the built-in default. A pool value picks through that pool (as wf.pick does) and adds pool and reason to the result. The result always carries instanceId, model, effort and modelSource. An unmapped ref, an invalid or unavailable model/instance/effort/pool, or a failed launch throws and leaves an error card on the board, never falling back to the built-in default. profile names a work profile from the project's resolved slots: models.ticket resolves through it (model and effort arguments still win; modelSource is \"profile <name>\" when the profile sets models.ticket), the ticket's link stores it so the ticket's and its workers' wf.slot calls resolve through it, and an unknown profile throws and leaves an error card, listing the profiles. The ticket's link stores the canonical issue slug (GitHub <owner>/<repo>#<n>, GitLab <host>/<group/...>/<project>#<n>, or Jira KEY-N or <host>/KEY-N), with the optional parentIssue and part. The ticket is labeled <repo>#<n> for GitHub/GitLab or KEY-N for Jira (falling back to the slug if that label is already open), and an issue that already has a ticket or a pending launch throws. Every launch counts against the global cap, maxTicketsTotal (default 8): when the board already has that many open tickets, whatever launched them, the launch throws and leaves an error card, and nothing at run time raises the cap. The execution cap, maxActiveWork, gates only the flow, never this launch. A GitHub epic, an issue with open sub-issues, launches its ticket as the epic's watcher in place of a serial split, whenever the flow is on and flow.launch is not off (the same path serves a flow pick or a launch card for it): with no open run over the epic, the result carries epicRun: { card, preview }, the flow run preview wf.flow.preview({ epic }) returns, and once the ticket joins the board holds a gate card (run: { epic }) with the answers \"start run\", which starts the run as wf.flow.start does, and \"split serially\", which goes to the ticket; card is null until the ticket joins. With a run already open over it, epicRun is { run: <id> }. An epic whose preview lists nothing to start or wait on launches as a plain ticket. On a GitHub issue in a repository with planning statuses it also moves the issue's Status to In progress and returns that as issueStatus; a failed move never fails the launch.",
            &"wf.launchTicket(input: { issue: string; parentIssue?: string; part?: string; project?: string; title?: string; model?: string; effort?: string; profile?: string }): Promise<{ ok: true; label: string; thread: string; link: string | null; projectId: string; title: string; instanceId: string; model: string; effort: string | null; modelSource: \"argument\" | \".inspan.json\" | \".t3-workflow.json\" | \"AGENTS.md\" | \"user\" | \"board\" | \"default\" | `profile ${string}`; pool?: string; reason?: string; epicRun?: { card: string | null; preview: object } | { run: string }; issueStatus?: ISSUE_STATUS }>;".replace("ISSUE_STATUS", ISSUE_STATUS),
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
            "Launch a thread in a T3 project (id or title) to carry out a request, on the models.ticket slot resolved for that project exactly as wf.launchTicket resolves it (pools included). The brief is the request word for word plus a board link, so the thread joins the board as a ticket labeled \"<project title>: <title>\" (title defaults to the request's first words), with \" (2)\", \" (3)\" and so on added when that label is already on the board. When the caller is the scratch thread of a board question (Ask), that question records dispatched: { thread, link, projectId, project, label }. An unknown project throws and launches nothing; an unavailable model, a board already at the maxTicketsTotal cap of open tickets, or a failed launch throws and leaves an error card. profile works as on wf.launchTicket.",
            "wf.dispatch(input: { project: string; request: string; title?: string; profile?: string }): Promise<{ ok: true; label: string; thread: string; link: string | null; projectId: string; title: string; instanceId: string; model: string; effort: string | null; modelSource: \"argument\" | \".inspan.json\" | \".t3-workflow.json\" | \"AGENTS.md\" | \"user\" | \"board\" | \"default\" | `profile ${string}`; pool?: string; reason?: string }>;",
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
            "Report a GitHub issue this thread just filed, so it shows on the board's new-issues list with a link back to this thread and when it was filed. Needs no parent link. Reporting an issue already on the list, dismissed or not, or one that already has a board ticket, adds nothing: added is false, reason says which, and message says so. When blockedBy, parent, track or priority is given and sync is not false (sync defaults to true when any of those is passed), also wires native GitHub blocked-by links (addBlockedBy), sub-issue parent link (addSubIssue), and track:/priority: labels idempotently (creating missing labels as needed). Already-linked relationships and already-applied labels succeed; GitHub and permission errors are reported in wiring.errors rather than discarded. From the list the user launches a ticket for it (the same path as wf.launchTicket) or dismisses it. On a repository with planning statuses, a newly reported issue with no Status (or Backlog) is set to Backlog unless sync is false, returned as issueStatus; it never fails the call.",
            &format!(
                "wf.issue(input: {{ url: string; title?: string; note?: string; blockedBy?: string[]; parent?: string; track?: string; priority?: \"high\" | \"medium\" | \"low\"; sync?: boolean }}): Promise<{{ added: boolean; reason?: \"reported\" | \"ticket\"; message: string; issue?: {NEW_ISSUE}; ticket?: {{ label: string; thread: string | null; link: string | null; done: boolean }}; wiring?: {ISSUE_WIRING}; issueStatus?: {ISSUE_STATUS} }}>;"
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
            "Set a GitHub issue's native Status (its planning status, such as Backlog, Todo, In progress, In review, Done, Not planned) by name, matched case-insensitively against the repository's planningStatuses, through the setIssueStatus mutation. Needs no caller thread or link. Never throws on GitHub's side: a repository with no planning statuses, a status name the repository lacks, or a failed read or write comes back as set: false with a reason (noStatuses, unknownStatus, failed) and a message, so a caller never blocks on it. An issue already at that status is not written again (changed: false). Only a malformed issue ref or an empty status throws.",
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
            "Create a batch of GitHub issues forming a dependency DAG in one call. Items may carry symbolic local ids (for example \"P0\", \"P1\") referenced by other items' blockedBy and parent fields alongside external GitHub issue refs (#N, owner/repo#N, or URL). Validates every item, topologically sorts the batch across both parent and blockedBy edges, and rejects cycles or invalid references before making any GitHub write. Creates issues in topological order so real #N numbers are known, writes the canonical ## Flow block (Parent, Blocked by, Track, Priority, Touches) with resolved #N (or owner/repo#N across repos) into each issue body, wires native GitHub addBlockedBy, addSubIssue, and labels (track:, priority:, queue opt-in label from flow.optIn.label when queue is true, plus custom labels) when sync is not false, and reports created issues to the board's new-issues list when called from a thread (unless report is false). Permission or wiring errors are reported in each item's wiring and top-level errors without being swallowed. On a repository with planning statuses, each created issue is set to Backlog, or Todo when queue is true, unless sync is false, returned as the item's issueStatus.",
            &format!(
                "wf.fileIssues(input: {{ repo?: string; parent?: string; track?: string; priority?: \"high\" | \"medium\" | \"low\"; labels?: string[]; queue?: boolean; report?: boolean; sync?: boolean; issues: {{ id?: string; repo?: string; title: string; body?: string; blockedBy?: string[]; parent?: string; track?: string; priority?: \"high\" | \"medium\" | \"low\"; touches?: string[]; labels?: string[]; queue?: boolean; note?: string }}[] }}): Promise<{{ ok: boolean; order: string[]; issues: ({})[]; byId: Record<string, {{ repo: string; number: number; label: string; url: string }}>; errors: {{ issue: string; op: string; target: string; message: string; permission: boolean }}[] }}>;",
                FILED_ISSUE.replace("NEW_ISSUE", NEW_ISSUE).replace("ISSUE_WIRING", ISSUE_WIRING).replace("ISSUE_STATUS", ISSUE_STATUS)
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
            "Pick a provider instance from a configured pool for one launch. The result and its reason name the driver, model and effort chosen: the pool's model and effort, or in a mixed pool the chosen member's own. Skips members T3 reports disabled or constrained, members that do not list their model or offer their effort, and members marked limited; a member with a reserve is a last resort, picked only when every other member is out. Under strategy cheapest, the lowest-cost members that can run take every launch, by weight among themselves. avoidDriver skips every member whose driver is that driver (such as codex or claudeAgent), each listed in skipped with the reason \"same driver as caller\", so a reviewer picked from a mixed pool runs on another provider than the worker. avoidFamily skips every member whose model is of that model family (claude, gpt, gemini and so on; a model id names its own family), whatever its driver, each listed in skipped with the reason \"same family as caller\"; with both, a member whose family its model id shows is judged by family alone, so avoidDriver then skips only members of that driver whose family is unknown. avoidFamilies and avoidDrivers take a set, such as every family the work under review was built on; each adds to its singular form. Pass modelSelection to t3_thread_launch, then report the launched thread with wf.picked. Throws, naming the pool, when no member can run or, in a pool that is not mixed, a member is not an instance of the pool's driver; nothing is launched.",
            &format!(
                "wf.pick(input: {{ pool: string; avoidDriver?: string; avoidFamily?: string; avoidDrivers?: string[]; avoidFamilies?: string[] }}): Promise<{{ pool: string; pick: number; instanceId: string; driver: string; model: string; effort: string | null; options: {{ id: string; value: string }}[]; reason: string; skipped: {SKIPPED}[]; modelSelection: {{ instanceId: string; model: string; options?: {{ id: string; value: string }}[] }} }}>;"
            ),
            obj(
                json!({"pool": {"type": "string"},
                       "avoidDriver": {"type": "string", "description": "skip members of this driver, such as the caller's"},
                       "avoidFamily": {"type": "string", "description": "skip members of this model family, such as the caller's"},
                       "avoidDrivers": {"type": "array", "items": {"type": "string"}, "description": "skip members of any of these drivers"},
                       "avoidFamilies": {"type": "array", "items": {"type": "string"}, "description": "skip members of any of these model families, such as every family the work under review was built on"}}),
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
            "wf.pools",
            "wf",
            "Each configured pool with its members: driver, model and effort, weight, reserve (the member's own, else its instance's default from instances.<id>.reserve, else 0) and reserveInherited (true when the member sets none), cost, state (ready, limited, disabled, constrained, missing-model, missing-effort, or unknown when T3 did not answer), why, the limit's reset time (ISO and local), running threads, and pick count and last pick. A mixed pool has no pool-level driver, model or effort (null), and in a mixed pool a member's driver is null when T3 did not answer. error names a member that is not an instance of the pool's driver, or says T3 did not answer. warnings flags a member that is the only one able to run the pool's model, or in a mixed pool the only one of its driver able to run its model, and suggests a reserve on it when it has none.",
            "wf.pools(): Promise<{ pool: string; mixed: boolean; driver: string | null; model: string | null; effort: string | null; strategy: \"weighted\" | \"priority\" | \"cheapest\" | \"headroom\"; moveOnLimit: \"ask\" | \"auto\" | \"never\"; error: string | null; warnings: string[]; members: { instanceId: string; driver: string | null; model: string; effort: string | null; weight: number; reserve: number; reserveInherited: boolean; cost: number; state: string; reason: string | null; limitedUntil: string | null; limitedUntilLocal: string | null; limitReason: string | null; usageLeft: number | null; usageResetsAt: string | null; usageResetsAtLocal: string | null; running: number | null; picks: number; lastPick: string | null; lastPickLocal: string | null }[] }[]>;",
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.usageStats",
            "wf",
            "How board ticket launches are routed now and over a recent window. It reads the ticket launch selection the board resolves (models.ticket in the user config, else legacy board.pool or board ticket keys, else the default). With a pool (mode pool), each member carries its state as wf.pools reports it, status (ready, reserve when a usage reading is at or below its reserve, unread when it has a reserve but no usage reading, so the reserve keeps it for last-resort picks, limited, disabled when it cannot run, or unknown when T3 did not answer, and its reason says why a reserve or unread member is held), why, the limit's reset time, running threads, its picks in the window, share (its fraction of every pick in the window, former members' included, or of the configured weight when the window has none, as shareBasis says), weightShare, reasons (its picks by kind: weighted, priority, cheapest, last-resort or moved) and skips (the window's picks that passed it over, by kind: limited, reserve, unread, disabled, constrained, missing-model, missing-effort or other). reasons counts every pick in the window by kind, series splits the window into 24 buckets of pick counts per member, recent lists the latest 20 picks, and former counts picks of instances no longer in the pool. Without a pool (mode single), members holds the one instance, model and effort launches use, with share 1 and no pick history, plus reserve (the instance's default reserve) and usageLeft, usageResetsAt and usageResetsAtLocal (null when unknown); when the instance is ready, its reserve is above 0 and usageLeft is at or below it, status is reserve and reason says so (such as \"inside its 10% reserve with 6% left\"), a warning only, since launches still go to that instance. running lists the active threads (preparing, queued, starting or running, counted as wf.pools counts them) of every provider instance, or is null with runningError when T3 did not answer. window is \"all\" or a count of m, h or d (default 24h); since is null for all. The picks history keeps the latest 2000 picks. tokens totals the input and output tokens of the runs that ended in the window, with byInstance and byProvider (by driver), each member carries its own tokens, and tokenSeries splits them into the same buckets as series; all are null while no token source reports counts, which is always the case against T3 today.",
            "wf.usageStats(input?: { window?: string }): Promise<{ window: string; since: string | null; sinceLocal: string | null; at: string; mode: \"pool\" | \"single\"; source: string; pool: string | null; strategy: \"weighted\" | \"priority\" | \"cheapest\" | \"headroom\" | null; error: string | null; warnings: string[]; picks: number; shareBasis: \"picks\" | \"weight\" | \"single\"; members: { instanceId: string | null; driver: string | null; model: string | null; effort: string | null; weight?: number; reserve?: number | null; reserveInherited?: boolean; cost?: number; state: string; status: \"ready\" | \"reserve\" | \"unread\" | \"limited\" | \"disabled\" | \"unknown\"; reason: string | null; limitedUntil: string | null; limitedUntilLocal: string | null; limitReason: string | null; usageLeft?: number | null; usageResetsAt?: string | null; usageResetsAtLocal?: string | null; running: number | null; picks: number; lastPick?: string | null; lastPickLocal?: string | null; share: number | null; weightShare?: number | null; reasons?: Record<string, number>; skips?: Record<string, number>; tokens: { input: number; output: number; runs: number } | null }[]; reasons: Record<string, number>; series: { start: string; bucketMinutes: number; buckets: { start: string; counts: Record<string, number> }[] } | null; tokens: { input: number; output: number; runs: number; byInstance: Record<string, { input: number; output: number; runs: number }>; byProvider: Record<string, { input: number; output: number; runs: number }> } | null; tokenSeries: { start: string; bucketMinutes: number; buckets: { start: string; input: Record<string, number>; output: Record<string, number> }[] } | null; recent: { at: string; atLocal: string; instanceId: string; kind: string; reason: string; thread: string | null }[]; former: { instanceId: string; picks: number }[]; running: { instanceId: string; threads: number }[] | null; runningError: string | null }>;",
            obj(json!({"window": {"type": "string"}}), &[]),
        ),
        builtin(
            "wf.status",
            "wf",
            "The service's own state, as the board header shows it: version, T3 connection, watcher, the release check, and skills, which compares the installed Inspan workflow skills and recorded setup steps against this release. skills.current is false when the skills are behind, edited, missing, installed by npx skills, or an automatic setup step is missing; present is false when no skills are installed at all; fixes lists the commands to run, in order. Reads the skills fresh on each call.",
            &format!(
                "wf.status(): Promise<{{ version: string; t3: {{ connected: boolean; lastError: string | null }}; tokenExpiresAt: string | null; tokenExpiresIso: string | null; watcher: {{ lastPass: string | null; lastPassAt: string | null; alive: boolean }}; openLinks: \"desktop\" | \"tab\"; update: {{ current: string; latest: string; available: boolean; notes: string; command: string }} | null; skills: {SKILLS} }}>;"
            ),
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.theme.read",
            "wf",
            "Read the board's color theme so you can write a theme file for wf.theme.propose. active.light and active.dark name the theme each mode paints (picked: false means no pick, so each skin keeps its own colors and the entry describes the skin board.layout names), with its theme file (null for Dispatch and Workspace, which have none) and every role's resolved color in palette. builtins and themes are the library; a theme with proposal is a draft an agent proposed that the user has not picked, edited or deleted. execute cuts results over 24,000 characters, so return only the fields you need. roles lists the role names colors and variants.<mode>.colors may set; derived roles are computed and cannot be set. bands gives each signal family's hue band and roles, contrast every pair the check measures with its min ratio, and rules the checks a proposal must pass.",
            &format!(
                "wf.theme.read(): Promise<{{ version: 1; defaultTheme: string; maxThemes: number; pick: {{ light: string | null; dark: string | null }} | null; active: {{ light: {THEME_MODE}; dark: {THEME_MODE} }}; builtins: {{ id: string; name: string; exact: boolean; file: {THEME_FILE} | null }}[]; themes: {STORED_THEME}[]; roles: string[]; derived: string[]; opaque: string[]; sourceKinds: string[]; chromaFloor: number; bands: {{ family: string; band: string; from: number; to: number; roles: string[]; saturated: string[] }}[]; interruptHolders: string[]; contrast: {{ pair: string; fg: string; bg: string; min: number; under: string[] }}[]; rules: string[] }}>;"
            )
            .replace("THEME_FILE", THEME_FILE),
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.theme.propose",
            "wf",
            "Propose a theme to the user. theme is a whole theme file ({ version: 1, name, appearance, canvas, accent, colors?, variants?, source? }); basedOn optionally names the theme it changes. The service checks it as the board checks a saved theme. A passing file is saved to the library as a new draft under an id made from its name (never over an existing theme), marked with proposal: { thread, basedOn, at } (thread is null over 200 characters), with source { kind: \"ai\" } when it has none. A proposal never changes the board's active theme: the user applies a draft by picking it on the board. A failing file is saved nowhere and comes back as status \"refused\" with every problem (path, message) and refusal (mode, role, pair, ratio, min), so you can fix the file and propose again. Throws when basedOn names no theme or the library is full.",
            &format!(
                "wf.theme.propose(input: {{ theme: {THEME_FILE}; basedOn?: string }}): Promise<{{ status: \"proposed\"; theme: {STORED_THEME}; active: {{ light: string | null; dark: string | null }}; rev: string | null }} | {{ status: \"refused\"; error: string; problems: {{ path: string; message: string }}[]; refusals: {{ mode: \"light\" | \"dark\"; role: string; pair?: string; ratio?: number; min?: number; message: string }}[] }}>;"
            )
            .replace("THEME_FILE", THEME_FILE),
            obj(json!({"theme": {"type": "object"}, "basedOn": {"type": "string"}}), &["theme"]),
        ),
        builtin(
            "wf.slot",
            "wf",
            "One Inspan workflow slot, looked up by the step that uses it: review before opening a PR, passes when publishing, delivery for delivery stages and gates, models when launching. The service resolves it for your thread's T3 instance and project, the way your own session would see it: defaults, the user workflow.json, the repo's AGENTS.md Agent workflow block, the repo's .inspan.json (or its legacy .t3-workflow.json), and the skills your agent's config folder has installed and enabled. Each skill carries how to run it (the Skill tool, or the inline SKILL.md to read) or why it is skipped. For delivery, files filters steps with paths globs against changed repo-relative file paths and reports unmatched steps in skipped. review, passes and models resolve through a work profile, an overlay from the config's profiles: the profile argument names one (an unknown name throws, listing the profiles), else the first route whose paths globs match one of files picks it, else the base slots apply; with no profile argument, the profile on this thread's link applies, else the one on its parent's link, before any route; a linked name the config no longer has warns and resolves the base slots. profile in the result says which one applied, from \"argument\", \"link\", \"parent\" or \"route\" (with matchedPaths), or is null. review also carries args, the review skill's arguments (null when unset), and model, the models.reviewer slot with its modelSelection (null when unset, so the review skill uses its own default); when that is a mixed pool with members of another driver than the caller's, its modelSelection adds avoidDriver, the caller's driver, to pass to wf.pick. When models.reviewer is a single pool with a member unlike the caller, its modelSelection instead adds avoidFamily and avoidDriver, the caller's (no hint when the call names instance, unless it passes avoidFamilies or avoidDrivers). When models.reviewer is a list, the reviewer is the first entry that can run whose model family (else driver) differs from the caller thread's, or models.worker's without a caller; it adds chain, chosen, skipped (each with its reason), reason, caller, and warning when every entry that can run is like the caller, in which case it takes the first of them; when none can run, chosen is null, modelSelection is null and problem names each entry's reason; a chosen pool's modelSelection adds avoidFamily and avoidDriver to pass to wf.pick, or avoidFamilies and avoidDrivers when the set has more than one. avoidFamilies and avoidDrivers (review and models only) replace the caller's family and driver with a set, such as every family the work under review was built on; caller.from is then \"the avoid set\", and a lone pool reviewer's modelSelection carries the set too. A lone reviewer, not a list, that is like the caller or the avoid set is still taken, with warning saying the review is not independent, and reports caller when given a set. With a set, a list entry whose family and driver cannot be told apart from it (a model, or a pool with no member known to be unlike it) is skipped for one known to be unlike it, and taken with a warning only when none can run, as is a lone model or pool like that; with no reviewer model set, warnings says the review skill's default goes unchecked; an explicit empty set avoids nothing. models carries ticket, worker and reviewer. line is the one-line summary; warnings names config problems and a connection that reported no config folder. repo overrides the project's workspace root, for example with your worktree.",
            &format!(
                "wf.slot(name: \"review\" | \"passes\" | \"delivery\" | \"models\" | \"credentials\", input?: {{ repo?: string; instance?: string; skills?: string[]; files?: string[]; profile?: string; avoidFamilies?: string[]; avoidDrivers?: string[] }}): Promise<{}>;",
                slot_result()
            ),
            obj(
                json!({"name": {"enum": ["review", "passes", "delivery", "models", "credentials"]}, "repo": {"type": "string"},
                       "instance": {"type": "string"}, "skills": {"type": "array", "items": {"type": "string"}},
                       "files": {"type": "array", "items": {"type": "string"}}, "profile": {"type": "string"},
                       "avoidFamilies": {"type": "array", "items": {"type": "string"}},
                       "avoidDrivers": {"type": "array", "items": {"type": "string"}}}),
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
            "Any skill, looked up by name the way the slots resolve their skills: the session-listed skills you pass in skills, then ~/.claude/skills, ~/.agents/skills, the project's .claude/skills, ~/.codex/skills, the Gemini config skills, the enabled Claude plugins and the Codex plugin cache, as your thread's T3 instance and project see them. Unreadable SKILL.md files are left out, as the slots leave them out. A namespaced name (plugin:skill) matches only that plugin's skill. status is ok, ambiguous (others lists the other matches; the first found is returned) or missing (others lists same-named skills under another namespace). invoke is skill, or inline with a readable path when the caller's harness has no Skill tool (Antigravity) or the skill sits in the Gemini folder or turns off model invocation; a session-listed skill not found on disk has a null path and stays skill, and for a caller with no Skill tool its how is a skip; how says which: Skill tool, inline: read <path> and apply it, or skip with the reason. Throws, to retry, when T3 cannot say which provider instance and driver your thread runs on; a call with no caller thread resolves as a Skill-tool harness. repo overrides the project's workspace root, for example with your worktree.",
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
            "Every Inspan workflow slot at once, as setup and the board need them, in the shape `inspan slots --json` prints. A role looks up the one slot its step needs with wf.slot instead. profile, or a route matching files, overlays that work profile on review, passes and models, as wf.slot does, and profile names the one that applied. profiles lists every configured profile with what it sets and the review, passes and models it resolves to; routes lists the path routes in match order (the repo's .inspan.json first, then the user workflow.json).",
            &format!(
                "wf.slots(input?: {{ repo?: string; instance?: string; skills?: string[]; files?: string[]; profile?: string }}): Promise<{{ repo: string; config: string | null; repoConfig?: string | null; review: object; passes: object; credentials: object; delivery: object; models: {{ ticket: object; worker: object; reviewer: object }}; profile: {PROFILE} | null; profiles: {{ name: string; source: string; sets: string[]; summary: string; review: object; passes: object; models: {{ ticket: object; worker: object; reviewer: object }} }}[]; routes: {{ paths: string[]; profile: string; source: string }}[]; problems: string[]; warnings: string[]; context: {{ instance: string | null; driver: string | null; claudeDir: string; codexHome: string; folderFrom: \"reported\" | \"recorded\" | \"default\"; config: string }} }}>;"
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
            "The project flow's ready queue and dependency graph, read live from GitHub across the covered repositories (explicit flow.repos, or discovered from active T3 projects' GitHub remotes with optional flow.includeRepos and flow.excludeRepos overrides). When flow launch settings (flow.maxTickets) are configured, queue lists each covered repo's open issues matching the optional flow.optIn filter (label and/or milestone) that have no open blocker (native GitHub blocked-by links, parsed issue-body dependencies from ## Flow blocks and prose directives such as Depends on, Blocked by and After, or hard prStack dependencies from stacked open PRs, local worktree branch ancestry, or active inspan-ticket part: n/N chains), have no unresolved blocker reference, are not labelled \"blocked\" or \"blocked: external\", have no open board ticket, are not sub-issues of an issue with an open board ticket, and (when flow.serializeFileConflicts is true) do not overlap files with an actively running ticket, in launch order: priority label (priority: high, medium, low, then none), then milestone due date (none last), then oldest. blocked lists the matching issues held by an open blocker, a prStack edge (in prStack), a serialized file conflict against a running ticket (in fileConflicts), an unresolved blocker reference, a plain \"blocked\" label, or \"blocked: external\", each with its open blockers. skipped lists the ready issues someone skipped on a launch card; each stays out of queue until its labels or blockers change. running is the open board tickets for issues in covered repos, leaving out a ticket whose issue is closed; active is the flow tickets counted against maxTickets (the running tickets that are not paused, plus unpaused open tickets the flow cannot tie to a repository but cannot rule out either); free is the smallest of three remaining capacities, each floored at zero: maxTickets minus active; maxTicketsTotal (the global cap, default 8, which flow.maxTickets may not exceed) minus the open board tickets the ticket cap counts, whatever launched them, launches still waiting to join included and epic watchers left out; and maxActiveWork (the execution cap, default maxTicketsTotal, which flow.maxTickets may not exceed either) minus the execution slots in use: 0 for an epic watcher or a paused ticket, otherwise one per open unpaused worker and at least 1 per ticket, and 1 per launch still waiting to join. Without flow.maxTickets, enabled is false and the queue lists are empty (wf.flow() with graph omitted reads nothing from GitHub). With graph: true it also returns graph, the dependency graph the board reads from GET /api/flow even with no flow block: a node for each open issue across the covered repos and each active board ticket (tracked: true), plus a node for each issue they point at (a closed blocker, an uncovered-repo blocker or parent), an edge for each blocked-by, parent, prStack (source \"git\", with branch/baseBranch/pr/basePr/part metadata), fileConflict (source \"code\", carrying overlapping repo-relative files from open PRs, local worktrees, Touches:, and verified issue-body paths) and advisory codeDep (source \"code\", carrying static module/workspace/import edges in modules and referenced symbol definitions in symbols from the local checkout; strictly advisory, never holds readiness or launches, never raises cycle warnings, and skipped on queue-only reads) link, and warnings for dependency or parent cycles, unresolved dependency references, and plain \"blocked\" labels with no open blocker linked. Each node lists blockedBy, unlocks (the reverse of blockedBy), parent and subIssues by node id (\"owner/name#N\"), its flowList, ready (in queue), external (labelled \"blocked: external\", or every open hard blocker is outside the covered repos), its track and trackBy (\"label\" from track:<name>, *-track, area:<name> or ## Flow Track:; else \"epic\" from its parent epic; else \"milestone\"; else \"component\" when its connected component has at least 2 nodes; else \"independent\" in a shared per-repo lane), its board ticket, its warnings, and (when flow.optIn is set) optIn: on (carries flow.optIn.label), inFlow (matches the whole filter) and locked (why the board cannot toggle it). runs lists the flow runs, as wf.flow.runs() does, and is left out when there are none. Read-only; throws when gh cannot read a covered repo.",
            &format!(
                "wf.flow(input?: {{ graph?: boolean }}): Promise<{{ enabled: boolean; launch: \"ask\" | \"auto\" | \"off\" | null; maxTickets: number; maxTicketsTotal: number; active: number; free: number; running: {FLOW_TICKET}[]; queue: {FLOW_ISSUE}[]; blocked: ({FLOW_ISSUE} & {{ blockers: {ISSUE_REF}[]; moreBlockers: boolean; external: boolean; blockedLabel?: boolean; unresolved?: string[]; prStack?: {PR_STACK_BLOCK}[]; fileConflicts?: {FILE_CONFLICT_BLOCK}[] }})[]; skipped: {FLOW_ISSUE}[]; runs?: {{ id: string; target: {RUN_TARGET}; slots: number; state: {RUN_STATE}; startedAt: string; updatedAt: string; progress: {{ total: number; running: number; blocked: number; ready: number; waiting: number; skipped: number; stalled: number; done: number }}; members: {RUN_ENTRY}[]; nested?: {RUN_ISSUE}[] }}[]; graph?: {{ nodes: {GRAPH_NODE}[]; edges: {GRAPH_EDGE}[]; warnings: {{ kind: \"cycle\" | \"unresolved\" | \"blockedLabel\"; message: string; nodes: string[]; raw?: string }}[] }} }}>;"
            ),
            obj(json!({"graph": {"type": "boolean"}}), &[]),
        ),
        builtin(
            "wf.flow.next",
            "wf",
            "Run one flow pick by hand, under the rules the board applies when a slot opens. With launch \"ask\" it raises a board card \"Launch <label> next? (priority: X, unblocked by #N)\" with launch and skip buttons for the first ready issue that has no card yet; with \"auto\" it launches that issue through wf.launchTicket and posts a feed event; with \"off\", or no flow.maxTickets, it reads nothing and launches nothing. An open launch card holds its slot, so nothing is picked when every free slot already has a card; free also stops at the maxTicketsTotal cap on open board tickets and at the maxActiveWork cap on execution slots (one per open unpaused worker, at least 1 per unpaused ticket, none for a paused ticket or an epic watcher), so the queue holds at either cap and picks again when a ticket or worker closes or a ticket is paused; reason says why picked is empty. offered lists the launch cards still open, and retired the cards this pick closed because their issue is no longer ready or no slot is free. An auto launch that fails leaves its error card and skips the issue until its labels or blockers change, except a launch refused at the cap, which stays queued. Members of an active flow run (wf.flow.start) launch first, within their run's slots and whatever flow.launch says, and each such pick carries run; members of an active or paused run raise no launch card. Throws when gh cannot read a covered repo.",
            "wf.flow.next(): Promise<{ launch: \"ask\" | \"auto\" | \"off\" | null; free: number; picked: { label: string; url: string; title: string; priority: \"high\" | \"medium\" | \"low\" | null; why: string; card?: string; run?: string; launched?: object; error?: string; reason?: string }[]; offered: { label: string; card: string }[]; retired?: string[]; reason?: string }>;",
            obj(json!({}), &[]),
        ),
        builtin(
            "wf.flow.preview",
            "wf",
            "Preview a flow run before anything changes: what launching a lane (a graph lane name, as each node's track) or an epic (its open sub-issues, as owner/name#N or a GitHub issue URL) would do. optIn lists the issues the run would label with flow.optIn.label; start lists the issues it launches at once, in queue order, up to free (the run's slots, default flow.maxTickets and at most maxActiveWork, never more than the maxTicketsTotal cap minus the open board tickets it counts, which leave out epic watchers, nor more than the free execution slots under maxActiveWork); wait lists the rest with why and on (the open blockers each waits on, or a free slot); skipped lists the issues it leaves out, with reason: closed, external, running (has a ticket), cycle, skipped (on a launch card), inRun (another open run holds it), parentTicket, uncovered, unread, outside (the flow.optIn milestone filter) or epic (a lane run leaves an epic to its sub-issues, and an epic run takes a nested epic's open sub-issues in its place). An epic's own ticket never holds its sub-issues out of an epic run, so for an epic target parentTicket comes only from another epic's ticket. wf.flow.start plans with the same code, so the preview names what launches. Advisory codeDep edges never hold an issue; fileConflict edges hold one only with flow.serializeFileConflicts. Read-only; throws when the flow is off, the lane or epic is not in the graph, or the epic has more sub-issues than one GitHub read returns (100).",
            &format!(
                "wf.flow.preview(input: {RUN_ARGS}): Promise<{{ target: {RUN_TARGET}; slots: number; free: number; optIn: {RUN_ISSUE}[]; start: {RUN_ENTRY}[]; wait: {RUN_ENTRY}[]; skipped: {RUN_ENTRY}[] }}>;"
            ),
            run_args(),
        ),
        builtin(
            "wf.flow.start",
            "wf",
            "Start a flow run over a lane or an epic's sub-issues: opt in each issue the preview lists in optIn through the board's per-issue opt-in, record the start and wait issues as the run's members (stored, so the run survives a restart), and run a flow pick at once. While the run is active, the flow pick launches its members as their blockers close and its slots free, even when flow.launch is ask, and raises no launch card for them; issues outside every run keep flow.launch. Every launch counts against maxTicketsTotal with every other ticket and waits for a free execution slot under maxActiveWork, while the run's watchers (the open tickets on its epic or a nested epic) hold no slot of either kind until it is done or cancelled. Returns the run, the preview it started from, each opt-in's outcome and the pick. An epic run also records the nested epics it runs through in nested, holds them out of the global picks while it is open, and keeps its members in the queue while the epic, or a nested epic, has a ticket of its own. It tells each open board ticket on the epic (its watcher) with an [inspan reply] when it starts, finishes or is cancelled, resolves the epic's run card, and lists those tickets in watchers. Throws when flow.launch is off, or when nothing in the lane or epic can run.",
            &format!(
                "wf.flow.start(input: {RUN_ARGS}): Promise<{{ run: {{ id: string; target: {RUN_TARGET}; epicNode?: string; members: {RUN_ISSUE}[]; optedIn: string[]; nested?: {RUN_ISSUE}[]; slots: number; state: {RUN_STATE}; startedAt: string; updatedAt: string }}; preview: object; optIn: {{ issue: string; status: string; error: string | null }}[]; pick: object; watchers?: string[] }}>;"
            ),
            run_args(),
        ),
        builtin(
            "wf.flow.runs",
            "wf",
            "The flow runs with their progress: every active or paused run and the 10 most recent finished ones, oldest first. Each member's status is running (has a ticket), ready (queued for a run slot), waiting (on a blocker), stalled (no open ticket, its latest ticket closed with a handoff or closed message, and the issue still open in the flow), skipped (external, or skipped on a launch card) or done (no ticket, and no longer open in the flow). progress counts a running member whose ticket holds an open blocker or gate card under blocked. A run turns done once every member is done or skipped, so a member holds it while it is stalled; an epic run also waits until every sub-issue that already had a ticket when it started is closed on GitHub. Reads the flow from GitHub; wf.flow() and GET /api/flow return the same list in runs.",
            &format!(
                "wf.flow.runs(): Promise<{{ id: string; target: {RUN_TARGET}; slots: number; state: {RUN_STATE}; startedAt: string; updatedAt: string; progress: {{ total: number; running: number; blocked: number; ready: number; waiting: number; skipped: number; stalled: number; done: number }}; members: {RUN_ENTRY}[]; nested?: {RUN_ISSUE}[] }}[]>;"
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
            "wf.merge",
            "wf",
            "Merge a GitHub pull request through the service's gh login, or a GitLab merge request on a host listed under forges through its glab login, only at the approved head commit (refused when the head differs). On a repo with a merge queue or a GitLab project with merge trains: a mergeable PR is enqueued or joins the train (never auto-merge); one not yet mergeable is recorded as waiting and returns waiting. Without one: merged directly with method, or the repo's default method (on GitLab, the merge request's squash setting; squash is the only method GitLab takes per merge). A GitLab answer that it cannot merge yet (HTTP 405), or an auto-merge it set that inspan takes back, returns waiting with reason. Throws when gh or glab cannot reach the forge.",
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
            "A worker reports its PR. opened (with publishing, the Publishing line, and checks \"none\" in a repo with no CI) checks the Publishing line and the description on GitHub, or GitLab for a merge request on a host listed under forges, against the format the ticket's wf.openChild stored, and returns status rewrite with the rewrite request when one falls short. updated records a new head and drops any merge card for the old one. ready checks the PR on its forge (open, not a draft, at head, every check or pipeline finished with none failed), resolves the delivery slot for its changed files and opens the merge card on the board with the answers the slot calls for. A pending check returns waiting, and PR reconcile opens the card once the checks finish; a failing one returns failing. None of these wakes the ticket. Each lands in its digest as a handled-for-you line. Where inspan cannot decide (no board ticket, relay off, a follow-up PR, a targeted fix PR, no builtin merge stage, or a PR it cannot read), the event goes to the ticket as before and returns status ticket with why. An opened event also moves the worker link's GitHub issue to In review when its repository has planning statuses, returned as issueStatus. A thread with no inspan link that reported an open board issue with wf.issue can send opened or updated with no publishing: the PR shows in the board's PRs in progress, against the issue it names in issue, else the issue the PR was recorded against while that issue is not dismissed, else its newest reported issue in the PR's repository, else its newest reported issue, and the call returns status loose with pr and issue. ready from such a thread is refused.",
            &"wf.pr(input: { event: \"opened\" | \"updated\" | \"ready\"; repo: string; pr?: number; head: string; publishing?: string; checks?: \"pending\" | \"none\"; body?: string; issue?: string }): Promise<{ status: \"open\" | \"rewrite\" | \"recorded\" | \"gated\" | \"waiting\" | \"failing\" | \"refused\" | \"ticket\" | \"loose\"; pr?: string; issue?: string; handle?: string; message?: string; missing?: string[]; dropped?: string[]; card?: string; options?: string[]; head?: string; pending?: string; checks?: string; reason?: string; why?: string; detail?: string; issueStatus?: ISSUE_STATUS }>;".replace("ISSUE_STATUS", ISSUE_STATUS),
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
            "The board's open decision cards, oldest first: gates, blockers, reports and escalations from ticket threads, with their reply options (the sender's options, else those parsed from their text) and their ticket's repo and project. all: include resolved cards, each with resolved (local time) and resolution. context (a saved context's id or name) or projects (project ids, or old repo or title values) keeps only the cards of those projects, matched as the board page matches them; an empty list keeps every card.",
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
            "Answer a board card for the user: sends the ticket an [inspan reply] 'The user says \"<text>\" about <id>: <card text>' and resolves the card. Same as a button on the board page. Text that is not one of the card's options, \"hold\", or a \"merge\" answer, and that ends with ? or opens with a question word (what, why, how, when, where, who, which, can, could, should, would, is, are, does, do, will, explain, clarify), is a question: the ticket gets 'The user asks about <id> ...' to answer with wf.cardReply, the card stays open marked asked, and the result carries asked: true. A card holds at most 20 questions; one more throws. On an epic's run card (one with run), \"start run\" starts the run as wf.flow.start({ epic }) does and returns { card, started } in place of the wake result.",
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

const SKILLS: &str = "{ release: string; installed: string | null; present: boolean; current: boolean; fix: string | null; foreign: { tool: string; lock: string | null; commit: string | null; skills: string[]; matchesRelease: boolean; differingFiles: number } | null; missingSteps: { id: string; kind: \"auto\" | \"interview\"; since: string; slot?: string; fix: string }[]; configState: \"absent\" | \"legacy\" | \"recorded\" | \"problem\" | null; problem?: string; fixes: string[]; error?: string }";

const SLOT_SKILL: &str = "{ ref: string; status: \"ok\" | \"ambiguous\" | \"missing\"; name?: string; path?: string | null; where?: string; invoke?: \"skill\" | \"inline\"; others?: string[]; how?: string } | null";

const SLOT_MODEL: &str = "{ slot: string; source: string; spec: { model?: string; effort?: string; provider?: string; pool?: string } | null; note?: string | null; problem?: string; modelSelection: { instanceId: string; model: string; options?: { id: string; value: string }[] } | { pool: string; avoidFamily?: string; avoidFamilies?: string[]; avoidDriver?: string; avoidDrivers?: string[]; pick: string } | null; chain?: { spec: { model?: string; effort?: string; provider?: string; pool?: string }; note?: string | null; problem?: string }[]; chosen?: number | null; skipped?: { index: number; spec: { model?: string; effort?: string; provider?: string; pool?: string }; reason: string }[]; reason?: string; warning?: string; caller?: { from: string; family: string | null; families?: string[]; driver: string | null; drivers?: string[] } | null; avoidFamily?: string; avoidFamilies?: string[]; avoidDriver?: string; avoidDrivers?: string[] }";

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
