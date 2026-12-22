import type { BulkFlowResponse } from "../api/generated/BulkFlowResponse";
import type { BoardState } from "../api/generated/BoardState";
import type { GraphRunTarget } from "../api/board";
import type { FlowCapacity } from "../api/generated/FlowCapacity";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { RunTarget } from "../api/generated/RunTarget";
import type { RunView } from "../api/generated/RunView";
import { FLOW_FORGE } from "../forge";
import { roomOf, type Room } from "../launch/manifest";
import { parseIssueRef, refIdentity } from "../launch/refs";
import type { LeadTone } from "../layout/Lead";
import { taskTitle } from "./glanceBrief";
import type { MarkState } from "./Mark";
import { refKey } from "./needs";
import { blockerSegs, capacityOf, dueOf, issueId, nodeById, prLinkLabel, refText, runName, runOpen, type Seg } from "./queue";
import { cardsByThread, issueRef, rowState, ticketsOf, type RowState } from "./tickets";

export type PlanAction = "addToFlow" | "launch";

export type PlanState = "ready" | "blocked" | "skipped" | "held" | "optedOut" | "locked" | "running" | "closed" | "uncovered" | "unread" | "noFlow" | "other";

export type CandidateGroup = "ready" | "addable" | "waiting" | "running";

export type DetailTone = "normal" | "warn" | "bad" | "need" | "run";

export interface Gate {
  ok: boolean;
  why: string;
  short?: string;
}

export interface JoinHold {
  kind: "blocked" | "parent" | "maybe";
  text: string;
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
  moreBlockers?: boolean;
  order: string | null;
  subIssues: number;
  queueAt?: number | null;
  queueTotal?: number | null;
  predictedAt?: number | null;
  predictedTotal?: number | null;
  liveMark?: MarkState;
  liveWord?: string;
  hard?: boolean;
  hold?: JoinHold | null;
  add: Gate;
  launch: Gate;
}

export interface PlanCtx {
  flowOn: boolean;
  v: FlowView | null;
  room?: number | null;
  board?: Pick<BoardState, "tree" | "cards" | "capacity"> | null;
}

export interface Candidate {
  key: string;
  ref: string;
  label: string;
  shortLabel: string;
  title: string;
  where: string;
  group: CandidateGroup;
  mark: MarkState;
  rank: number | null;
  detail: string;
  detailTone: DetailTone;
  priority: string | null;
  due: string | null;
  canAdd: boolean;
  canLaunch: boolean;
}

export const UNCOVERED_LOCK = "The flow does not cover this repository";

const PRIORITIES = ["high", "medium", "low"] as const;

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const ordinal = (n: number) => {
  const t = n % 100;
  const s = t >= 11 && t <= 13 ? "th" : (["th", "st", "nd", "rd"][n % 10] ?? "th");
  return `${n}${s}`;
};

const prioRank = (p: string | null | undefined): number => {
  const i = p ? PRIORITIES.indexOf(p.toLowerCase() as (typeof PRIORITIES)[number]) : -1;
  return i === -1 ? PRIORITIES.length : i;
};

interface OrderKey {
  priority: string | null;
  milestone: FlowIssue["milestone"];
  createdAt?: string | null;
  repo: string;
  number: number;
}

const byBytes = (a: string, b: string): number => (a < b ? -1 : a > b ? 1 : 0);

export function compareQueueOrder(a: OrderKey, b: OrderKey): number {
  const da = a.milestone?.dueOn ?? null;
  const db = b.milestone?.dueOn ?? null;
  return (
    prioRank(a.priority) - prioRank(b.priority) ||
    (da && db ? byBytes(da, db) : da ? -1 : db ? 1 : 0) ||
    byBytes(a.createdAt ?? "", b.createdAt ?? "") ||
    byBytes(a.repo.toLowerCase(), b.repo.toLowerCase()) ||
    a.number - b.number
  );
}

