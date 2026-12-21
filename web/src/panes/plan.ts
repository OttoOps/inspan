import type { BulkFlowResponse } from "../api/generated/BulkFlowResponse";
import type { GraphRunTarget } from "../api/board";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { RunTarget } from "../api/generated/RunTarget";
import type { RunView } from "../api/generated/RunView";
import { FLOW_FORGE } from "../forge";
import { parseIssueRef, refIdentity } from "../launch/refs";
import { refKey } from "./needs";
import { blockerSegs, dueOf, issueId, nodeById, prLinkLabel, refText, runName, runOpen, type Seg } from "./queue";

export type PlanAction = "addToFlow" | "launch";

export type PlanState = "ready" | "blocked" | "skipped" | "held" | "optedOut" | "locked" | "running" | "closed" | "uncovered" | "unread" | "noFlow" | "other";

export interface Gate {
  ok: boolean;
  why: string;
}

export interface PlanItem {
  key: string;
  ref: string;
  node?: string | null;
  label: string;
  title: string | null;
  url: string | null;
  github: boolean;
  state: PlanState;
  word: string;
  line: string;
  lineSegs?: Seg[];
  blockers: string[];
  order: string | null;
  subIssues: number;
  add: Gate;
  launch: Gate;
}

export interface PlanCtx {
  flowOn: boolean;
  v: FlowView | null;
  room?: number | null;
}

export interface Candidate {
  key: string;
  ref: string;
  label: string;
  title: string;
  where: string;
}

export const UNCOVERED_LOCK = "The flow does not cover this repository";

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const ordinal = (n: number) => {
  const t = n % 100;
  const s = t >= 11 && t <= 13 ? "th" : (["th", "st", "nd", "rd"][n % 10] ?? "th");
  return `${n}${s}`;
};

function runHolds(v: FlowView | null): Map<string, string> {
  const out = new Map<string, string>();
  for (const run of (v?.runs ?? []).filter(runOpen)) {
    const name = runName(run.target, v);
    const why = run.state === "paused" ? `the paused ${name} flow run until it resumes or is cancelled` : `the ${name} flow run`;
    for (const m of [...run.members, ...(run.nested ?? [])]) if (!out.has(refKey(issueId(m)))) out.set(refKey(issueId(m)), why);
  }
  for (const run of (v?.runs ?? []).filter((r) => !runOpen(r))) {
    const why = `the ${run.state} ${runName(run.target, v)} flow run until its opt-in label comes off`;
    for (const k of run.held ?? []) if (!out.has(refKey(k))) out.set(refKey(k), why);
  }
  return out;
}

function lists(v: FlowView | null) {
  const at = (list: readonly FlowIssue[] | undefined) => new Map((list ?? []).map((i, n) => [refKey(issueId(i)), { i, n }] as const));
  return { queue: at(v?.queue), blocked: at(v?.blocked), skipped: at(v?.skipped) };
}

export function coveredRepos(v: FlowView | null): Set<string> {
  const out = new Set<string>();
  if (!v) return out;
  for (const i of [...(v.queue ?? []), ...(v.blocked ?? []), ...(v.skipped ?? [])]) out.add(i.repo.toLowerCase());
  for (const n of v.graph?.nodes ?? []) if (n.optIn && n.optIn.locked !== UNCOVERED_LOCK) out.add(n.repo.toLowerCase());
  return out;
}

export function optInRule(v: FlowView | null): "label" | "fixed" | "none" | "unknown" {
  const nodes = v?.graph?.nodes ?? [];
  if (!nodes.length) return "unknown";
  const opt = nodes.flatMap((n) => (n.optIn ? [n.optIn] : []));
  if (!opt.length) return "none";
  return opt.some((o) => o.locked === "flow.optIn sets no label to toggle") ? "fixed" : "label";
}

