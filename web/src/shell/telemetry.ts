import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { FLOW_FORGE } from "../forge";
import { age } from "../panes/needs";
import { ticketsOf } from "../panes/tickets";
import type { Connection } from "../store/store";
import { hmAt, stamp, viewerZone } from "./time";

export type Tone = "ok" | "warn" | "bad" | "info" | "idle";

export interface ConnectionView {
  tone: Tone;
  short: string;
  facts: string;
  title: string;
}

interface Watcher {
  alive?: boolean;
  lastPass?: string | null;
  lastPassAt?: string | null;
}

interface ServiceLike {
  t3?: { connected?: boolean; lastError?: string | null };
  watcher?: Watcher;
  tokenExpiresAt?: string | null;
  tokenExpiresIso?: string | null;
}

export function connectionView(connection: Connection, board: BoardState | null, boardAt: number | null, now: number): ConnectionView {
  if (connection === "auth") return { tone: "bad", short: "Signed out", facts: "Signed out", title: "Signed out" };
  if (connection === "connecting" || (connection === "offline" && !board)) {
    const short = connection === "offline" ? "Offline, reconnecting" : "Connecting";
    return { tone: connection === "offline" ? "bad" : "info", short, facts: short, title: short };
  }
  if (connection === "offline") {
    const when = boardAt ? hmAt(boardAt) : "";
    const title = `Disconnected. Reconnecting${when ? `; showing data from ${when}` : ""}.`;
    return { tone: "bad", short: "Offline, reconnecting", facts: when ? `Data from ${when}` : "Offline, reconnecting", title };
  }
  const svc = (board?.service ?? {}) as ServiceLike;
  const parts: string[] = [];
  let tone: Tone = "ok";
  if (svc.t3?.connected === false) {
    tone = "bad";
    parts.push(`T3 not connected${svc.t3.lastError ? `: ${svc.t3.lastError}` : ""}`);
  } else if (svc.t3) {
    parts.push("T3 connected");
  }
  const w = svc.watcher;
  const passAt = w?.lastPassAt ?? "";
  const dated = Number.isFinite(Date.parse(passAt));
  const pass = dated ? age(passAt, now) : (w?.lastPass ?? "");
  const ago = dated ? (pass === "now" ? "just now" : pass ? `${pass} ago` : "") : pass;
  if (w && w.alive === false) {
    if (tone === "ok") tone = "warn";
    parts.push(`checks stopped${ago ? ` ${ago}` : ""}`);
  } else if (ago) {
    parts.push(`checked ${ago}`);
  }
  const short = tone === "ok" ? "Live" : tone === "warn" ? "Checks stopped" : "T3 not connected";
  const tips = [parts.join(" · ")];
  if (dated) tips.push(`Last check ${stamp(passAt) ?? w?.lastPass ?? passAt}`);
  else if (w?.lastPass) tips.push(`Last check ${w.lastPass}`);
  if (svc.tokenExpiresIso || svc.tokenExpiresAt) tips.push(`T3 token expires ${stamp(svc.tokenExpiresIso) ?? svc.tokenExpiresAt ?? ""}`);
  const zone = viewerZone(now);
  if (zone) tips.push(`Times are ${zone}`);
  return { tone, short, facts: parts.join(" · ") || short, title: tips.filter(Boolean).join(". ") };
}

export type Budget = "execution" | "ticket";

export interface SlotsView {
  active: { used: number; cap: number; free: number };
  open: { used: number; cap: number; free: number };
  running: number;
  issues: number;
  full: Budget[];
  maxTickets: number | null;
  label: string;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export function slotsOf(board: BoardState): SlotsView {
  const c = board.capacity;
  const active = { used: c.activeWorkUsed, cap: c.activeWorkCap, free: c.activeWorkFree };
  const open = { used: c.slotsUsed, cap: c.slotsCap, free: c.slotsFree };
  const running = c.activeRunningWorkers;
  const full = [active.used >= active.cap ? ("execution" as const) : null, open.used >= open.cap ? ("ticket" as const) : null].filter(
    (x): x is Budget => x !== null,
  );
  const exec = `${active.used} of ${active.cap} execution slots used${full.includes("execution") ? ", full" : ""}`;
  const cap = full.includes("ticket") ? `, ticket cap full at ${open.used} of ${open.cap} open tickets` : "";
  const label = `Capacity: ${exec}, ${plural(running, "worker")} running${cap}`;
  const issues = ticketsOf(board.tree).filter((t) => !t.done).length;
  return { active, open, running, issues, full, maxTickets: board.flowMaxTickets ?? null, label };
}

export interface WaitingView {
  person: number;
  dep: number | null;
  slot: number | null;
  flowUnknown: boolean;
}

function holdsOnWork(b: BlockedIssue): boolean {
  return b.external || b.moreBlockers || [b.blockers, b.unresolved, b.prStack, b.fileConflicts, b.openPrs].some((x) => (x?.length ?? 0) > 0);
}

export function waitingOf(board: BoardState, flow: FlowView | null, snoozed = 0): WaitingView {
  const c = board.capacity;
  const offers = c.waitingPersonLaunchOffers;
  const person = Math.max(0, c.waitingPersonOpenTickets + offers - snoozed);
  const v = board.flow && flow?.enabled ? flow : null;
  if (!v) return { person, dep: null, slot: null, flowUnknown: board.flow };
  const w = v.waitingByCause;
  return {
    person,
    flowUnknown: false,
    dep: w ? w.dependency : (v.blocked ?? []).filter(holdsOnWork).length,
    slot: w ? w.slot : Math.max(0, (v.queue ?? []).length - offers),
  };
}

const WAIT_WORD = { person: "person", dep: "dep", slot: "slot" } as const;
export const WAIT_SPOKEN = { person: "a person", dep: "a dependency in the flow queue", slot: "a flow launch" } as const;
const WAIT_TIP = {
  person: "person: open board cards that wait on you, flow launch offers included",
  dep: `dep: flow queue issues held by other work (an open or unresolved blocker, a blocker list ${FLOW_FORGE.name} cut short, blocked: external, a stacked PR, an open PR or a file conflict), not every unstarted issue in the dependency graph`,
  slot: "slot: ready flow queue issues minus the open flow launch offers, never below zero",
} as const;

export interface WaitPart {
  key: keyof typeof WAIT_WORD;
  n: number;
  word: string;
}

export function waitParts(w: WaitingView, all = false): { parts: WaitPart[]; label: string; title: string } | null {
  const known = (["person", "dep", "slot"] as const).flatMap((key): WaitPart[] => {
    const n = w[key];
    return n === null ? [] : [{ key, n, word: WAIT_WORD[key] }];
  });
  const parts = all ? known : known.filter((p) => p.n > 0);
  if (!parts.length) return null;
  return {
    parts,
    label: `Waiting: ${parts.map((p) => `${p.n} on ${WAIT_SPOKEN[p.key]}`).join(", ")}`,
    title: parts.map((p) => WAIT_TIP[p.key]).join("\n"),
  };
}