const LIVE_STATE: Readonly<Record<RowState, readonly [MarkState, string, DetailTone]>> = {
  blocked: ["fail", "Blocked on you", "bad"],
  fail: ["fail", "Failed", "bad"],
  need: ["need", "Needs you", "need"],
  run: ["run", "Running", "run"],
  launch: ["launch", "Launching", "run"],
  wait: ["wait", "Waiting", "normal"],
  pause: ["pause", "Paused", "normal"],
  idle: ["idle", "Idle", "normal"],
  done: ["done", "Finished", "normal"],
};

function ticketIndex(board: Pick<BoardState, "tree" | "cards"> | null | undefined) {
  const byRef = new Map<string, readonly [MarkState, string, DetailTone]>();
  if (!board) return byRef;
  const cards = cardsByThread(board.cards ?? []);
  for (const t of ticketsOf(board.tree ?? [])) {
    if (t.done) continue;
    const theirs = (t.thread && cards.get(t.thread)) || [];
    const rs = rowState(t, theirs);
    let entry = LIVE_STATE[rs];
    if (rs === "need" && theirs.some((c) => c.kind === "gate")) entry = ["need", "Merge gate", "need"];
    const r = issueRef(t) || t.issue;
    if (r) byRef.set(refKey(r), entry);
  }
  return byRef;
}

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

export function flowModeLabel({ flowOn, v }: Pick<PlanCtx, "flowOn" | "v">): string {
  if (!flowOn) return "Flow off";
  if (!v) return "Reading flow";
  if (!v.enabled) return "Queue off";
  if (v.launch === "auto") return "Auto launch";
  if (v.launch === "off") return "Launch off";
  return "Ask to launch";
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
  const due = dueOf(p);
  return [p.priority ? `priority ${p.priority}` : "", due ? `milestone ${due}` : "", p.createdAt ? `opened ${p.createdAt.slice(0, 10)}` : ""].filter(Boolean).join(" · ");
}

export function predictedPlace(v: FlowView | null, node: GraphNode | null, extra: readonly OrderKey[] = []): { place: number; total: number } | null {
  if (!v?.enabled || !node?.createdAt || !node.repo || typeof node.number !== "number") return null;
  const holds = runHolds(v);
  const free = v.queue.filter((i) => !holds.has(refKey(issueId(i))));
  const self: OrderKey = { priority: node.priority, milestone: node.milestone, createdAt: node.createdAt, repo: node.repo, number: node.number };
  const others = extra.filter((e) => !(e.repo.toLowerCase() === self.repo.toLowerCase() && e.number === self.number));
  const all: OrderKey[] = [...free, ...others, self];
  all.sort(compareQueueOrder);
  const at = all.findIndex((x) => x.repo.toLowerCase() === self.repo.toLowerCase() && x.number === self.number);
  return at >= 0 ? { place: at + 1, total: all.length } : null;
}

function joinHolds(v: FlowView): (node: GraphNode) => JoinHold | null {
  const nodes = v.graph?.nodes ?? [];
  const byKey = new Map(nodes.map((n) => [refKey(n.id), n] as const));
  const ambiguous = repoNames(v);
  const short = (id: string) => shortIssueId(id, ambiguous);
  const stacked = new Map<string, string>();
  const conflicts = new Map<string, string>();
  for (const e of v.graph?.edges ?? []) {
    const [from, to] = [refKey(e.from), refKey(e.to)];
    if (e.kind === "prStack" && byKey.get(to)?.state !== "closed") stacked.set(from, e.to);
    if (e.kind !== "fileConflict") continue;
    if (byKey.get(to)?.ticket) conflicts.set(from, e.to);
    if (byKey.get(from)?.ticket) conflicts.set(to, e.from);
  }
  const inFlow = [...(v.queue ?? []), ...(v.blocked ?? []), ...(v.skipped ?? [])].map((i) => i.milestone?.title ?? "");
  const shared = inFlow[0] && inFlow.every((t) => t.toLowerCase() === inFlow[0]!.toLowerCase()) ? inFlow[0] : "";
  const filtered = nodes.some((n) => n.optIn?.on && !n.optIn.inFlow && !n.optIn.locked);
  const wants = shared && (filtered || inFlow.length > 1) ? `milestone ${shared}` : filtered && !inFlow.length ? "the flow's milestone" : "";

  return (node) => {
    const key = refKey(node.id);
    const bl = openBlockersOf(node, nodes);
    const more = node.moreBlockers ? " and more" : "";
    if (bl.length) return { kind: "blocked", text: `Blocked by ${bl.slice(0, 2).map(short).join(", ")}${bl.length > 2 ? ` +${bl.length - 2}` : ""}${more}` };
    if (more) return { kind: "blocked", text: `Blocked by more than ${FLOW_FORGE.name} lists` };
    const base = stacked.get(key);
    if (base) return { kind: "blocked", text: `Stacked on ${short(base)}` };
    if (node.labels.some((l) => l.trim().toLowerCase() === "blocked")) return { kind: "blocked", text: "Labelled blocked" };
    if (node.warnings.some((w) => w.kind === "unresolved" && w.role === "blocker")) return { kind: "blocked", text: "Names a blocker the flow cannot find" };
    if (node.parent && byKey.get(refKey(node.parent))?.ticket) return { kind: "parent", text: "Held while its parent's ticket is open" };
    const clash = conflicts.get(key);
    if (clash) return { kind: "maybe", text: `May wait on a file conflict with ${short(clash)}` };
    if (wants && (!shared || node.milestone?.title.toLowerCase() !== shared.toLowerCase())) return { kind: "maybe", text: `${filtered && shared ? "Also needs" : "May also need"} ${wants}` };
    return null;
  };
}