export function policyLines({ flowOn, v }: PlanCtx): string[] {
  if (!flowOn) return ["The flow queue is off, so there is no queue to add to and nothing starts on its own. Launch now starts a ticket at once."];
  if (!v) return ["Reading the flow queue. Launch now starts a ticket at once."];
  if (!v.enabled) return ["The flow queue is not enabled (flow.maxTickets is unset), so nothing starts on its own. Launch now starts a ticket at once."];
  const launch = v.launch ?? "ask";
  const out = [
    launch === "auto"
      ? "Launch is auto: when a flow slot frees, the flow launches the first ready issue with no card. Adding an issue to the queue can start work on its own."
      : launch === "off"
        ? "Launch is off: the queue only holds issues in order, and nothing starts on its own. Only Launch now starts work."
        : "Launch is ask: when a flow slot frees, the first ready issue in the queue gets a launch card in Needs you, and it starts once you answer it. Members of an active flow run launch on their own, with no card. Launch now starts a ticket at once.",
  ];
  const rule = optInRule(v);
  if (rule === "label") out.push("An issue joins the queue when it carries the flow's opt-in label and meets any other opt-in filter the flow sets, such as a milestone. Add to the queue adds only the label on GitHub.");
  else if (rule === "fixed") out.push("The flow's opt-in is a milestone the board cannot set, so issues join the queue on GitHub. Launch now still works.");
  else if (rule === "none") out.push("The flow sets no opt-in, so every open issue in a covered repository is already in the queue.");
  out.push("The flow takes ready issues by priority, then milestone due date, then age. The order you pick issues in here changes nothing.");
  out.push(
    launch === "off"
      ? "A flow run takes one epic's open sub-issues or one lane's issues, but launch is off, so a run would launch nothing."
      : "A flow run takes one epic's open sub-issues or one lane's issues and launches them in dependency order in its own run slots, with no launch card. A run starts only once you preview it and confirm.",
  );
  return out;
}

function orderLine(p: { priority: string | null; milestone: FlowIssue["milestone"]; createdAt?: string | null }): string {
  const parts = [`priority ${p.priority || "none"}`];
  const due = dueOf(p);
  parts.push(due ? `milestone ${due}` : "no milestone");
  if (p.createdAt) parts.push(`opened ${p.createdAt.slice(0, 10)}`);
  return parts.join(" · ");
}

const NO_ADD_OFF: Gate = { ok: false, why: "The flow queue is off." };

function launchGate(node: GraphNode | null): Gate {
  if (node?.state === "closed") return { ok: false, why: "It is closed." };
  if (node?.ticket) return { ok: false, why: "A ticket is already open for it." };
  return { ok: true, why: "" };
}

function stateOf(node: GraphNode | null, ctx: PlanCtx, repo: string, l: ReturnType<typeof lists>, key: string): Omit<PlanItem, "key" | "ref" | "label" | "title" | "url" | "github" | "launch" | "order" | "subIssues"> {
  const { flowOn, v } = ctx;
  const nodes = v?.graph?.nodes ?? [];
  const blockersOf = (n: GraphNode | null) => (n ? n.blockedBy.filter((b) => nodes.find((x) => refKey(x.id) === refKey(b))?.state !== "closed") : []);
  if (node?.state === "closed") return { state: "closed", word: "Closed", line: "Closed, so it stays out of the flow.", blockers: [], add: { ok: false, why: "Closed issues stay out of the flow." } };
  if (node?.ticket) return { state: "running", word: "Running", line: "A ticket is already open for it.", blockers: [], add: { ok: false, why: "A ticket is open for it." } };
  if (!flowOn || !v?.enabled) {
    return { state: "noFlow", word: "No queue", line: "The flow queue is off, so it can only launch now.", blockers: blockersOf(node), add: flowOn ? { ok: false, why: "The flow queue is not enabled." } : NO_ADD_OFF };
  }
  const q = l.queue.get(key);
  if (q) {
    const holds = runHolds(v);
    const run = holds.get(key);
    if (run) return { state: "held", word: "In a run", line: `Ready, but held by ${run}, so the ordinary queue passes over it.`, blockers: [], add: { ok: false, why: "Already in the queue." } };
    const free = v.queue.filter((i) => !holds.has(refKey(issueId(i))));
    const at = free.findIndex((i) => refKey(issueId(i)) === key);
    return { state: "ready", word: "Ready", line: `In the queue: ${ordinal(at + 1)} of ${free.length} ready${free.length < v.queue.length ? " outside flow runs" : ""}.`, blockers: [], add: { ok: false, why: "Already in the queue." } };
  }
  const b = l.blocked.get(key);
  if (b) {
    const bi = v.blocked[b.n]!;
    const names = bi.blockers.map((r) => `${r.repo}#${r.number}`);
    const segs = blockerSegs(bi)?.map((x) => (typeof x === "string" || "pr" in x ? x : { ...x, home: null }));
    const why = segs ? segs.map((x) => (typeof x === "string" ? x : "pr" in x ? prLinkLabel(x.pr, x.home) : refText(x.ref, null))).join("") : "waiting on other work";
    return {
      state: "blocked",
      word: "Waiting",
      line: `In the queue, but held: ${why}.`,
      ...(segs ? { lineSegs: ["In the queue, but held: ", ...segs, "."] } : {}),
      blockers: names,
      add: { ok: false, why: "Already in the queue." },
    };
  }
  if (l.skipped.has(key)) return { state: "skipped", word: "Skipped", line: "In the queue, but skipped on a launch card or still open after its ticket finished. It comes back when its labels or blockers change.", blockers: [], add: { ok: false, why: "Already in the queue." } };
  if (node?.optIn) {
    const o = node.optIn;
    if (o.inFlow) return { state: "held", word: "Held", line: "Opted in, but held out of Ready, for example by its parent's open ticket.", blockers: blockersOf(node), add: { ok: false, why: "Already opted in." } };
    if (o.locked) {
      return {
        state: o.locked === UNCOVERED_LOCK ? "uncovered" : "locked",
        word: o.locked === UNCOVERED_LOCK ? "Not covered" : "Locked",
        line: `Not in the queue. ${o.locked}.`,
        blockers: blockersOf(node),
        add: { ok: false, why: `${o.locked}.` },
      };
    }
    const bl = blockersOf(node);
    if (o.on) {
      return {
        state: "locked",
        word: "Not queued",
        line: "It has the flow's opt-in label but misses its other opt-in filter, the milestone, so it is not in the queue.",
        blockers: bl,
        add: { ok: false, why: "It already has the opt-in label. Set the flow's milestone on it on GitHub to queue it." },
      };
    }
    return { state: "optedOut", word: "Not queued", line: "Not in the queue: it lacks the flow's opt-in label.", blockers: bl, add: { ok: true, why: "" } };
  }
  const covered = coveredRepos(v);
  if (node) {
    const line = covered.has(node.repo.toLowerCase()) ? "In the flow's read, but not in the queue." : `Not in the queue: the flow may not cover ${node.repo}, or its parent's ticket holds it.`;
    return { state: "held", word: "Not queued", line, blockers: blockersOf(node), add: { ok: false, why: "The flow sets no opt-in label to add." } };
  }
  const line = covered.has(repo.toLowerCase())
    ? "Not in the flow's last read: it may be closed, or newer than the read."
    : `Not in the flow's last read: the flow may not cover ${repo}, or the issue may be closed or newer than the read.`;
  return { state: "unread", word: "Not read", line, blockers: [], add: { ok: false, why: "It is not in the flow's last read. Read the flow again first." } };
}

