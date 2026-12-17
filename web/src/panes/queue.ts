import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { PrStackBlock } from "../api/generated/PrStackBlock";
import type { RunProgress } from "../api/generated/RunProgress";
import type { RunTarget } from "../api/generated/RunTarget";
import type { RunView } from "../api/generated/RunView";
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

export type Seg = string | { ref: RefLike; home: string | null };

export function refText(r: RefLike, home: string | null): string {
  return r.repo && home && r.repo.toLowerCase() === home.toLowerCase() ? `#${r.number}` : r.label;
}

export const issueId = (i: Pick<RefLike, "repo" | "number">) => `${i.repo}#${i.number}`;

function refList(list: readonly RefLike[], home: string | null): Seg[] {
  return list.flatMap((r, i): Seg[] => (i ? [", ", { ref: r, home }] : [{ ref: r, home }]));
}

export function dueOf(i: Pick<FlowIssue, "milestone">): string | null {
  const m = i.milestone;
  if (!m) return null;
  return m.dueOn ? `${m.title}, due ${String(m.dueOn).slice(0, 10)}` : m.title;
}

export function readyFacts(i: FlowIssue): Seg[][] {
  const out: Seg[][] = [[`priority: ${i.priority || "none"}`]];
  if (i.unblockedBy.length) out.push(["unblocked by ", ...refList(i.unblockedBy, i.repo)]);
  const due = dueOf(i);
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
  const refs = refList(nonStack, b.repo);
  if (b.moreBlockers) refs.push(refs.length ? ", and more" : `more than ${FLOW_FORGE.name} lists`);
  if (refs.length) parts.push(["blocked by ", ...refs]);
  if (stack.length) {
    parts.push([
      "stacked on ",
      ...stack.flatMap((s, i): Seg[] => {
        const d = prStackDetail(s);
        return [...(i ? [", "] : []), { ref: s, home: b.repo }, ...(d ? [` (${d})`] : [])];
      }),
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
  if (b.blockedLabel && !b.external && !refs.length && !stack.length) parts.push(["labelled blocked (no blocker linked)"]);
  if (!parts.length) return null;
  return parts.flatMap((p, i) => (i ? ["; ", ...p] : p));
}

export function blockedFacts(b: BlockedIssue): Seg[][] {
  const segs = blockerSegs(b);
  return [...(segs ? [segs] : []), [`priority: ${b.priority || "none"}`]];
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

export interface Slot {
  text: string;
  offer: boolean;
  wait: boolean;
  card?: string;
}

export const SLOT_TIP = {
  ready: "Ready to launch: no open blocker and no ticket yet",
  offer: "Offered the free slot: answer its launch card in Needs you",
  external: "Blocked from outside: labelled blocked: external, or every open blocker is outside the covered repos",
} as const;

export const offersOf = (cards: readonly PlacedCard[]): Map<string, PlacedCard> =>
  new Map(cards.filter((c) => c.flow?.repo).map((c) => [refKey(`${c.flow!.repo}#${c.flow!.number}`), c]));

export function readySlots(queue: readonly FlowIssue[], free: number, cards: readonly PlacedCard[]): Slot[] {
  const offers = offersOf(cards);
  let spare = Math.max(0, (Number.isFinite(free) ? free : 0) - queue.filter((i) => offers.has(refKey(issueId(i)))).length);
  return queue.map((i) => {
    const c = offers.get(refKey(issueId(i)));
    if (c) return { text: `Offered free slot (${c.id})`, offer: true, wait: false, card: c.id };
    if (spare > 0) {
      spare--;
      return { text: "Slot free", offer: false, wait: false };
    }
    return { text: "Waits for slot", offer: false, wait: true };
  });
}

export function readyWhy(total: number, slots: readonly Slot[]): string {
  if (!total) return "";
  const offered = slots.filter((s) => s.offer).length;
  const waits = slots.filter((s) => s.wait).length;
  const why = [offered ? `${offered} offered` : "", waits ? `${waits} wait for slot` : ""].filter(Boolean).join(", ");
  return `${total}${why ? ` · ${why}` : ""}`;
}

type SlotsSource = Pick<FlowView, "free" | "maxTickets" | "launch"> & { active?: number | undefined };

export function slotsHeldBy(v: SlotsSource): "flow" | "global" | null {
  if (typeof v.active !== "number") return null;
  const own = Math.max(0, v.maxTickets - v.active);
  if (v.free < own) return "global";
  return v.free === 0 ? "flow" : null;
}

export function slotsLine(v: SlotsSource): string {
  const held = slotsHeldBy(v);
  const why = held === "flow" ? ` (${v.active} active)` : held === "global" ? " (global cap)" : "";
  return `${v.free} of ${v.maxTickets} flow slot${v.maxTickets === 1 ? "" : "s"} free${why} · launch: ${v.launch || "ask"}`;
}

export function slotsTitle(v: SlotsSource): string {
  const n = v.maxTickets;
  const base = `Flow slots: the flow queue runs at most ${n} ticket${n === 1 ? "" : "s"} at once (flow.maxTickets). The telemetry bar counts the global caps, maxActiveWork and maxTicketsTotal, across every ticket.`;
  const held = slotsHeldBy(v);
  if (held === "flow") {
    const active = v.active ?? 0;
    return `${base} The flow limit is full: ${active} flow ticket${active === 1 ? "" : "s"} count against it, so the queue launches nothing until fewer than ${n} do, whatever room the global caps have. A paused ticket does not count.`;
  }
  if (held === "global") {
    const room = Math.max(0, n - (v.active ?? 0));
    return `${base} The flow limit leaves ${room} free, but the global caps have room for only ${v.free} more.`;
  }
  return base;
}

export function hotBlocked(v: FlowView, b: BlockedIssue): boolean {
  const tb = v.topBottleneck?.issueId ? refKey(v.topBottleneck.issueId) : null;
  return !!tb && b.blockers.some((x) => refKey(issueId(x)) === tb);
}

export function readyCount(v: FlowView | null): number {
  if (!v?.enabled) return 0;
  const nodes = v.graph?.nodes;
  return nodes ? nodes.filter((n) => n.ready).length : v.queue.length;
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

export const runOpen = (r: Pick<RunView, "state">) => r.state === "active" || r.state === "paused";

export function runName(t: RunTarget, v: FlowView | null, full = false): string {
  if (t.kind === "lane") return `lane ${t.lane}`;
  const n = full ? null : nodeById(v, t.epic);
  return `epic ${n ? n.label : t.epic}`;
}

export function runNames(runs: readonly RunView[], v: FlowView | null): Map<string, string> {
  const short = runs.map((r) => [r, runName(r.target, v)] as const);
  const seen = new Map<string, Set<string>>();
  for (const [r, name] of short) {
    const k = name.toLowerCase();
    seen.set(k, (seen.get(k) ?? new Set()).add(r.target.kind === "epic" ? refKey(r.target.epic) : r.target.lane));
  }
  return new Map(short.map(([r, name]) => [r.id, (seen.get(name.toLowerCase())?.size ?? 0) > 1 ? runName(r.target, v, true) : name]));
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const listed = (labels: readonly string[]) => (labels.length > 2 ? `${labels.slice(0, 2).join(", ")} and ${labels.length - 2} more` : labels.join(" and "));

export function runNext(r: RunView, launch: string | null, starts: readonly Pick<RefLike, "label">[], shared = false): string {
  if (r.state === "paused") return "Launches nothing until you resume it.";
  const of = (status: string) => r.members.filter((m) => m.status === status);
  const ready = [...of("start"), ...of("ready")];
  const running = of("running");
  const waiting = of("waiting");
  if (ready.length) {
    if (launch === "off") return "Launch is off, so nothing starts until it is turned back on.";
    if (shared && (starts.length || running.length < r.slots)) return "The next pick launches ready issues in queue order as room allows, and one that changes the same files as another launch may wait.";
    if (starts.length) return `The next pick launches ${listed(starts.map((m) => m.label))}.`;
    if (running.length >= r.slots) return `A running ticket finishes, and a ready issue takes its slot.`;
    return "The ticket caps have room again, and a ready issue launches.";
  }
  if (running.length && !r.progress.running && r.progress.blocked) {
    return `An answer in Needs you lets ${running.length === 1 ? `the ticket for ${running[0]!.label}` : "its tickets"} carry on.`;
  }
  if (running.length === 1) return `The ticket for ${running[0]!.label} finishes.`;
  if (running.length) return `One of ${running.length} running tickets finishes.`;
  const w = waiting.find((m) => m.on?.length) ?? waiting[0];
  if (w) return w.on?.length ? `${w.label} can start once ${listed(w.on)} no longer ${w.on.length === 1 ? "holds" : "hold"} it.` : `The hold on ${w.label} clears (${w.why}).`;
  if (of("stalled").length) return "Nothing more starts until the stalled issues are launched again or closed.";
  const skipped = of("skipped");
  if (skipped.length) return `Nothing more starts: ${count(skipped.length, "issue is", "issues are")} left skipped.`;
  if (launch === "off") return "Every issue is done. Launch is off, so the run stays open until it is turned back on.";
  return "Every issue is done. A later pick closes the run once nothing it tracks is still open.";
}

export function runNeed(r: RunView): string | null {
  const p = r.progress;
  const need = [
    r.state === "paused" ? "Paused: resume it to launch more." : "",
    p.blocked ? `${count(p.blocked, "running ticket waits", "running tickets wait")} on an answer in Needs you.` : "",
    p.stalled ? `${count(p.stalled, "issue")} stalled: the ticket closed while the issue is still open.` : "",
  ].filter(Boolean);
  return need.length ? need.join(" ") : null;
}

export function runLeft(r: RunView): string[] {
  if (r.state !== "cancelled") return [];
  const label = new Map(r.members.map((m) => [refKey(m.id), m.label]));
  return (r.held ?? []).map((k) => label.get(refKey(k)) ?? k);
}

export function cancelSays(r: RunView): string {
  const n = r.members.filter((m) => m.status === "running").length;
  const running = n
    ? `${count(n, "running ticket")} ${n === 1 ? "carries" : "carry"} on to the end, and cancelling leaves ${n === 1 ? "its issue" : "their issues"} as ${n === 1 ? "it is" : "they are"}.`
    : "No ticket of this run is running.";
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
