import type { PlacedCard } from "../api/generated/PlacedCard";
import { knownCardWord, refKey, rootTail, shortRef, type FlowIndex } from "./needs";
import { routeOf } from "./prs";
import { activeSlotsOf, AD_HOC, minsText, sinceMins, ticketLive, type Dispatch, type Ticket, type TicketGroup } from "./tickets";

export type Mark = "fail" | "need" | "pause" | "adv" | "idle";

const HEALTH: Record<string, [Mark, string]> = {
  blocked_on_operator: ["fail", "Blocked on you"],
  needs_you: ["need", "Needs you"],
  stalled: ["pause", "Stalled"],
  advancing: ["adv", "Advancing"],
  idle: ["idle", "Idle"],
};

const TALLY: Record<string, string> = { idle: "idle", pause: "paused" };

export interface Counts {
  done: number;
  total: number | null;
  running: number;
  blocked: number;
  needs: number;
  idle: number;
  paused: number;
  waiting: number;
  ready: number;
  skipped: number;
}

export type Seg = "g-done" | "g-run" | "g-blk" | "g-need" | "g-stall" | "g-wait" | "g-skip";

export interface Progress {
  lead: string;
  rest: string;
  segs: [Seg, number][];
  sum: number;
}

export interface InitRow {
  id: string;
  name: string;
  meta: string;
  tag: string | null;
  mark: Mark;
  word: string;
  progress: Progress;
  keys: string[];
  slots: number;
  watchers: number;
  attention: { text: string; tone: "" | "a-blk" | "a-stall" };
  foot: boolean;
}

export interface InitContext {
  fx: FlowIndex;
  cards: readonly PlacedCard[];
  stallThresholdMins: number;
  now: number;
}

function offerOf(g: TicketGroup, ctx: InitContext): PlacedCard | null {
  if (!ctx.fx.enabled) return null;
  return (
    ctx.cards.find((c) => {
      if (!c.flow?.repo) return false;
      return ctx.fx.nodes.get(refKey(`${c.flow.repo}#${c.flow.number}`))?.initiativeId === g.id;
    }) ?? null
  );
}

function healthOf(g: TicketGroup, ctx: InitContext): { state: string; mins: number | null } {
  const has = (k: string) => g.rows.some((r) => r.st === k);
  if (has("blocked")) return { state: "blocked_on_operator", mins: null };
  if (has("need")) return { state: "needs_you", mins: null };
  const h = g.init?.health;
  if (h && HEALTH[h.state] && h.state !== "blocked_on_operator") return { state: h.state, mins: h.stalledMins ?? null };
  if (offerOf(g, ctx)) return { state: "needs_you", mins: null };
  if (g.rows.some((r) => ticketLive(r.t))) return { state: "advancing", mins: null };
  const lim = ctx.stallThresholdMins || 120;
  const ms = g.rows.map((r) => sinceMins(r.t, ctx.now)).filter((m): m is number => m !== null);
  const m = ms.length ? Math.min(...ms) : null;
  return m !== null && m >= lim ? { state: "stalled", mins: m } : { state: "idle", mins: null };
}

export function trackerOf(g: TicketGroup): string | null {
  if (g.init) return null;
  const ts = new Set(g.rows.map((r) => r.t.tracker || "github"));
  if (ts.size !== 1) return null;
  const t = [...ts][0];
  return t === "jira" ? "Jira" : t === "gitlab" ? "GitLab" : null;
}

export function countsOf(g: TicketGroup, tag: string | null): Counts {
  const p = g.init?.progress;
  if (p && !tag) {
    return {
      done: p.done || 0,
      total: typeof p.total === "number" ? p.total : null,
      running: p.running || 0,
      blocked: p.blocked || 0,
      needs: p.needsYou || 0,
      idle: p.idle || 0,
      paused: p.paused || 0,
      waiting: p.waiting || 0,
      ready: p.ready || 0,
      skipped: p.skipped || 0,
    };
  }
  const c: Counts = { done: 0, total: null, running: 0, blocked: 0, needs: 0, idle: 0, paused: 0, waiting: 0, ready: 0, skipped: 0 };
  const key: Record<string, keyof Omit<Counts, "total">> = {
    run: "running",
    launch: "running",
    blocked: "blocked",
    fail: "blocked",
    need: "needs",
    idle: "idle",
    pause: "paused",
    wait: "waiting",
  };
  for (const r of g.rows) if (!r.watcher) c[key[r.st] ?? "idle"]++;
  return c;
}

export function progressOf(g: TicketGroup, c: Counts): Progress {
  const open = g.rows.filter((r) => !r.watcher);
  const only = open.length === 1 ? open[0] : undefined;
  const route = only && !trackerOf(g) ? routeOf(only.t) : null;
  const lead = c.total !== null ? `${c.done}/${c.total} done` : route ? `Step ${route.step}/${route.of}` : `${open.length} open`;
  const parts: [number, string][] = [
    [route && c.total === null ? route.merged : 0, "merged"],
    [c.running, "running"],
    [c.blocked, "blocked"],
    [c.needs, "needs you"],
    [c.idle, "idle"],
    [c.paused, "paused"],
    [route && c.total === null ? Math.max(0, route.of - route.step) : 0, "to go"],
    [c.waiting, "waiting"],
    [c.ready, "ready"],
    [c.skipped, "skipped"],
  ];
  const rest = parts.filter(([n]) => n > 0).map(([n, w]) => `${n} ${w}`);
  const due = g.kind === "milestone" && g.init?.dueOn ? g.init.dueOn.slice(0, 10) : "";
  if (due) rest.push(`due ${due}`);
  const segs: [Seg, number][] = [
    ["g-done", c.done],
    ["g-run", c.running],
    ["g-blk", c.blocked],
    ["g-need", c.needs],
    ["g-stall", c.idle + c.paused],
    ["g-wait", c.waiting + c.ready],
    ["g-skip", c.skipped],
  ];
  return { lead, rest: rest.join(" · "), segs: segs.filter(([, n]) => n > 0), sum: segs.reduce((a, [, n]) => a + n, 0) };
}

