import { heldThread } from "../api/board";
import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowCapacity } from "../api/generated/FlowCapacity";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowTicket } from "../api/generated/FlowTicket";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { Launch } from "../api/generated/Launch";
import type { OpenPrBlock } from "../api/generated/OpenPrBlock";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { PrStackBlock } from "../api/generated/PrStackBlock";
import type { RunChild } from "../api/generated/RunChild";
import type { RunEntry } from "../api/generated/RunEntry";
import type { RunProgress } from "../api/generated/RunProgress";
import type { RunTarget } from "../api/generated/RunTarget";
import type { RunState } from "../api/generated/RunState";
import type { RunTicket } from "../api/generated/RunTicket";
import type { RunView } from "../api/generated/RunView";
import type { SlotBudget } from "../api/generated/SlotBudget";
import type { Uncounted } from "../api/generated/Uncounted";
import type { WaitActor } from "../api/generated/WaitActor";
import type { WaitKind } from "../api/generated/WaitKind";
import type { WaitReason } from "../api/generated/WaitReason";
import type { WaitSetting } from "../api/generated/WaitSetting";
import type { WaitTarget } from "../api/generated/WaitTarget";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { FLOW_FORGE } from "../forge";
import type { MarkState } from "./Mark";
import { refKey } from "./needs";

export interface RefLike {
  repo: string;
  number: number;
  label: string;
  url: string;
  title?: string | null;
}

export type Seg = string | { ref: RefLike; home: string | null; near?: readonly RefLike[] } | { pr: OpenPrBlock; home: string | null };

export function prLinkLabel(p: Pick<OpenPrBlock, "repo" | "number">, home: string | null): string {
  if (!p.repo || (home && p.repo.toLowerCase() === home.toLowerCase())) return `PR #${p.number}`;
  return `PR ${p.repo}#${p.number}`;
}

export function openPrMeta(p: Pick<OpenPrBlock, "draft" | "author">): string {
  const state = p.draft ? "draft" : "ready";
  return p.author ? `${state} by @${p.author}` : state;
}

const repoName = (repo: string) => repo.slice(repo.lastIndexOf("/") + 1).toLowerCase();

export function refText(r: RefLike, home: string | null, near: readonly Pick<RefLike, "repo">[] = []): string {
  if (!r.repo || !home) return r.label;
  if (r.repo.toLowerCase() === home.toLowerCase()) return `#${r.number}`;
  const twin = [{ repo: home }, ...near].some((o) => o.repo && o.repo.toLowerCase() !== r.repo.toLowerCase() && repoName(o.repo) === repoName(r.repo));
  return twin ? `${r.repo}#${r.number}` : r.label;
}

export const issueId = (i: Pick<RefLike, "repo" | "number">) => `${i.repo}#${i.number}`;

function refList(list: readonly RefLike[], home: string | null, near: readonly RefLike[] = list): Seg[] {
  return list.flatMap((r, i): Seg[] => (i ? [", ", { ref: r, home, near }] : [{ ref: r, home, near }]));
}

const SHORT_DATE = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", timeZone: "UTC" });

export function humanDate(iso: string): string {
  const day = String(iso).slice(0, 10);
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
  if (!m) return day;
  const d = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])));
  return Number.isNaN(d.getTime()) ? day : SHORT_DATE.format(d);
}

export function priorityWord(p: string | null | undefined): string | null {
  if (!p || p === "none") return null;
  return p.charAt(0).toUpperCase() + p.slice(1).toLowerCase();
}

export function dueOf(i: Pick<FlowIssue, "milestone">): string | null {
  const m = i.milestone;
  if (!m) return null;
  return m.dueOn ? `${m.title}, due ${String(m.dueOn).slice(0, 10)}` : m.title;
}

export function humanDueOf(i: Pick<FlowIssue, "milestone">): string | null {
  const m = i.milestone;
  if (!m) return null;
  return m.dueOn ? `${m.title} · due ${humanDate(m.dueOn)}` : m.title;
}

export function readyFacts(i: FlowIssue): Seg[][] {
  const out: Seg[][] = [];
  if (i.unblockedBy.length) out.push(["unblocked by ", ...refList(i.unblockedBy, i.repo)]);
  const due = humanDueOf(i);
  if (due) out.push([due]);
  return out;
}

