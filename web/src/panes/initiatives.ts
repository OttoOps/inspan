import { knownCardWord, refKey, rootTail, shortRef } from "./needs";
import { routeOf } from "./prs";
import { activeSlotsOf, AD_HOC, healthOf, minsText, sinceMins, type Dispatch, type Health, type HealthContext, type Ticket, type TicketGroup } from "./tickets";

export type Mark = "fail" | "need" | "pause" | "adv" | "idle";

export const HEALTH: Record<string, [Mark, string]> = {
  blocked_on_operator: ["fail", "Blocked on you"],
  needs_you: ["need", "Needs you"],
  stalled: ["pause", "Stalled"],
  advancing: ["adv", "Advancing"],
  idle: ["idle", "Idle"],
  done: ["idle", "Done"],
};

const TALLY: Record<string, string> = { idle: "idle", pause: "paused" };

export interface Counts {
  done: number;
  total: number | null;
  running: number;
  blocked: number;
  failed: number;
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

export type InitContext = HealthContext;

export function trackerOf(g: TicketGroup): string | null {
  if (g.init) return null;
  const ts = new Set(g.rows.map((r) => r.t.tracker || "github"));
  if (ts.size !== 1) return null;
  const t = [...ts][0];
  return t === "jira" ? "Jira" : t === "gitlab" ? "GitLab" : null;
}

export function countsOf(g: TicketGroup, tag: string | null, held: ReadonlySet<string> = new Set()): Counts {
  const p = tag ? undefined : g.init?.progress;
  const live = new Set([...held, ...g.rows.map((r) => refKey(r.n?.id ?? r.t.issue))]);
  const graphOnly = (ids: readonly string[] | undefined) => (ids ?? []).filter((id) => !live.has(refKey(id))).length;
  const reopened = (p?.graphDone?.length ?? 0) - graphOnly(p?.graphDone);
  const c: Counts = {
    done: (p?.done || 0) - reopened,
    total: typeof p?.total === "number" ? p.total : null,
    running: 0,
    blocked: 0,
    failed: 0,
    needs: 0,
    idle: 0,
    paused: 0,
    waiting: graphOnly(p?.graphWaiting),
    ready: graphOnly(p?.graphReady),
    skipped: graphOnly(p?.graphSkipped),
  };
  const key: Record<string, keyof Omit<Counts, "total">> = {
    run: "running",
    launch: "running",
    blocked: "blocked",
    fail: "failed",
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
    [c.failed, "failed"],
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
    ["g-blk", c.blocked + c.failed],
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

function attentionOf(g: TicketGroup, health: Health, ctx: InitContext): InitRow["attention"] {
  const facts: string[] = [];
  let tone: InitRow["attention"]["tone"] = "";
  const carded = g.rows.filter((r) => r.cards.length).sort((a, b) => Number(b.st === "blocked") - Number(a.st === "blocked"));
  for (const r of carded) {
    const first = r.cards[0];
    facts.push(`${r.t.label} ${(first ? (knownCardWord(first) ?? "card") : "card").toLowerCase()}`);
  }
  if (carded.some((r) => r.st === "blocked")) tone = "a-blk";
  if (health.state === "stalled") {
    const quiet = g.rows.filter((r) => !r.watcher && (r.st === "idle" || r.st === "pause")).map((r) => r.t.issue || r.t.label);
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
      progress: progressOf(g, countsOf(g, tag, d.held)),
      keys: keysOf(g, clash),
      slots: g.rows.reduce((s, r) => s + activeSlotsOf(r.t), 0),
      watchers: g.rows.filter((r) => r.watcher).length,
      attention: attentionOf(g, health, ctx),
      foot: adHoc,
    };
  };
  return [...d.groups.filter((g) => g.kind !== AD_HOC), ...d.groups.filter((g) => g.kind === AD_HOC)].map(rowOf);
}