function joinRefs(refs: string[]): string {
  return refs.map((x, i) => (i ? rootTail(refs[i - 1] ?? "", x) : shortRef(x))).join("/");
}

function attentionOf(g: TicketGroup, health: { state: string; mins: number | null }, ctx: InitContext): InitRow["attention"] {
  const facts: string[] = [];
  let tone: InitRow["attention"]["tone"] = "";
  const carded = g.rows.filter((r) => r.cards.length).sort((a, b) => Number(b.st === "blocked") - Number(a.st === "blocked"));
  for (const r of carded) {
    const first = r.cards[0];
    facts.push(`${r.t.label} ${(first ? (knownCardWord(first) ?? "card") : "card").toLowerCase()}`);
  }
  if (carded.some((r) => r.st === "blocked")) tone = "a-blk";
  if (health.state === "stalled") {
    const quiet = g.rows.filter((r) => r.st === "idle" || r.st === "pause").map((r) => r.t.issue || r.t.label);
    facts.push(`Silent ${minsText(health.mins ?? 0)}${quiet.length ? ` (${joinRefs(quiet)})` : ""} · no card`);
    tone = tone || "a-stall";
  }
  for (const i of ctx.fx.rollups.values()) {
    if (i.id === g.id) continue;
    for (const e of i.crossGroupEdgesOut ?? []) if (e.toInitiativeId === g.id) facts.push(`${shortRef(e.toIssue)} held by ${shortRef(e.fromIssue)}`);
  }
  if (health.state !== "stalled") {
    for (const r of g.rows) {
      if (r.watcher || (r.st !== "idle" && r.st !== "pause") || r.cards.length) continue;
      const m = sinceMins(r.t, ctx.now);
      facts.push(`${r.t.label} ${TALLY[r.st] ?? r.st}${m !== null ? ` ${minsText(m)}` : ""}`);
    }
  }
  if (!facts.length) for (const r of g.rows) if (!r.watcher && r.st === "run") facts.push(`${r.t.label} running`);
  return { text: [...new Set(facts)].slice(0, 2).join(" · "), tone };
}

function clashes(open: readonly Ticket[]): Set<string> {
  const owners = new Map<string, Set<string>>();
  for (const t of open) {
    const m = /^(.*)\/([^/\s]+)#\d+$/.exec(t.issue ?? "");
    if (!m) continue;
    const k = (m[2] ?? "").toLowerCase();
    const set = owners.get(k) ?? new Set<string>();
    set.add((m[1] ?? "").toLowerCase());
    owners.set(k, set);
  }
  return new Set([...owners].filter(([, o]) => o.size > 1).map(([k]) => k));
}

function keysOf(g: TicketGroup, clash: Set<string>): string[] {
  const at = (x: string): [string, number] => {
    const m = /^(.*)#(\d+)$/.exec(x);
    return m ? [(m[1] ?? "").toLowerCase(), Number(m[2])] : [x.toLowerCase(), 0];
  };
  const refs = g.rows
    .map((r) => r.t.issue || r.t.label || "")
    .filter(Boolean)
    .sort((a, b) => {
      const [ra, na] = at(a);
      const [rb, nb] = at(b);
      return ra < rb ? -1 : ra > rb ? 1 : na - nb;
    });
  const name = (x: string) => {
    const m = /([^/\s]+)#\d+$/.exec(x);
    return m && clash.has((m[1] ?? "").toLowerCase()) ? x : shortRef(x);
  };
  return refs.map((x, i) => {
    const t = i ? rootTail(refs[i - 1] ?? "", x) : "";
    return t.startsWith("#") ? t : name(x);
  });
}

export function initRows(d: Dispatch, ctx: InitContext): InitRow[] {
  const clash = clashes(d.open);
  const rowOf = (g: TicketGroup): InitRow => {
    const tag = trackerOf(g);
    const health = healthOf(g, ctx);
    const [mark, word] = HEALTH[health.state] ?? ["idle", "Idle"];
    const adHoc = g.kind === AD_HOC;
    const n = g.rows.length;
    return {
      id: g.id,
      name: adHoc ? "Standalone" : g.name,
      meta: adHoc ? `non-initiative · ${n} ${n === 1 ? "ticket" : "tickets"}` : g.kind === "milestone" ? "milestone" : g.sub,
      tag,
      mark,
      word: word + (health.state === "stalled" ? ` ${minsText(health.mins ?? 0)}` : ""),
      progress: progressOf(g, countsOf(g, tag)),
      keys: keysOf(g, clash),
      slots: g.rows.reduce((s, r) => s + activeSlotsOf(r.t), 0),
      watchers: g.rows.filter((r) => r.watcher).length,
      attention: attentionOf(g, health, ctx),
      foot: adHoc,
    };
  };
  return [...d.groups.filter((g) => g.kind !== AD_HOC), ...d.groups.filter((g) => g.kind === AD_HOC)].map(rowOf);
}