export function prStackDetail(e: Pick<PrStackBlock, "branch" | "baseBranch" | "pr" | "basePr" | "part">): string {
  const bits: string[] = [];
  if (e.branch && e.baseBranch) {
    const head = e.branch + (e.pr ? ` (PR #${e.pr})` : "");
    const base = e.baseBranch + (e.basePr ? ` (PR #${e.basePr})` : "");
    bits.push(`${head} on ${base}`);
  } else if (e.baseBranch) {
    bits.push(`branch ${e.baseBranch}${e.basePr ? ` (PR #${e.basePr})` : ""}`);
  } else if (e.branch) {
    bits.push(`branch ${e.branch}${e.pr ? ` (PR #${e.pr})` : ""}`);
  } else if (e.pr || e.basePr) {
    bits.push(`${e.pr ? `PR #${e.pr}` : "stacked"}${e.basePr ? ` on PR #${e.basePr}` : ""}`);
  }
  if (e.part) bits.push(`part ${e.part}`);
  return bits.join(" · ");
}

export function fileConflictDetail(files: readonly string[], limit?: number): string {
  if (!files.length) return "";
  if (limit && files.length > limit) return `${files.slice(0, limit).join(", ")} (+${files.length - limit} more)`;
  return files.join(", ");
}

export function blockerSegs(b: BlockedIssue): Seg[] | null {
  const parts: Seg[][] = [];
  if (b.external) parts.push(["blocked: external"]);
  const stack = b.prStack ?? [];
  const stackKeys = new Set(stack.map((s) => `${String(s.repo || "").toLowerCase()}#${s.number}`));
  const nonStack = b.blockers.filter((r) => !stackKeys.has(`${String(r.repo || "").toLowerCase()}#${r.number}`));
  const near = [...b.blockers, ...stack];
  const refs = refList(nonStack, b.repo, near);
  if (b.moreBlockers) refs.push(refs.length ? ", and more" : `more than ${FLOW_FORGE.name} lists`);
  if (refs.length) parts.push(["blocked by ", ...refs]);
  if (stack.length) {
    parts.push([
      "stacked on ",
      ...stack.flatMap((s, i): Seg[] => {
        const d = prStackDetail(s);
        return [...(i ? [", "] : []), { ref: s, home: b.repo, near }, ...(d ? [` (${d})`] : [])];
      }),
    ]);
  }
  const openPrs = b.openPrs ?? [];
  if (openPrs.length) {
    parts.push([
      "open ",
      ...openPrs.flatMap((p, i): Seg[] => [...(i ? [", "] : []), { pr: p, home: b.repo }, ` (${openPrMeta(p)})`]),
    ]);
  }
  const conflicts = b.fileConflicts ?? [];
  if (conflicts.length) {
    parts.push([
      "file conflict with ",
      ...conflicts.flatMap((c, i): Seg[] => {
        const files = fileConflictDetail(c.files, 3);
        return [...(i ? [", "] : []), { ref: c, home: b.repo }, ...(files ? [` (${files})`] : [])];
      }),
    ]);
  }
  if (b.unresolved?.length) parts.push([`unresolved: ${b.unresolved.join(", ")}`]);
  if (b.blockedLabel && !b.external && !refs.length && !stack.length && !openPrs.length) parts.push(["labelled blocked (no blocker linked)"]);
  if (!parts.length) return null;
  return parts.flatMap((p, i) => (i ? ["; ", ...p] : p));
}

export function moreConditions(b: BlockedIssue) {
  return b.moreBlockers || b.fileConflicts?.length || b.openPrs?.length || b.prStack?.length || b.unresolved?.length;
}

export function closureOnly(b: BlockedIssue): boolean {
  const w = b.wait;
  if (w?.kind !== "blocker" || w.actor !== "work" || w.hold !== "enforced" || b.external || b.blockedLabel || moreConditions(b) || !b.blockers.length) return false;
  const links = waitLinks(w, b).links;
  const expected = `${b.blockers.map(r => r.label).join(", ")} close${b.blockers.length === 1 ? "s" : ""}`;
  return expected === w.next && links.length === b.blockers.length && links.every((link, n) => {
    const ref = b.blockers[n];
    return ref && link.kind === "issue" && issueId(link.ref) === issueId(ref) && link.ref.url === ref.url;
  });
}

export function blockedFacts(b: BlockedIssue, shared = false): Seg[][] {
  const segs = shared ? null : blockerSegs(b);
  return segs ? [segs] : [];
}

export function nodeOf(v: FlowView | null, i: Pick<RefLike, "repo" | "number">): GraphNode | null {
  return nodeById(v, issueId(i));
}

export function isExternal(v: FlowView | null, i: Pick<RefLike, "repo" | "number"> & { external?: boolean }): boolean {
  return !!i.external || !!nodeOf(v, i)?.external;
}

export function flowPhase(v: FlowView | null, i: Pick<RefLike, "repo" | "number"> & { external?: boolean }, base: readonly string[]): string[] {
  return isExternal(v, i) ? [...base, "external"] : [...base];
}

export function flowRowsOf(v: FlowView | null): { i: FlowIssue; phase: string[] }[] {
  if (!v?.enabled) return [];
  return [
    ...v.queue.map((i) => ({ i, phase: flowPhase(v, i, ["ready"]) })),
    ...v.blocked.map((i) => ({ i, phase: flowPhase(v, i, ["blocked"]) })),
    ...v.skipped.map((i) => ({ i, phase: flowPhase(v, i, []) })),
  ];
}

export type WaitTone = "act" | "next" | "hold";

export const WAIT_WORD: Readonly<Record<WaitKind, string>> = {
  starts: "Starts next",
  offerNext: "Offered next",
  offered: "Offered",
  launching: "Launching",
  parentHeld: "Parent has a ticket",
  manual: "Launch off",
  flowFull: "Flow limit full",
  capFull: "Cap full",
  queued: "Queued",
  conflict: "Same files",
  runStarts: "Run starts it",
  runSlot: "Run full",
  runPaused: "Run paused",
  runHeld: "Run holds it",
  runStalled: "Run stalled",
  blocker: "Blocked",
  prStack: "Stacked PR",
  openPr: "Open PR",
  fileConflict: "File conflict",
  moreBlockers: "More blockers",
  unresolved: "Unresolved blocker",
  blockedLabel: "Labelled blocked",
  external: "External",
  cycle: "Cycle",
  skipped: "Skipped",
};

const STARTING: ReadonlySet<WaitKind> = new Set(["starts", "offerNext", "runStarts", "launching"]);

export function waitTone(w: Pick<WaitReason, "kind" | "actor">): WaitTone {
  if (w.actor === "person") return "act";
  return STARTING.has(w.kind) ? "next" : "hold";
}

export const ACTOR_SAYS: Readonly<Record<WaitActor, string>> = {
  person: "You act",
  planner: "No action needed: the flow acts on its own",
  work: "No action needed: other work has to finish",
  nobody: "No action needed: the launch is under way",
};

export function waitSentence(w: Pick<WaitReason, "kind" | "hold" | "next">): string {
  const said = w.next.trim().replace(/\.$/, "");
  if (w.kind === "launching") return `${said.charAt(0).toUpperCase()}${said.slice(1)}.`;
  return w.hold === "enforced" ? `Waits until ${said}.` : `Moves on when ${said}.`;
}

export const SETTING_NAME: Readonly<Record<WaitSetting, string>> = {
  "flow.launch": "Launch mode",
  "flow.maxTickets": "Flow ticket limit",
  maxTicketsTotal: "Ticket cap",
  maxActiveWork: "Execution slots",
};

export type WaitLink =
  | { kind: "card"; id: string }
  | { kind: "issue"; ref: RefLike; self: boolean }
  | { kind: "pr"; pr: OpenPrBlock }
  | { kind: "run"; id: string; state: RunState }
  | { kind: "setting"; key: WaitSetting };

export interface WaitShown {
  links: WaitLink[];
  advisory: RefLike[];
}

const issueRef = (t: Extract<WaitTarget, { kind: "issue" }>): RefLike => ({ repo: t.repo, number: t.number, label: t.label, url: t.url });

export function waitLinks(w: Pick<WaitReason, "targets" | "advisory" | "actor">, self: Pick<RefLike, "repo" | "number">): WaitShown {
  const own = refKey(issueId(self));
  const seen = new Set<string>();
  const links: WaitLink[] = [];
  for (const t of w.targets) {
    const k =
      t.kind === "issue"
        ? `issue:${refKey(issueId(t))}`
        : t.kind === "pr"
          ? `pr:${refKey(`${t.repo}#${t.number}`)}`
          : t.kind === "setting"
            ? `setting:${t.key}`
            : `${t.kind}:${t.id}`;
    const self = t.kind === "issue" && refKey(issueId(t)) === own;
    if (seen.has(k) || (self && w.actor !== "person")) continue;
    seen.add(k);
    links.push(
      t.kind === "issue"
        ? { kind: "issue", ref: issueRef(t), self }
        : t.kind === "pr"
          ? {
              kind: "pr",
              pr: {
                repo: t.repo,
                number: t.number,
                url: t.url,
                draft: t.draft,
                author: t.author,
                ...(t.title !== undefined ? { title: t.title } : {}),
              },
            }
          : t,
    );
  }
  const advisory = (w.advisory ?? []).flatMap((t) => {
    if (t.kind !== "issue") return [];
    const k = `advisory:${refKey(issueId(t))}`;
    if (seen.has(k) || refKey(issueId(t)) === own) return [];
    seen.add(k);
    return [issueRef(t)];
  });
  return { links, advisory };
}

export function readyWhy(queue: readonly Pick<FlowIssue, "wait">[]): string {
  if (!queue.length) return "";
  const tones = queue.map((i) => (i.wait ? waitTone(i.wait) : "hold"));
  const n = (t: WaitTone) => tones.filter((x) => x === t).length;
  const act = n("act");
  const next = n("next");
  const hold = n("hold");
  const offers = queue.filter((i, k) => tones[k] === "next" && i.wait?.kind === "offerNext").length;
  const starts = next - offers;
  const why = [act ? `${act} ${act === 1 ? "needs" : "need"} you` : "", starts ? `${starts} ${starts === 1 ? "starts" : "start"} next` : "", offers ? `${offers} offered next` : "", hold ? `${hold} waiting` : ""].filter(Boolean);
  return why.length === 1 ? why[0]! : `${queue.length} · ${why.join(", ")}`;
}

export function capacityOf(v: Pick<FlowView, "capacity" | "free" | "maxTickets" | "active">): FlowCapacity {
  if (v.capacity) return v.capacity;
  const flow = { used: Math.max(0, v.active), cap: v.maxTickets, free: Math.max(0, v.maxTickets - v.active) };
  const none = { used: 0, cap: 0, free: v.free };
  return { flow, tickets: none, execution: none, room: v.free, free: Math.min(flow.free, v.free), heldBy: null, runningWorkers: 0, pendingLaunches: 0, watchers: 0, offers: 0, eligible: 0, runs: [], idleReleaseMinutes: 0 };
}

const slotWord = (n: number) => `flow slot${n === 1 ? "" : "s"}`;

export function slotsLine(v: Pick<FlowView, "capacity" | "free" | "maxTickets" | "active" | "launch">): string {
  const c = capacityOf(v);
  return `${c.free} of ${c.flow.cap} ${slotWord(c.flow.cap)} free · launch: ${v.launch || "ask"}`;
}

export function slotsShort(v: Pick<FlowView, "capacity" | "free" | "maxTickets" | "active">): string {
  const c = capacityOf(v);
  return `${c.free} of ${c.flow.cap} free`;
}

export const LAUNCH_SAYS: Readonly<Record<Launch, string>> = {
  ask: "A free slot raises a launch card for you to answer in Needs you.",
  auto: "A free slot launches the next ready issue on its own.",
  off: "Nothing starts on its own: launch issues from Plan work.",
};

export function slotFrees(c: Pick<FlowCapacity, "flow" | "idleReleaseMinutes">): string {
  const n = c.flow.used - c.flow.cap + 1;
  const [who, finish, are, stay] = n > 1 ? [`${n} flow tickets`, "finish", "are", "stay"] : ["a flow ticket", "finishes", "is", "stays"];
  const idle = c.idleReleaseMinutes;
  return idle > 0 ? `${who} ${finish}, ${are} paused or ${stay} idle for ${count(idle, "minute")}` : `${who} ${finish} or ${are} paused`;
}

const NO_SLOT: Readonly<Record<Uncounted, string>> = {
  idle: "idle past the limit",
  paused: "paused",
  watchesRun: "watching a run",
  notInFlow: "not in the flow",
  pullRequest: "for a pull request",
};

const isKnown = (u: string): u is Uncounted => Object.hasOwn(NO_SLOT, u);

export function slotReason(t: Pick<FlowTicket, "uncounted">): string | null {
  if (!t.uncounted) return null;
  return isKnown(t.uncounted) ? NO_SLOT[t.uncounted] : "takes no slot";
}

export function slotlessLine(running: readonly Pick<FlowTicket, "uncounted">[]): string | null {
  const reasons = running.flatMap((t) => t.uncounted ?? []);
  if (!reasons.length) return null;
  const known = (Object.keys(NO_SLOT) as Uncounted[]).map((u) => [reasons.filter((r) => r === u).length, NO_SLOT[u]] as const);
  const other = reasons.filter((r) => !isKnown(r)).length;
  const parts = [...known, [other, "for another reason"] as const].filter(([n]) => n);
  const why = parts.length > 1 ? `: ${parts.map(([n, says]) => `${n} ${says}`).join(", ")}` : other ? "" : `: ${parts[0]![1]}`;
  return `${count(reasons.length, "open ticket")} ${reasons.length === 1 ? "takes" : "take"} no slot${why}.`;
}

export function heldSays(c: FlowCapacity): string {
  if (c.heldBy === "flow") return `The flow limit is full: ${c.flow.used} of ${c.flow.cap} flow slots are in use, so the queue launches nothing until ${slotFrees(c)}.`;
  if (c.heldBy === "tickets") return `The ticket cap leaves room for ${c.free === 1 ? "only 1 more ticket" : `only ${c.free} more tickets`}, fewer than the ${c.flow.free} the flow limit leaves.`;
  if (c.heldBy === "execution") return `The execution slots leave room for ${c.free === 1 ? "only 1 more ticket" : `only ${c.free} more tickets`}, fewer than the ${c.flow.free} the flow limit leaves.`;
  return c.free ? `The flow limit leaves ${c.free} free, and the global caps have room for them.` : "Nothing is free, and no single limit is to blame.";
}

export interface CapRow {
  key: string;
  term: string;
  value: string;
  note: string;
  full: boolean;
}

const used = (b: SlotBudget) => `${b.used} of ${b.cap} used, ${b.free} free`;

export const TICKETS_NOTE = "Every open ticket on the board and every launch under way count against maxTicketsTotal; epic watchers do not.";

export const executionNote = (c: Pick<FlowCapacity, "idleReleaseMinutes">) =>
  `Each unpaused worker takes one slot of maxActiveWork, at least one per ticket.${c.idleReleaseMinutes > 0 ? " Tickets idle past flow.idleReleaseMinutes take none." : ""}`;

export function capacityRows(c: FlowCapacity, launch: Launch | null): CapRow[] {
  const mode = launch || "ask";
  const rows: CapRow[] = [
    { key: "free", term: "Free flow slots", value: `${c.free}`, note: mode === "off" ? `${heldSays(c)} Launch is off, so the flow fills none of them on its own.` : heldSays(c), full: c.free === 0 },
    { key: "flow.launch", term: "Launch mode", value: mode, note: LAUNCH_SAYS[mode], full: mode === "off" },
    { key: "flow.maxTickets", term: "Flow limit", value: used(c.flow), note: `Tickets for issues in the flow that are ${c.idleReleaseMinutes > 0 ? "neither paused nor idle past flow.idleReleaseMinutes" : "not paused"}, and flow launches under way, count against flow.maxTickets.`, full: c.flow.free === 0 },
  ];
  const also = [
    c.pendingLaunches ? `${c.pendingLaunches} ${c.pendingLaunches === 1 ? "launch" : "launches"} under way` : "",
    c.offers ? `${c.offers} launch ${c.offers === 1 ? "card" : "cards"} open` : "",
    `${c.eligible} ready ${c.eligible === 1 ? "issue" : "issues"} the flow may launch`,
  ].filter(Boolean);
  rows.push({ key: "eligible", term: "In line", value: also.join(" · "), note: "Issues a flow run holds, and launches already under way, are not in line.", full: false });
  for (const r of c.runs) rows.push({ key: `run:${r.id}`, term: `Run ${r.id}`, value: `${r.busy} of ${r.slots} busy, ${r.free} free${r.state === "paused" ? ", paused" : ""}`, note: "A run launches its own members into its own slots, within the global caps.", full: r.free === 0 });
  return rows;
}

export function hotBlocked(v: FlowView, b: BlockedIssue): boolean {
  const tb = v.topBottleneck?.issueId ? refKey(v.topBottleneck.issueId) : null;
  return !!tb && b.blockers.some((x) => refKey(issueId(x)) === tb);
}

export function readyCount(v: FlowView | null): number {
  return v?.enabled ? v.queue.length : 0;
}

export const RUN_STATE: Readonly<Record<string, readonly [MarkState, string]>> = {
  active: ["run", "active"],
  paused: ["pause", "paused"],
  cancelled: ["idle", "cancelled"],
  done: ["done", "done"],
};

export const RUN_MEMBER: Readonly<Record<string, readonly [MarkState, string]>> = {
  running: ["run", "running"],
  ready: ["launch", "ready"],
  start: ["launch", "starts"],
  waiting: ["wait", "waiting"],
  stalled: ["need", "stalled"],
  skipped: ["idle", "skipped"],
  done: ["done", "done"],
};

export const RUNS_OPEN_KEY = "runs:open";

export const runOpen = (r: Pick<RunView, "state">) => r.state === "active" || r.state === "paused";

export function runName(t: RunTarget, v: FlowView | null, full = false): string {
  if (t.kind === "lane") return `lane ${t.lane}`;
  if (t.kind === "map") return full ? `Jira map ${t.key} on ${t.site}` : `Jira map ${t.key}`;
  const n = full ? null : nodeById(v, t.epic);
  return `epic ${n ? n.label : t.epic}`;
}

const targetKey = (t: RunTarget) => (t.kind === "epic" ? refKey(t.epic) : t.kind === "map" ? `${t.site}/${t.key}`.toLowerCase() : t.lane);

export function runNames(runs: readonly RunView[], v: FlowView | null): Map<string, string> {
  const short = runs.map((r) => [r, runName(r.target, v)] as const);
  const seen = new Map<string, Set<string>>();
  for (const [r, name] of short) {
    const k = name.toLowerCase();
    seen.set(k, (seen.get(k) ?? new Set()).add(targetKey(r.target)));
  }
  return new Map(short.map(([r, name]) => [r.id, (seen.get(name.toLowerCase())?.size ?? 0) > 1 ? runName(r.target, v, true) : name]));
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const listed = (labels: readonly string[]) => (labels.length > 2 ? `${labels.slice(0, 2).join(", ")} and ${labels.length - 2} more` : labels.join(" and "));

interface Entry {
  status: string;
  label: string;
  on?: string[] | undefined;
  why: string;
}

const entriesOf = (r: RunView): readonly Entry[] => (r.map ? r.map.children.map((c) => ({ status: c.status, label: c.key, on: c.on, why: c.why })) : r.members);

export interface RunPrompt {
  next: string | null;
  need: string | null;
}

export function runPrompt(r: RunView, launch: string | null, starts: readonly Pick<RefLike, "label">[], shared = false, conflict = false): RunPrompt {
  const entries = entriesOf(r);
  const of = (status: string) => entries.filter((m) => m.status === status);
  const next = r.map ? of("start") : starts;
  const ready = of("start").length + of("ready").length;
  const running = of("running");
  const waiting = of("waiting");
  const stalled = of("stalled");
  const skipped = of("skipped");
  const { blocked, running: busy } = r.progress;
  const needs: string[] = [];
  if (r.state === "paused") needs.push(launch === "off" ? "Enable launches and resume." : "Resume to launch more.");
  if (blocked) {
    const which = !busy && running.length === blocked ? listed(running.map((m) => m.label)) : count(blocked, "ticket");
    needs.push(`Answer for ${which}.`);
  }
  const n = r.progress.stalled || stalled.length;
  if (n) {
    const which = stalled.length === n ? listed(stalled.map((m) => m.label)) : count(n, "issue");
    needs.push(`${n === 1 ? "Ticket closed" : "Tickets closed"}. ${which} still open. Relaunch or close.`);
  }
  const need = needs.join(" ") || null;
  const step = (next: string | null): RunPrompt => ({ next, need });
  if (r.state === "paused") return step(null);
  if (ready) {
    if (launch === "off") return step("Launch is off. Enable it to start.");
    if (shared && (next.length || running.length < r.slots)) return step("Queue order as slots free up. File conflicts may delay launches.");
    if (next.length) return step(`${listed(next.map((m) => m.label))} ${next.length === 1 ? "launches" : "launch"}.`);
    if (running.length >= r.slots) return step("A ready issue takes the next free run slot.");
    if (conflict) return step("A ready issue starts after the conflicting launch.");
    return step("A ready issue starts when ticket limits allow.");
  }
  if (running.length && !busy && blocked) return step(null);
  if (running.length === 1) return step(`${running[0]!.label} finishes.`);
  if (running.length) return step(`One of ${running.length} tickets finishes.`);
  const w = waiting.find((m) => m.on?.length) ?? waiting[0];
  if (w) return step(w.on?.length ? `${w.label} waits on ${listed(w.on)}.` : `${w.label} waits for the hold to clear${w.why ? " (" + w.why + ")" : ""}.`);
  if (need) return step(null);
  if (skipped.length) return step(`No launches. ${count(skipped.length, "issue")} skipped.`);
  if (r.progress.done < r.progress.total) return step("Waiting for an updated run.");
  if (launch === "off") return step("Done. Enable launches to finish the run.");
  return step("Done. The next pick closes the run if nothing remains open.");
}

export function runDecision(r: RunView, input: WaitInput) {
  if (!input.live || r.state !== "active" || r.progress.blocked !== 1 || r.progress.running || r.progress.stalled) return null;
  if (entriesOf(r).some(m => m.status === "stalled")) return null;
  const held = r.map
    ? r.map.children.filter(c => c.status === "running").map(c => ({ target: c.key, wait: childWait(r, c, input.cards) }))
    : r.members.filter(m => m.status === "running").map(m => ({ target: m.label, wait: memberWait(r, m, input) }));
  const member = held.length === 1 && held[0];
  if (!member || member.wait?.kind !== "person") return null;
  const asks = member.wait.parts.flatMap(p => typeof p !== "string" && "card" in p ? [p.card] : []);
  return asks.length === 1 && asks[0] ? { card: asks[0], target: member.target } : null;
}

export type MemberWaitKind = "person" | "dependency" | "slot" | "paused" | "stalled";

export type WaitPart = string | { card: PlacedCard } | { issue: RefLike } | { pr: OpenPrBlock; home: string | null } | { ticket: string; link: string | null } | { resume: true } | { setting: WaitSetting };

export interface MemberWait {
  kind: MemberWaitKind;
  parts: WaitPart[];
}

export interface WaitInput {
  v: FlowView | null;
  cards: readonly PlacedCard[];
  live?: boolean;
}

type Pinned = Pick<RefLike, "repo" | "number"> & { node?: string | null | undefined };

const same = (a: Pick<RefLike, "repo" | "number">, b: Pick<RefLike, "repo" | "number">) => refKey(issueId(a)) === refKey(issueId(b));

const pinned = (a: Pinned, b: Pinned) => (a.node && b.node ? a.node === b.node : same(a, b));

const ticketsOn = (v: FlowView | null, i: Pinned): FlowTicket[] => (v?.running ?? []).filter((t) => pinned(t, i));

const ticketPart = (t: FlowTicket): WaitPart => ({ ticket: t.label, link: t.link });

function joinParts(items: readonly WaitPart[]): WaitPart[] {
  return items.flatMap((p, i) => (i === 0 ? [p] : [i === items.length - 1 ? " and " : ", ", p]));
}

function dedupe<T extends Pick<RefLike, "repo" | "number">>(refs: readonly T[]): T[] {
  const seen = new Set<string>();
  return refs.filter((r) => {
    const k = refKey(issueId(r));
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}

function unique(holds: readonly (RefLike | string)[]): (RefLike | string)[] {
  const labels = holds.flatMap((h) => (typeof h === "string" ? [] : [h.label]));
  return holds.map((h) => (typeof h !== "string" && labels.filter((l) => l === h.label).length > 1 ? { ...h, label: issueId(h) } : h));
}

function holdsOf(r: RunView, m: RunEntry, v: FlowView | null): { holds: (RefLike | string)[]; more: boolean } {
  const b = v?.blocked.find((x) => same(x, m));
  if (b) return { holds: unique([...dedupe([...b.blockers, ...(b.prStack ?? []), ...(b.fileConflicts ?? [])]), ...(b.unresolved ?? [])]), more: b.moreBlockers };
  const known = dedupe([...r.members, ...(r.nested ?? []), ...(v?.graph?.nodes ?? [])]);
  return {
    holds: (m.on ?? []).map((l) => {
      const hits = known.filter((x) => x.label === l);
      return hits.length === 1 ? hits[0]! : l;
    }),
    more: false,
  };
}

function nestedSaid(r: RunView, v: FlowView | null, holds: readonly (RefLike | string)[]): WaitPart[] {
  const nested = (r.nested ?? []).filter((n) => holds.some((h) => typeof h !== "string" && same(h, n)));
  if (!nested.length || r.target.kind !== "epic") return [];
  const epic = r.target.epic;
  const tickets = (v?.running ?? []).filter((t) => (r.epicNode && t.node ? t.node === r.epicNode : refKey(issueId(t)) === refKey(epic) || refKey(t.url) === refKey(epic)));
  const watcher = tickets.find((t) => t.thread);
  const one = nested.length === 1;
  const which = `${listed(nested.map((n) => n.label))} ${one ? "is a nested epic" : "are nested epics"} of this run`;
  if (!watcher && tickets.length) return [` ${which}, and the epic's ticket ${tickets[0]!.label}, still launching, closes ${one ? "it" : "them"} once it joins and ${one ? "its" : "their"} sub-issues are done.`];
  if (!watcher) return [` ${which}, and no ticket watches the epic to close ${one ? "it, so close it" : "them, so close them"} on ${FLOW_FORGE.name} once ${one ? "its" : "their"} sub-issues are done.`];
  return [` ${which}, and the epic's watcher `, ticketPart(watcher), ` closes ${one ? "it once its" : "them once their"} sub-issues are done.`];
}

const queued = (m: Pick<RunEntry, "status">) => m.status === "ready" || m.status === "start";

function waitOf(r: RunView, m: Pinned, v: FlowView | null, live: boolean): WaitReason | null {
  const w = live ? (v?.queue.find((i) => same(i, m))?.wait ?? null) : null;
  if (!w) return null;
  const stale = w.targets.some((t) => t.kind === "run" && t.id === r.id && t.state !== r.state);
  return stale || ((w.kind === "runPaused" || w.kind === "runHeld") && w.targets.some((t) => t.kind === "run" && t.id === r.id)) ? null : w;
}

const NEXT_PICK: ReadonlySet<WaitKind> = new Set(["runStarts", "starts", "offerNext"]);

const SLOT: ReadonlySet<WaitKind> = new Set(["runSlot", "queued", "conflict", "capFull", "flowFull"]);

export const runConflicted = (r: RunView, v: FlowView | null, live = true): boolean => (r.map ? r.map.children.some((c) => c.status === "ready" && c.reason === "fileConflict") : r.members.some((m) => queued(m) && waitOf(r, m, v, live)?.kind === "conflict"));

export function memberNote(r: RunView, m: RunEntry, v: FlowView | null, live = true): string | null {
  if (r.state !== "active" || !queued(m)) return null;
  if (v?.launch === "off") return "Launch is off, so it waits until launch is turned back on.";
  const w = waitOf(r, m, v, live);
  if (w?.kind === "launching") return "Its launch is under way.";
  return w && NEXT_PICK.has(w.kind) ? "Launches at the next pick." : null;
}

const SLOT_LEAD: Partial<Record<WaitKind, string>> = { runSlot: "Launching next: ", queued: "Ahead of it: ", conflict: "Changes the same files: " };

function waitParts(r: RunView, m: RunEntry, w: WaitReason, open: readonly PlacedCard[]): WaitPart[] {
  const own = refKey(issueId(m));
  const refs = unique(w.targets.flatMap((t) => (t.kind === "issue" && refKey(issueId(t)) !== own ? [{ repo: t.repo, number: t.number, label: t.label, url: t.url }] : [])));
  let n = 0;
  const links = w.targets.flatMap((t): WaitPart[] => {
    if (t.kind === "issue") return refKey(issueId(t)) === own ? [] : [{ issue: refs[n++] as RefLike }];
    if (t.kind === "pr") {
      const pr: OpenPrBlock = {
        repo: t.repo,
        number: t.number,
        url: t.url,
        draft: t.draft,
        author: t.author,
        ...(t.title !== undefined ? { title: t.title } : {}),
      };
      return [{ pr, home: m.repo }, ` (${openPrMeta(pr)})`];
    }
    if (t.kind === "card") {
      const card = open.find((c) => c.id === t.id);
      return [card ? { card } : `launch card ${t.id}`];
    }
    if (t.kind === "run") return t.id === r.id ? [] : [`run ${t.id}`];
    return [{ setting: t.key }];
  });
  return [waitSentence(w), ...(links.length ? [` ${SLOT_LEAD[w.kind] ?? "See "}`, ...joinParts(links), "."] : [])];
}

const launching = (r: RunView, v: FlowView | null, live: boolean) => r.members.filter((x) => queued(x) && waitOf(r, x, v, live)?.kind === "launching");

export function memberWait(r: RunView, m: RunEntry, { v, cards, live = true }: WaitInput): MemberWait | null {
  if (!runOpen(r)) return null;
  const open = cards.filter((c) => !c.resolved);
  if (m.status === "running") {
    const threads = new Set(ticketsOn(v, m).flatMap((t) => (t.thread ? [t.thread] : [])));
    const held = open.filter((c) => {
      const thread = heldThread(c);
      return thread && threads.has(thread);
    });
    return held.length ? { kind: "person", parts: ["Its ticket waits on you: ", ...joinParts(held.map((card) => ({ card })))] } : null;
  }
  if (m.status === "stalled") {
    const mine = open.filter((c) => {
      const o = c.openIssue;
      return !!o && (o.node && m.node ? o.node === m.node : refKey(o.issue) === refKey(issueId(m)));
    });
    const card = mine.find((c) => refKey(c.openIssue?.issue) === refKey(issueId(m)));
    const said = "Its ticket closed while the issue is still open.";
    return {
      kind: "stalled",
      parts: card ? [`${said} Close the issue or launch it again: `, { card }] : [`${said} Close `, { issue: m }, ` on ${FLOW_FORGE.name} or launch a ticket for it again.`],
    };
  }
  if (queued(m)) {
    if (r.state === "paused") return { kind: "paused", parts: ["The run is paused, so it launches nothing until you ", { resume: true }, " it."] };
    if (memberNote(r, m, v, live)) return null;
    const w = waitOf(r, m, v, live);
    if (!w) return null;
    const parts = waitParts(r, m, w, open);
    if (!SLOT.has(w.kind)) return { kind: "dependency", parts };
    if (w.kind !== "runSlot") return { kind: "slot", parts };
    const running = r.members.filter((x) => x.status === "running").map((x): WaitPart => {
      const t = ticketsOn(v, x)[0];
      return t ? ticketPart(t) : { issue: x };
    });
    const starting = launching(r, v, live).map((x): WaitPart => ({ issue: x }));
    return {
      kind: "slot",
      parts: [...parts, ...(running.length ? [" Running now: ", ...joinParts(running), "."] : []), ...(starting.length ? [" Launching now: ", ...joinParts(starting), "."] : [])],
    };
  }
  if (m.status !== "waiting") return null;
  const blockedEntry = v?.blocked.find((x) => same(x, m));
  const openPrs = blockedEntry?.openPrs ?? [];
  const prListParts = (prs: readonly OpenPrBlock[]): WaitPart[] =>
    prs.flatMap((pr, i): WaitPart[] => [...(i === 0 ? [] : [i === prs.length - 1 ? " and " : ", "]), { pr, home: m.repo }, ` (${openPrMeta(pr)})`]);
  const { holds, more } = holdsOf(r, m, v);
  if (!holds.length && !more && openPrs.length) {
    return { kind: "dependency", parts: ["Held by open ", ...prListParts(openPrs), "."] };
  }
  if (!holds.length && more) {
    return {
      kind: "dependency",
      parts: [
        ...(openPrs.length ? ["Held by open ", ...prListParts(openPrs), ", and waits on blockers that "] : ["Waits on blockers that "]),
        { issue: m },
        ` lists on ${FLOW_FORGE.name}.`,
      ],
    };
  }
  if (holds.length) {
    const inRun = (h: RefLike | string) => typeof h !== "string" && [...r.members, ...(r.nested ?? [])].some((x) => same(x, h));
    return {
      kind: "dependency",
      parts: [
        "Waits on ",
        ...joinParts(holds.map((h): WaitPart => (typeof h === "string" ? h : { issue: h }))),
        ...(openPrs.length ? [", and open ", ...prListParts(openPrs)] : []),
        ...(more ? [", and more blockers that ", { issue: m }, ` lists on ${FLOW_FORGE.name}.`] : [holds.every(inRun) && !openPrs.length ? "." : ", some outside this run."]),
        ...nestedSaid(r, v, holds),
      ],
    };
  }
  const parent = v?.blocked.some((b) => same(b, m)) ? null : nodeById(v, nodeOf(v, m)?.parent);
  if (parent) {
    const t = ticketsOn(v, parent)[0];
    return { kind: "dependency", parts: ["Waits for the ticket on its parent ", { issue: parent }, " to finish", ...(t ? [": ", ticketPart(t)] : []), "."] };
  }
  return { kind: "dependency", parts: [`${m.why || "Waits on a blocker"}.`] };
}

const asksOn = (thread: string | undefined, cards: readonly PlacedCard[]) => (thread ? cards.filter((c) => heldThread(c) === thread) : []);

export function childWait(r: RunView, c: RunChild, cards: readonly PlacedCard[]): MemberWait | null {
  if (!runOpen(r)) return null;
  const held = asksOn(c.ticket?.thread, cards);
  if (held.length) {
    const why = c.status === "running" || !c.why ? [] : [`${c.why.replace(/\.$/, "")}. `];
    return { kind: "person", parts: [...why, "Its ticket waits on you: ", ...joinParts(held.map((card) => ({ card })))] };
  }
  if (c.status === "running") return null;
  if (c.status === "stalled") return { kind: "stalled", parts: ["Its ticket closed while it is still open in Jira, so the run launches it no more. Close it in Jira, or launch a ticket for it yourself."] };
  if (queued(c) && r.state === "paused") return { kind: "paused", parts: ["The run is paused, so it launches nothing until you ", { resume: true }, " it."] };
  return null;
}

export const watcherAsks = (t: RunTicket, cards: readonly PlacedCard[]): PlacedCard[] => asksOn(t.thread, cards);

export function runLeft(r: RunView): string[] {
  if (r.state !== "cancelled") return [];
  const label = new Map(r.members.map((m) => [refKey(m.id), m.label]));
  return (r.held ?? []).map((k) => label.get(refKey(k)) ?? k);
}

export function cancelSays(r: RunView): string {
  const n = entriesOf(r).filter((m) => m.status === "running").length;
  const running = n
    ? `${count(n, "running ticket")} ${n === 1 ? "carries" : "carry"} on to the end, and cancelling leaves ${n === 1 ? "its issue" : "their issues"} as ${n === 1 ? "it is" : "they are"}.`
    : "No ticket of this run is running.";
  if (r.map) return ["Cancelling launches nothing more from this run.", running, "The run adds no label and changes nothing in Jira, so the map's children stay as they are."].join(" ");
  return [
    "Cancelling launches nothing more from this run.",
    running,
    "If the run added the opt-in label to issues, it takes the label off the ones without a running ticket, so they leave the flow. Issues that had the label before the run keep it.",
    "An issue whose label cannot come off stays out of the picks until Retry label removal takes it off.",
  ].join(" ");
}

export function runCounts(p: RunProgress): string {
  return (
    `${p.done} of ${p.total} done · ${p.running} running · ` +
    (p.blocked ? `${p.blocked} blocked · ` : "") +
    (p.stalled ? `${p.stalled} stalled · ` : "") +
    `${p.ready} ready · ${p.waiting} waiting` +
    (p.skipped ? ` · ${p.skipped} skipped` : "")
  );
}

export const RUN_BAR: readonly (keyof RunProgress)[] = ["done", "running", "blocked", "stalled", "ready", "waiting"];

export function runStuck(o: { status: string; error?: string | null }): boolean {
  return o.status === "error" || (o.status === "refused" && !/ticket is running/i.test(o.error || ""));
}

export function sortRuns(runs: readonly RunView[]): RunView[] {
  return [...runs.filter(runOpen), ...runs.filter((r) => !runOpen(r)).reverse()];
}

type Obj = { [key: string]: JsonValue | undefined };

export function obj(v: JsonValue | undefined): Obj | null {
  return v !== null && v !== undefined && typeof v === "object" && !Array.isArray(v) ? v : null;
}

export const str = (v: JsonValue | undefined): string | null => (typeof v === "string" && v ? v : null);
export const num = (v: JsonValue | undefined): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

export interface TriageChange {
  id: string;
  kind: string;
  issue: string;
  issueLabel: string;
  target: string | null;
  targetLabel: string | null;
  value: string | null;
  current: string | null;
  reason: string;
  status: string;
  error: string | null;
  permission: boolean;
  conflict: boolean;
  existingParent: string | null;
}

export interface Triage {
  id: string;
  status: string;
  link: string | null;
  issueCount: number;
  error: string | null;
  summary: string | null;
  pending: number;
  applied: number;
  changes: TriageChange[];
}

function changeOf(v: JsonValue): TriageChange | null {
  const c = obj(v);
  const id = str(c?.id);
  if (!c || !id) return null;
  return {
    id,
    kind: str(c.kind) ?? "",
    issue: str(c.issue) ?? "",
    issueLabel: str(c.issueLabel) ?? str(c.issue) ?? "",
    target: str(c.target),
    targetLabel: str(c.targetLabel),
    value: str(c.value),
    current: str(c.current),
    reason: str(c.reason) ?? "",
    status: str(c.status) ?? "pending",
    error: str(c.error),
    permission: c.permission === true,
    conflict: c.conflict === true,
    existingParent: str(c.existingParent),
  };
}

export function triageOf(v: JsonValue | undefined): Triage | null {
  const t = obj(v);
  const id = str(t?.id);
  if (!t || !id) return null;
  const changes = (Array.isArray(t.changes) ? t.changes : []).flatMap((c) => changeOf(c) ?? []);
  const counts = obj(t.counts);
  return {
    id,
    status: str(t.status) ?? "failed",
    link: str(t.link),
    issueCount: num(t.issueCount) ?? 0,
    error: str(t.error),
    summary: str(t.summary),
    pending: num(counts?.pending) ?? changes.filter((c) => c.status === "pending").length,
    applied: num(counts?.applied) ?? changes.filter((c) => c.status === "applied" || c.status === "alreadySet").length,
    changes,
  };
}

export const triageRunning = (t: Triage | null) => !!t && (t.status === "running" || t.status === "waiting");

export function triageFailed(t: Triage): boolean {
  return ["failed", "gone", "timed out", "no answer"].includes(t.status);
}

export function triageTitle(t: Triage): string {
  const meta = [t.pending ? `${t.pending} pending` : "", t.applied ? `${t.applied} confirmed` : ""].filter(Boolean);
  return `Triage DAG proposals${meta.length ? ` (${meta.join(", ")})` : ""}`;
}

export function nodeById(v: FlowView | null, id: string | null | undefined): GraphNode | null {
  if (!id) return null;
  const key = refKey(id);
  return v?.graph?.nodes.find((n) => refKey(n.id) === key) ?? null;
}

export function edgeLabel(v: FlowView | null, id: string): string {
  return nodeById(v, id)?.label || id;
}

export function applySaid(r: { ok?: boolean; applied?: number; alreadySet?: number; failed?: number } | null | undefined): string {
  if (r?.ok) {
    const n = (r.applied ?? 0) + (r.alreadySet ?? 0);
    return `Confirmed ${n} triage ${n === 1 ? "change" : "changes"}.`;
  }
  return `Triage apply finished with ${r?.failed ?? 0} failed.`;
}