function normal(raw: string): string {
  const t = raw.trim();
  if (!/^https?:\/\//i.test(t)) return t;
  try {
    return new URL(t).href;
  } catch {
    return t;
  }
}

export function planItem(raw: string, ctx: PlanCtx): PlanItem | null {
  const p = parseIssueRef(normal(raw));
  if (!p) return null;
  if (p.tracker !== "github") {
    return {
      key: refIdentity(normal(raw)),
      ref: raw.trim(),
      label: p.label,
      title: null,
      url: /^https?:\/\//i.test(raw.trim()) ? raw.trim() : null,
      github: false,
      state: "other",
      word: p.tracker === "jira" ? "Jira" : "GitLab",
      line: `The flow queue covers ${FLOW_FORGE.name} issues only. Launch can start a ticket for it.`,
      blockers: [],
      order: null,
      subIssues: 0,
      add: { ok: false, why: `The flow covers ${FLOW_FORGE.name} issues only.` },
      launch: { ok: false, why: "Open it in Launch." },
    };
  }
  const ref = `${p.scope}#${p.key}`;
  const key = refKey(ref);
  const v = ctx.v;
  const node = nodeById(v, ref);
  const l = lists(v);
  const fi = l.queue.get(key)?.i ?? l.blocked.get(key)?.i ?? l.skipped.get(key)?.i ?? null;
  const s = stateOf(node, ctx, p.scope, l, key);
  const order = fi ? orderLine(fi) : node ? orderLine(node) : null;
  return {
    key,
    node: node?.node,
    ref: node ? `${node.repo}#${node.number}` : ref,
    label: node ? `${node.repo}#${node.number}` : fi ? issueId(fi) : ref,
    title: node?.title ?? fi?.title ?? null,
    url: node?.url || fi?.url || `https://github.com/${p.scope}/issues/${p.key}`,
    github: true,
    ...s,
    order,
    subIssues: node?.subIssues.length ?? 0,
    launch: launchGate(node),
  };
}

export function planRefs(text: string): { refs: string[]; bad: string[] } {
  const refs: string[] = [];
  const bad: string[] = [];
  for (const raw of String(text || "").split(/\r?\n/)) {
    const line = raw.trim().replace(/\s+/g, " ");
    if (!line) continue;
    const tokens = line.split(" ").flatMap((w) => (parseIssueRef(normal(w)) ? [normal(w)] : w.split(",").filter(Boolean).map(normal)));
    if (tokens.every((t) => parseIssueRef(t))) refs.push(...tokens);
    else bad.push(line.replace(/,+$/, ""));
  }
  return { refs, bad };
}

export function candidates(v: FlowView | null): Candidate[] {
  if (!v) return [];
  const out = new Map<string, Candidate>();
  const put = (c: Candidate) => {
    if (!out.has(c.key)) out.set(c.key, c);
  };
  const fromIssue = (i: FlowIssue, where: string) => put({ key: refKey(issueId(i)), ref: issueId(i), label: issueId(i), title: i.title, where });
  (v.queue ?? []).forEach((i) => fromIssue(i, "Ready"));
  (v.blocked ?? []).forEach((i) => fromIssue(i, "Waiting"));
  (v.skipped ?? []).forEach((i) => fromIssue(i, "Skipped"));
  for (const n of v.graph?.nodes ?? []) {
    if (n.state === "closed" || !n.repo || typeof n.number !== "number") continue;
    put({ key: refKey(n.id), ref: `${n.repo}#${n.number}`, label: `${n.repo}#${n.number}`, title: n.title ?? "", where: n.ticket ? "Running" : n.optIn && !n.optIn.inFlow ? "Not queued" : "Open" });
  }
  return [...out.values()];
}

export function search(list: readonly Candidate[], text: string): Candidate[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [...list];
  return list.filter((c) => {
    const hay = `${c.label} ${c.ref} ${c.title}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export function effectOf(action: PlanAction, items: readonly PlanItem[], ctx: PlanCtx): string {
  const go = items.filter((i) => (action === "addToFlow" ? i.add.ok : i.launch.ok));
  const left = items.length - go.length;
  const skip = left ? ` ${plural(left, "picked issue")} ${left === 1 ? "stays" : "stay"} as ${left === 1 ? "it is" : "they are"}.` : "";
  if (action === "launch") {
    if (!go.length) return "Nothing picked can launch now.";
    const early = go.filter((i) => i.blockers.length || i.state === "blocked").map((i) => i.label);
    const warn = early.length ? ` ${early.join(", ")} ${early.length === 1 ? "is" : "are"} held by blockers or conflicts and ${early.length === 1 ? "launches" : "launch"} anyway.` : "";
    const room = ctx.room;
    const cap =
      room === null || room === undefined
        ? " Each takes a ticket slot, and the board refuses the rest once it is at its cap."
        : room <= 0
          ? " No ticket slot is free now, so the board will refuse these launches."
          : room < go.length
            ? ` Only ${plural(room, "ticket slot is", "ticket slots are")} free now. The planner sends them in the order picked, and the board refuses the rest.`
            : ` ${plural(room, "ticket slot is", "ticket slots are")} free now.`;
    return `Starts ${plural(go.length, "ticket")} now, one per issue, outside the queue's order, whatever the launch setting.${cap}${warn}${skip}`;
  }
  if (!go.length) return "Nothing picked can be added to the queue.";
  const launch = ctx.v?.launch ?? "ask";
  const waits = go.some((i) => i.blockers.length) ? " An issue with open blockers waits in Blocked by dependency until they close." : "";
  const then =
    launch === "auto"
      ? "Once one is ready and first in line with a flow slot free, the flow launches it on its own."
      : launch === "off"
        ? "Launch is off, so nothing starts on its own."
        : "Once one is ready and first in line with a flow slot free, a launch card asks you in Needs you.";
  return `Adds the flow's opt-in label to ${plural(go.length, "issue")} on GitHub. Each joins the queue in the flow's own order once it also meets any other opt-in filter the flow sets, such as a milestone. ${then}${waits}${skip}`;
}

export interface ItemResult {
  ok: boolean;
  text: string;
  action: PlanAction;
  retry: boolean;
}

export function itemResults(action: PlanAction, res: BulkFlowResponse): Map<string, ItemResult> {
  const out = new Map<string, ItemResult>();
  for (const r of res.results) {
    const launch = r.launch && typeof r.launch === "object" && !Array.isArray(r.launch) ? r.launch : null;
    if (!r.ok && launch?.pending === true) {
      out.set(refKey(r.issue), { ok: false, text: "Sent, but T3 has not confirmed it yet. The board keeps it reserved and sends it again, so do not launch it again.", action, retry: false });
      continue;
    }
    const text = r.ok
      ? action === "launch"
        ? "Launched."
        : r.status === "unchanged"
          ? "Already had the opt-in label."
          : "Added the opt-in label."
      : `${r.permission ? "[permission] " : ""}${r.error || r.status}`;
    out.set(refKey(r.issue), { ok: r.ok, text, action, retry: !r.ok });
  }
  return out;
}

export interface RunPick {
  key: string;
  target: GraphRunTarget;
  name: string;
  say: string;
  title: string;
  where: string;
  open: RunView | null;
}

const listed = (xs: readonly string[]) => (xs.length < 2 ? (xs[0] ?? "") : `${xs.slice(0, -1).join(", ")} and ${xs[xs.length - 1]}`);

function epicKey(ref: string): string {
  const p = parseIssueRef(normal(ref));
  return p?.tracker === "github" ? refKey(`${p.scope}#${p.key}`) : refKey(ref.trim());
}

export function sameTarget(a: RunTarget, b: RunTarget): boolean {
  if (a.kind === "lane") return b.kind === "lane" && a.lane.trim() === b.lane.trim();
  if (a.kind === "map") return b.kind === "map" && a.site === b.site && a.key.toUpperCase() === b.key.toUpperCase();
  return b.kind === "epic" && epicKey(a.epic) === epicKey(b.epic);
}

export function openRunFor(v: FlowView | null, t: RunTarget): RunView | null {
  return (v?.runs ?? []).find((r) => runOpen(r) && sameTarget(r.target, t)) ?? null;
}

export function runPicks(v: FlowView | null): RunPick[] {
  if (!v?.enabled) return [];
  const nodes = v.graph?.nodes ?? [];
  const openNode = (n: GraphNode | null | undefined) => !!n && n.state !== "closed" && typeof n.number === "number" && !!n.repo;
  const out: RunPick[] = [];
  const lanes = new Map<string, GraphNode[]>();
  for (const n of nodes) {
    const name = n.track.trim();
    if (!name || !openNode(n)) continue;
    const at = lanes.get(name);
    if (at) at.push(n);
    else lanes.set(name, [n]);
  }
  for (const [lane, ns] of [...lanes].sort(([a], [b]) => a.localeCompare(b))) {
    const target: GraphRunTarget = { kind: "lane", lane };
    const repos = [...new Set(ns.map((n) => n.repo))].sort();
    out.push({ key: `lane:${lane}`, target, name: `Lane ${lane}`, say: `lane ${lane}`, title: "", where: `${plural(ns.length, "open issue")} in ${listed(repos)}`, open: openRunFor(v, target) });
  }
  for (const n of nodes) {
    if (!openNode(n)) continue;
    const subs = n.subIssues.filter((id) => openNode(nodeById(v, id)));
    if (!subs.length) continue;
    const epic = `${n.repo}#${n.number}`;
    const target: GraphRunTarget = { kind: "epic", epic };
    out.push({ key: `epic:${refKey(epic)}`, target, name: `Epic ${epic}`, say: `epic ${epic}`, title: n.title ?? "", where: plural(subs.length, "open sub-issue"), open: openRunFor(v, target) });
  }
  return out;
}

export function epicPick(picks: readonly RunPick[], ref: string): RunPick | null {
  return picks.find((p) => p.target.kind === "epic" && refKey(p.target.epic) === refKey(ref)) ?? null;
}

export function laneNamed(picks: readonly RunPick[], text: string): RunPick | null {
  const want = text.trim();
  if (!want) return null;
  const lanes = picks.filter((p) => p.target.kind === "lane");
  const exact = lanes.find((p) => p.target.kind === "lane" && p.target.lane === want);
  if (exact) return exact;
  const loose = lanes.filter((p) => p.target.kind === "lane" && p.target.lane.toLowerCase() === want.toLowerCase());
  return loose.length === 1 ? loose[0]! : null;
}

export function searchRuns(picks: readonly RunPick[], text: string, refs: readonly string[]): RunPick[] {
  const keys = new Set(refs.flatMap((r) => {
    const p = parseIssueRef(normal(r));
    return p?.tracker === "github" ? [refKey(`${p.scope}#${p.key}`)] : [];
  }));
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [...picks];
  return picks.filter((p) => {
    if (p.target.kind === "epic" && keys.has(refKey(p.target.epic))) return true;
    const hay = `${p.name} ${p.title} ${p.where}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}