const NO_ADD_OFF: Gate = { ok: false, why: "The flow queue is off." };

function launchGate(node: GraphNode | null): Gate {
  if (node?.state === "closed") return { ok: false, why: "It is closed." };
  if (node?.ticket) return { ok: false, why: "A ticket is already open for it." };
  return { ok: true, why: "" };
}

function openBlockersOf(node: GraphNode | null, nodes: readonly GraphNode[]): string[] {
  if (!node) return [];
  return node.blockedBy.filter((b) => nodes.find((x) => refKey(x.id) === refKey(b))?.state !== "closed");
}

const isHard = (b: FlowView["blocked"][number]): boolean => b.blockers.length > 0 || (b.fileConflicts?.length ?? 0) > 0 || b.external;

function stateOf(node: GraphNode | null, ctx: PlanCtx, repo: string, l: ReturnType<typeof lists>, key: string): Omit<PlanItem, "key" | "ref" | "label" | "title" | "url" | "github" | "launch" | "order" | "subIssues"> {
  const { flowOn, v } = ctx;
  const nodes = v?.graph?.nodes ?? [];
  const blockersOf = (n: GraphNode | null) => openBlockersOf(n, nodes);
  if (node?.state === "closed") return { state: "closed", word: "Closed", line: "Closed, so it stays out of the flow.", blockers: [], add: { ok: false, why: "Closed issues stay out of the flow." } };
  if (node?.ticket) {
    const live = ticketIndex(ctx.board).get(key);
    return {
      state: "running",
      word: live?.[1] ?? "Running",
      ...(live ? { liveMark: live[0], liveWord: live[1] } : {}),
      line: "A ticket is already open for it.",
      blockers: [],
      add: { ok: false, why: "A ticket is open for it." },
    };
  }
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
    return {
      state: "ready",
      word: "Ready",
      queueAt: at + 1,
      queueTotal: free.length,
      line: `In the queue: ${ordinal(at + 1)} of ${free.length} ready${free.length < v.queue.length ? " outside flow runs" : ""}.`,
      blockers: [],
      add: { ok: false, why: "Already in the queue." },
    };
  }
  const b = l.blocked.get(key);
  if (b) {
    const bi = v.blocked[b.n]!;
    const names = bi.blockers.map((r) => `${r.repo}#${r.number}`);
    const ambiguous = repoNames(v);
    const segs = blockerSegs(bi)?.map((x) => (typeof x === "string" || "pr" in x ? x : { ...x, ref: { ...x.ref, label: x.ref.repo ? shortRef(x.ref.repo, x.ref.number, ambiguous) : x.ref.label }, home: null }));
    const why = segs ? segs.map((x) => (typeof x === "string" ? x : "pr" in x ? prLinkLabel(x.pr, x.home) : refText(x.ref, null))).join("") : "waiting on other work";
    return {
      state: "blocked",
      word: "Waiting",
      line: `In the queue, but held: ${why}.`,
      ...(segs ? { lineSegs: ["In the queue, but held: ", ...segs, "."] } : {}),
      hard: isHard(bi),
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
    const hold = joinHolds(v)(node);
    const pred = hold ? null : predictedPlace(v, node);
    return {
      state: "optedOut",
      word: "Not queued",
      hold,
      ...(pred ? { predictedAt: pred.place, predictedTotal: pred.total } : {}),
      line: "Not in the queue: it lacks the flow's opt-in label.",
      blockers: bl,
      add: { ok: true, why: "" },
    };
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
    moreBlockers: !!node?.moreBlockers,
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

function repoNames(v: FlowView): Set<string> {
  const byBase = new Map<string, Set<string>>();
  const add = (repo: string) => {
    const base = repo.slice(repo.lastIndexOf("/") + 1).toLowerCase();
    const s = byBase.get(base) ?? new Set<string>();
    s.add(repo.toLowerCase());
    byBase.set(base, s);
  };
  for (const i of [...(v.queue ?? []), ...(v.blocked ?? []), ...(v.skipped ?? [])]) add(i.repo);
  for (const n of v.graph?.nodes ?? []) if (n.repo) add(n.repo);
  const ambiguous = new Set<string>();
  for (const [base, repos] of byBase) if (repos.size > 1) ambiguous.add(base);
  return ambiguous;
}

function shortRef(repo: string, number: number, ambiguous: ReadonlySet<string>): string {
  const slash = repo.lastIndexOf("/");
  const base = slash >= 0 ? repo.slice(slash + 1) : repo;
  return ambiguous.has(base.toLowerCase()) ? `${repo}#${number}` : `${base}#${number}`;
}

function shortIssueId(id: string, ambiguous: ReadonlySet<string>): string {
  const hash = id.indexOf("#");
  if (hash < 0) return id;
  const repo = id.slice(0, hash);
  const num = Number(id.slice(hash + 1));
  return Number.isFinite(num) ? shortRef(repo, num, ambiguous) : id;
}

export function candidates(v: FlowView | null, board?: Pick<BoardState, "tree" | "cards"> | null): Candidate[] {
  if (!v) return [];
  const out = new Map<string, Candidate>();
  const put = (c: Candidate) => {
    if (!out.has(c.key)) out.set(c.key, c);
  };
  const ambiguous = repoNames(v);
  const holds = runHolds(v);
  const live = ticketIndex(board);
  const nodes = v.graph?.nodes ?? [];
  const holdOf = joinHolds(v);
  let rank = 0;

  for (const i of v.queue ?? []) {
    const key = refKey(issueId(i));
    const held = holds.get(key);
    const due = dueOf(i);
    if (held) {
      put({
        key,
        ref: issueId(i),
        label: issueId(i),
        shortLabel: shortRef(i.repo, i.number, ambiguous),
        title: taskTitle(i.title),
        where: "Ready",
        group: "waiting",
        mark: held.includes("paused") ? "pause" : "wait",
        rank: null,
        detail: `Held by ${held}`,
        detailTone: "warn",
        priority: i.priority,
        due,
        canAdd: false,
        canLaunch: true,
      });
    } else {
      rank += 1;
      const meta = [i.priority ? `${i.priority} priority` : "", due ? due : ""].filter(Boolean).join(" · ");
      put({
        key,
        ref: issueId(i),
        label: issueId(i),
        shortLabel: shortRef(i.repo, i.number, ambiguous),
        title: taskTitle(i.title),
        where: "Ready",
        group: "ready",
        mark: "pr-green",
        rank,
        detail: meta,
        detailTone: "normal",
        priority: i.priority,
        due,
        canAdd: false,
        canLaunch: true,
      });
    }
  }

  for (const b of v.blocked ?? []) {
    const key = refKey(issueId(b));
    const segs = blockerSegs(b)?.map((x) => (typeof x === "string" || "pr" in x ? x : { ...x, home: null }));
    const why = segs
      ? segs.map((x) => (typeof x === "string" ? x : "pr" in x ? prLinkLabel(x.pr, x.home) : refText(x.ref, null))).join("")
      : "waiting on other work";
    const cap = why.charAt(0).toUpperCase() + why.slice(1);
    const hasHard = isHard(b);
    put({
      key,
      ref: issueId(b),
      label: issueId(b),
      shortLabel: shortRef(b.repo, b.number, ambiguous),
      title: taskTitle(b.title),
      where: "Waiting",
      group: "waiting",
      mark: hasHard ? "fail" : "wait",
      rank: null,
      detail: cap,
      detailTone: hasHard ? "bad" : "warn",
      priority: b.priority,
      due: dueOf(b),
      canAdd: false,
      canLaunch: true,
    });
  }

  for (const s of v.skipped ?? []) {
    const key = refKey(issueId(s));
    put({
      key,
      ref: issueId(s),
      label: issueId(s),
      shortLabel: shortRef(s.repo, s.number, ambiguous),
      title: taskTitle(s.title),
      where: "Skipped",
      group: "waiting",
      mark: "idle",
      rank: null,
      detail: "Skipped on launch card",
      detailTone: "normal",
      priority: s.priority,
      due: dueOf(s),
      canAdd: false,
      canLaunch: true,
    });
  }

  for (const n of nodes) {
    if (n.state === "closed" || !n.repo || typeof n.number !== "number") continue;
    const key = refKey(n.id);
    if (out.has(key)) continue;
    const ref = `${n.repo}#${n.number}`;
    const short = shortRef(n.repo, n.number, ambiguous);
    const title = taskTitle(n.title ?? "");
    const due = dueOf(n);
    if (n.ticket) {
      const st = live.get(key) ?? (n.ticket.status === "launching" ? (["launch", "Launching", "run"] as const) : (["run", "Running", "run"] as const));
      put({
        key,
        ref,
        label: ref,
        shortLabel: short,
        title,
        where: "Running",
        group: "running",
        mark: st[0],
        rank: null,
        detail: st[1],
        detailTone: st[2],
        priority: n.priority,
        due,
        canAdd: false,
        canLaunch: false,
      });
      continue;
    }
    const bl = openBlockersOf(n, nodes);
    const o = n.optIn;
    if (o && !o.inFlow) {
      if (o.locked) {
        put({
          key,
          ref,
          label: ref,
          shortLabel: short,
          title,
          where: "Not queued",
          group: "addable",
          mark: o.locked === UNCOVERED_LOCK ? "external" : "idle",
          rank: null,
          detail: o.locked === UNCOVERED_LOCK ? "Outside flow repos · launch now only" : `${o.locked}`,
          detailTone: "normal",
          priority: n.priority,
          due,
          canAdd: false,
          canLaunch: true,
        });
      } else if (o.on) {
        put({
          key,
          ref,
          label: ref,
          shortLabel: short,
          title,
          where: "Not queued",
          group: "addable",
          mark: "wait",
          rank: null,
          detail: "Has label, missing milestone",
          detailTone: "warn",
          priority: n.priority,
          due,
          canAdd: false,
          canLaunch: true,
        });
      } else {
        const hold = holdOf(n);
        const pred = hold ? null : predictedPlace(v, n);
        const stuck = hold?.kind === "blocked";
        const detail = hold?.text ?? (pred ? `Joins queue #${pred.place}${n.priority ? ` · ${n.priority}` : ""}` : "Can join queue");
        put({
          key,
          ref,
          label: ref,
          shortLabel: short,
          title,
          where: "Not queued",
          group: "addable",
          mark: bl.length ? "fail" : stuck ? "wait" : "idle",
          rank: pred?.place ?? null,
          detail,
          detailTone: bl.length ? "bad" : hold ? "warn" : "normal",
          priority: n.priority,
          due,
          canAdd: true,
          canLaunch: true,
        });
      }
      continue;
    }
    const detail = bl.length
      ? `Blocked by ${bl.slice(0, 2).map((b) => shortIssueId(b, ambiguous)).join(", ")}${bl.length > 2 ? ` +${bl.length - 2}` : ""}`
      : o?.inFlow
        ? "Held out of Ready"
        : "Not in queue";
    put({
      key,
      ref,
      label: ref,
      shortLabel: short,
      title,
      where: "Open",
      group: bl.length ? "waiting" : "addable",
      mark: bl.length ? "fail" : "idle",
      rank: null,
      detail,
      detailTone: bl.length ? "bad" : "normal",
      priority: n.priority,
      due,
      canAdd: false,
      canLaunch: true,
    });
  }
  return [...out.values()];
}

export function search(list: readonly Candidate[], text: string): Candidate[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [...list];
  return list.filter((c) => {
    const hay = `${c.label} ${c.ref} ${c.shortLabel} ${c.title} ${c.detail}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export interface RunningTally {
  total: number;
  parts: readonly { key: string; mark: MarkState; text: string }[];
}

const TALLY: readonly (readonly [string, MarkState, string, readonly MarkState[]])[] = [
  ["blocked", "fail", "blocked", ["fail"]],
  ["need", "need", "need you", ["need"]],
  ["active", "run", "active", ["run", "launch"]],
  ["paused", "pause", "paused", ["pause"]],
  ["waiting", "wait", "waiting", ["wait"]],
];

export function runningTally(rows: readonly Candidate[]): RunningTally {
  const known = TALLY.map(([key, mark, word, marks]) => ({ key, mark, word, n: rows.filter((r) => marks.includes(r.mark)).length }));
  const rest = rows.length - known.reduce((sum, k) => sum + k.n, 0);
  return { total: rows.length, parts: [...known, { key: "idle", mark: "idle" as const, word: "idle", n: rest }].filter((k) => k.n).map(({ key, mark, word, n }) => ({ key, mark, text: `${n} ${word}` })) };
}

const slotWait = (cap: FlowCapacity): string => (cap.heldBy === "tickets" ? "ticket" : cap.heldBy === "execution" ? "worker" : "flow");

export function readyHeaderWhy(v: FlowView | null): string {
  if (!v?.enabled) return "";
  const cap = capacityOf(v);
  if (v.launch === "off") return "Manual launch only";
  if (!cap.free) return `Waiting for a ${slotWait(cap)} slot`;
  return v.launch === "auto" ? "Auto-launches in order" : "Asks in Needs you in order";
}

export interface ActionForecast {
  count: number;
  summary: string;
  warning: string | null;
  warnTone: "warn" | "bad" | null;
  offReason: string | null;
}

export interface PlanForecast {
  lead: { tone: LeadTone; focus: string; rest: string; sub: string };
  room: Room | null;
  seatsStarts: number;
  flowCap: FlowCapacity | null;
  add: ActionForecast;
  launch: ActionForecast;
}

const passesWait = (c: FlowCapacity, room: Room | null): boolean => !c.free && c.heldBy !== "tickets" && !(c.tickets.cap > 0 && !c.tickets.free) && room?.free !== 0;

function shortSkip(items: readonly PlanItem[], v: FlowView | null, flowCap: FlowCapacity | null, room: Room | null): string {
  if (!v?.enabled) return "Starts a ticket at once";
  if (v.launch === "off") return "Starts while flow launch is off";
  const picked = new Set(items.map((i) => i.key));
  const holds = runHolds(v);
  const line = v.queue.filter((i) => !holds.has(refKey(issueId(i))));
  const passed = line.findIndex((i) => !picked.has(refKey(issueId(i))));
  const last = Math.max(...items.map((i) => (i.queueAt ? i.queueAt - 1 : Infinity)));
  if (passed >= 0 && passed < last) return `Skips ahead of #${passed + 1} (${shortRef(line[passed]!.repo, line[passed]!.number, repoNames(v))})`;
  if (flowCap && passesWait(flowCap, room)) return `Skips the wait for a ${slotWait(flowCap)} slot`;
  return v.launch === "ask" ? "Starts with no launch card" : "Starts ahead of auto-launch";
}

function shortOffReason(items: readonly PlanItem[], action: PlanAction, ctx: PlanCtx): string {
  if (!items.length) {
    if (action === "addToFlow") {
      if (!ctx.flowOn || !ctx.v?.enabled) return "Flow queue is off";
      if (optInRule(ctx.v) === "none") return "Covered repos auto-join the queue";
      if (optInRule(ctx.v) === "fixed") return "Opt-in is set on GitHub";
      return "Pick an unqueued issue to add";
    }
    const r = roomOf(ctx.board?.capacity);
    if (r && r.free === 0) return "No ticket slot free right now";
    return "Pick any open issue to start now";
  }
  const reasons = [...new Set(items.map((i) => (action === "addToFlow" ? i.add : i.launch)).map((g) => g.short ?? g.why).filter(Boolean))];
  if (reasons.length === 1) return reasons[0]!.replace(/\.$/, "");
  return action === "addToFlow" ? "None of these can join the queue" : "None of these can launch now";
}

export const heldUp = (i: Pick<PlanItem, "blockers" | "state" | "hold">): boolean => i.blockers.length > 0 || i.state === "blocked" || (!!i.hold && i.hold.kind !== "maybe");

export function planForecast(items: readonly PlanItem[], ctx: PlanCtx): PlanForecast {
  const room = roomOf(ctx.board?.capacity) ?? (typeof ctx.room === "number" ? { used: 0, cap: ctx.room, free: Math.max(0, ctx.room), slots: null } : null);
  const flowCap = ctx.flowOn && ctx.v?.enabled ? capacityOf(ctx.v) : null;
  const addItems = items.filter((i) => i.github && i.add.ok);
  const launchItems = items.filter((i) => i.github && i.launch.ok);
  const addN = addItems.length;
  const launchN = launchItems.length;

  let addForecast: ActionForecast;
  if (addN > 0) {
    const clear = addItems.filter((i) => !i.hold).flatMap((i) => nodeById(ctx.v, i.ref) ?? []);
    const extraKeys: OrderKey[] = clear.map((n) => ({ priority: n.priority, milestone: n.milestone, createdAt: n.createdAt, repo: n.repo, number: n.number }));
    const places = clear.flatMap((n) => predictedPlace(ctx.v, n, extraKeys)?.place ?? []).map((p) => `#${p}`);
    const held = addItems.flatMap((i) => (i.hold ? [{ label: i.label, ...i.hold }] : []));
    const waits = held.filter((h) => h.kind !== "maybe");
    const placePart = places.length
      ? `joins at ${places.slice(0, 3).join(", ")}${places.length > 3 ? ` +${places.length - 3}` : ""}`
      : held.length === 1
        ? held[0]!.text.charAt(0).toLowerCase() + held[0]!.text.slice(1)
        : waits.length === addItems.length
          ? "each waits until its hold clears"
          : "joins in flow order";
    const launch = ctx.v?.launch ?? "ask";
    const full = flowCap && !flowCap.free ? ` once a ${slotWait(flowCap)} slot frees` : "";
    const thenPart = launch === "off" ? "launch is off" : `${places.length ? "" : "once ready, "}${launch === "auto" ? `auto-launches${full || " on a free slot"}` : `asks in Needs you${full}`}`;
    const stay = items.length - addN;
    const summary = [`Adds opt-in label (${placePart})`, thenPart, stay ? `${stay} ${stay === 1 ? "stays" : "stay"} as is` : ""].filter(Boolean).join(" · ");
    const late = held.length > 1 || places.length ? held : [];
    addForecast = {
      count: addN,
      summary,
      warning: late.length ? `${late.map((h) => `${h.label}: ${h.text.charAt(0).toLowerCase()}${h.text.slice(1)}`).join(". ")}.` : null,
      warnTone: late.length ? "warn" : null,
      offReason: null,
    };
  } else {
    addForecast = {
      count: 0,
      summary: "",
      warning: null,
      warnTone: null,
      offReason: shortOffReason(items, "addToFlow", ctx),
    };
  }

  let launchForecast: ActionForecast;
  if (launchN > 0) {
    const skip = shortSkip(launchItems, ctx.v, flowCap, room);
    const early = launchItems.filter(heldUp);
    const stay = items.length - launchN;
    const free = room?.free ?? null;
    const fitPart =
      free === null
        ? "takes 1 slot each"
        : free <= 0
          ? "0 slots free (will be refused)"
          : free < launchN
            ? `only ${free} of ${launchN} fit (${launchN - free} refused)`
            : `uses ${launchN} of ${free} free`;
    const summary = [skip, fitPart, stay ? `${stay} ${stay === 1 ? "stays" : "stay"} as is` : ""].filter(Boolean).join(" · ");
    const anyway = early.length ? `${early.map((i) => i.label).join(", ")} ${early.length === 1 ? "is" : "are"} on hold and ${early.length === 1 ? "launches" : "launch"} anyway.` : "";
    const refused = free !== null && free <= 0;
    const partly = !refused && free !== null && free < launchN ? `Only ${plural(free, "ticket slot")} free. Sent in picked order; the board refuses the rest.` : "";
    const warning = refused ? "No ticket slot is free now, so the board will refuse these launches." : [partly, anyway].filter(Boolean).join(" ") || null;
    const warnTone = refused ? "bad" : warning ? "warn" : null;
    launchForecast = { count: launchN, summary, warning, warnTone, offReason: null };
  } else {
    launchForecast = {
      count: 0,
      summary: "",
      warning: null,
      warnTone: null,
      offReason: shortOffReason(items, "launch", ctx),
    };
  }

  let lead: PlanForecast["lead"];
  if (!items.length) {
    const flowNote = !ctx.flowOn || !ctx.v?.enabled
      ? "Flow queue is off. Pick or type an issue to launch now."
      : flowCap && !flowCap.free
        ? `The queue waits for a ${slotWait(flowCap)} slot.${passesWait(flowCap, room) ? " Launch now skips the wait." : ""}`
        : flowCap
          ? `${flowCap.free} of ${flowCap.flow.cap} flow slots free.`
          : "Pick issues or type a reference or lane.";
    if (!room) {
      lead = { tone: "waiting", focus: "Pick issues", rest: " to plan", sub: flowNote };
    } else if (room.free > 0) {
      lead = { tone: "news", focus: `${room.free}`, rest: ` more ${room.free === 1 ? "ticket fits" : "tickets fit"}`, sub: flowNote };
    } else {
      lead = {
        tone: "blocked",
        focus: "No room",
        rest: " for another ticket",
        sub: ctx.flowOn && ctx.v?.enabled ? "Close or finish one to launch now. Queueing still works." : "Close or finish one first.",
      };
    }
  } else if (launchN > 0 && room && room.free <= 0) {
    lead = {
      tone: "blocked",
      focus: "No room",
      rest: ` to launch ${launchN}`,
      sub: addN ? `${plural(addN, "issue")} can still join the queue.` : "Close or finish a ticket first.",
    };
  } else if (launchN > 0 && addN > 0) {
    const fits = room ? Math.min(launchN, room.free) : launchN;
    lead = {
      tone: room && launchN > room.free ? "needs" : "news",
      focus: `${fits}`,
      rest: ` can launch · ${addN} can queue`,
      sub: room && launchN > room.free ? `${launchN - room.free} over the ticket limit.` : "",
    };
  } else if (launchN > 0) {
    const fits = room ? Math.min(launchN, room.free) : launchN;
    const stay = items.length - launchN;
    const bits = [
      room && launchN > room.free ? `${launchN - room.free} over the ticket limit` : "",
      stay ? `${stay} cannot launch` : "",
    ].filter(Boolean);
    lead = {
      tone: room && launchN > room.free ? "needs" : "news",
      focus: `${fits}`,
      rest: `${fits < items.length ? ` of ${items.length}` : ""} ${fits === 1 ? "starts" : "start"} now`,
      sub: bits.join(" · "),
    };
  } else if (addN > 0) {
    lead = {
      tone: "moving",
      focus: `${addN}`,
      rest: `${addN < items.length ? ` of ${items.length}` : ""} can join the queue`,
      sub: addForecast.summary,
    };
  } else {
    lead = {
      tone: "waiting",
      focus: "Nothing",
      rest: " ready to send",
      sub: launchForecast.offReason || addForecast.offReason || "Remove or adjust your picks.",
    };
  }

  const seatsStarts = room ? Math.min(launchN, room.free) : launchN;
  return { lead, room, seatsStarts, flowCap, add: addForecast, launch: launchForecast };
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
