import type { ModelChoice, ModelSlot } from "../api/board";
import { formatModelChoice, instanceName, reserveNote, sourceLabel } from "../launch/refs";
import type { MarkState } from "../panes/Mark";
import { hm } from "../shell/time";
import type { RouteMember, Routing } from "../shell/routing";
import { poolInfo, providerOf, type ModelsData, type Pool, type PickerForm } from "./models";

export type HealthKind = "loading" | "ready" | "reserve" | "limited" | "broken" | "unset" | "unknown";

export interface PoolPip {
  id: string;
  name: string;
  kind: HealthKind;
  mark: MarkState;
  usageLeft: number | null;
  reserve: number | null;
  note: string;
}

export interface SlotReadiness {
  slot: ModelSlot;
  kind: HealthKind;
  mark: MarkState;
  badge: string;
  answer: string;
  source: string;
  detail: string;
  cause: string;
  usageLeft: number | null;
  reserve: number | null;
  isPool: boolean;
  poolSummary: string;
  poolPips: PoolPip[];
  job: string;
  note: string;
}

export interface LeadState {
  tone: "done" | "need" | "fail" | "loading";
  headline: string;
  highlight: string;
  tail: string;
  sub: string;
}

const SHARED = "Everyone’s next launch or question uses these. Each one saves on its own.";

const AUTH_RE = /auth|sign.?in|login|log in|token|credential/i;

function num(v: number | null | undefined): number | null {
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

function pctWord(n: number): string {
  return n > 0 && n < 0.005 ? "<0.01%" : `${Math.round(n * 100) / 100}%`;
}

function cleanWhy(s: string | null | undefined): string {
  return (s ?? "").trim().replace(/\.+$/, "");
}

function jobFor(slot: ModelSlot): string {
  if (slot === "ticket") return "Coordinates the work on a new ticket.";
  if (slot === "worker") return "Works on pull requests. Project and repo overrides still win.";
  return "Answers new questions that start a thread.";
}

function noteFor(slot: ModelSlot, d: ModelsData | null): string {
  return slot === "ask" && d?.askLocal ? "Some answers need no thread" : "";
}

function memberByInstance(routing: Routing | null | undefined, id: string | null | undefined): RouteMember | null {
  if (!routing || !id) return null;
  return routing.members.find((m) => m.instanceId === id) ?? null;
}

function resetText(m: RouteMember | null): string {
  if (!m) return "";
  if (m.limitedUntil || m.limitedUntilLocal) return `Resets ${hm(m.limitedUntil, m.limitedUntilLocal)}`;
  return cleanWhy(m.reason);
}

function pipOf(id: string, d: ModelsData, routeMember: RouteMember | null): PoolPip {
  const name = instanceName(id, d, true) || id;
  const prov = providerOf(d, id);
  const lp = typeof prov?.launchProblem === "string" ? cleanWhy(prov.launchProblem) : null;
  const usageLeft = num(routeMember?.usageLeft);
  const reserve = num(routeMember?.reserve);
  if (lp !== null) {
    return {
      id,
      name,
      kind: "broken",
      mark: "fail",
      usageLeft,
      reserve,
      note: lp || "Cannot launch",
    };
  }
  const st = routeMember?.status ?? "ready";
  if (st === "limited") {
    return { id, name, kind: "limited", mark: "fail", usageLeft: usageLeft ?? 0, reserve, note: resetText(routeMember) || "Over limit" };
  }
  if (st === "disabled") {
    return { id, name, kind: "broken", mark: "fail", usageLeft, reserve, note: "Disabled" };
  }
  if (st === "reserve") {
    const note = usageLeft !== null ? pctWord(usageLeft) : "At reserve";
    return { id, name, kind: "reserve", mark: "need", usageLeft, reserve, note };
  }
  if (st === "unread") {
    return { id, name, kind: "unknown", mark: "idle", usageLeft: null, reserve, note: "Unknown" };
  }
  return {
    id,
    name,
    kind: "ready",
    mark: "pr-green",
    usageLeft,
    reserve,
    note: usageLeft !== null ? pctWord(usageLeft) : "Ready",
  };
}

function resolvePool(slot: ModelSlot, cfg: ModelChoice, d: ModelsData, routing: Routing | null | undefined): SlotReadiness {
  const name = cfg.pool || "?";
  const pool: Pool | undefined = (d.pools ?? []).find((p) => p.name === name);
  const source = sourceLabel(cfg.source);
  const job = jobFor(slot);
  const note = noteFor(slot, d);
  const answer = cfg.mixed || pool?.mixed ? `Pool ${name} (mixed)` : `Pool ${name}`;
  const summary = pool ? poolInfo(d, name) : "";
  if (!pool && (d.pools?.length ?? 0) > 0) {
    return {
      slot,
      kind: "broken",
      mark: "fail",
      badge: "Broken",
      answer,
      source,
      detail: "",
      cause: `Pool "${name}" is not configured.`,
      usageLeft: null,
      reserve: null,
      isPool: true,
      poolSummary: summary,
      poolPips: [],
      job,
      note,
    };
  }
  const routeMatch = routing?.mode === "pool" && routing.pool === name ? routing : null;
  const memberIds = (pool?.members ?? []).map((m) => m.instanceId).filter((x): x is string => !!x);
  const seen = new Set<string>();
  const pips: PoolPip[] = [];
  for (const id of memberIds) {
    if (seen.has(id)) continue;
    seen.add(id);
    pips.push(pipOf(id, d, memberByInstance(routeMatch ?? routing, id)));
  }
  const total = pips.length;
  const ready = pips.filter((p) => p.kind === "ready").length;
  const limited = pips.filter((p) => p.kind === "limited").length;
  const broken = pips.filter((p) => p.kind === "broken").length;
  const reserve = pips.filter((p) => p.kind === "reserve").length;
  let kind: HealthKind = "ready";
  let mark: MarkState = "pr-green";
  let badge = "Ready";
  let detail = total ? `${total} ${total === 1 ? "member" : "members"}` : "";
  let cause = "";

  if (total > 0 && ready === 0 && reserve === 0) {
    if (limited === total) {
      kind = "limited";
      mark = "fail";
      badge = "Over limit";
      cause = "Every pool member is over its limit.";
    } else {
      kind = "broken";
      mark = "fail";
      badge = "Cannot run";
      cause = pips.map((p) => `${p.name}: ${p.note}`).join(" · ");
    }
    detail = `0 of ${total} ready`;
  } else if (broken > 0 || limited > 0 || reserve > 0) {
    kind = "reserve";
    mark = "need";
    badge = ready > 0 ? `${ready} of ${total} ready` : "At reserve";
    const flagged = pips.filter((p) => p.kind !== "ready").map((p) => `${p.name} ${p.note.toLowerCase()}`);
    detail = flagged.join(" · ");
  } else if (total > 0) {
    const usages = pips.map((p) => p.usageLeft).filter((n): n is number => n !== null);
    detail = usages.length ? `${ready} of ${total} ready` : `${total} ${total === 1 ? "member" : "members"}`;
  }

  return {
    slot,
    kind,
    mark,
    badge,
    answer,
    source,
    detail,
    cause,
    usageLeft: null,
    reserve: null,
    isPool: true,
    poolSummary: summary,
    poolPips: pips,
    job,
    note,
  };
}

export function slotReadiness(d: ModelsData | null, slot: ModelSlot, routing?: Routing | null): SlotReadiness {
  const job = jobFor(slot);
  const note = noteFor(slot, d);
  if (!d) {
    return {
      slot,
      kind: "loading",
      mark: "wait",
      badge: "Loading",
      answer: "Loading…",
      source: "",
      detail: "",
      cause: "",
      usageLeft: null,
      reserve: null,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }
  const cfg = d[slot];
  const source = sourceLabel(cfg?.source);

  if (cfg?.error) {
    const formatted = formatModelChoice(cfg, d);
    return {
      slot,
      kind: "broken",
      mark: "fail",
      badge: "Broken",
      answer: formatted !== "unset" ? formatted : "Invalid model",
      source,
      detail: "",
      cause: cfg.error,
      usageLeft: null,
      reserve: null,
      isPool: cfg.mode === "pool",
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  const formatted = formatModelChoice(cfg, d);
  if (!cfg || formatted === "unset") {
    const hasProviders = (d.providers?.length ?? 0) > 0;
    const detail = !hasProviders
      ? ""
      : slot === "worker"
        ? "Uses workflow default"
        : "Pick a model to run";
    return {
      slot,
      kind: "unset",
      mark: "wait",
      badge: "Not set",
      answer: "",
      source,
      detail,
      cause: "",
      usageLeft: null,
      reserve: null,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  if (cfg.mode === "pool") {
    return resolvePool(slot, cfg, d, routing);
  }

  const instId = cfg.instanceId || cfg.provider || "";
  const prov = instId ? providerOf(d, instId) : null;
  const rm = memberByInstance(routing, instId);
  const usageLeft = num(cfg.usageLeft) ?? num(rm?.usageLeft);
  const reserve = num(cfg.reserve) ?? num(rm?.reserve);

  if (prov && typeof prov.launchProblem === "string") {
    const why = cleanWhy(prov.launchProblem);
    const isAuth = AUTH_RE.test(why);
    return {
      slot,
      kind: "broken",
      mark: "fail",
      badge: isAuth ? "Sign in" : "Cannot run",
      answer: formatted,
      source,
      detail: "",
      cause: why || `${instanceName(instId, d, true)} cannot launch now`,
      usageLeft,
      reserve,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  const status = cfg.status ?? rm?.status ?? null;
  if (status === "limited") {
    const reset = resetText(rm);
    return {
      slot,
      kind: "limited",
      mark: "fail",
      badge: "Over limit",
      answer: formatted,
      source,
      detail: reset || (usageLeft !== null ? `${pctWord(usageLeft)} left` : "Limit reached"),
      cause: reset ? `Rate limited · ${reset}` : "Rate limit reached",
      usageLeft: usageLeft ?? 0,
      reserve,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  if (status === "disabled") {
    return {
      slot,
      kind: "broken",
      mark: "fail",
      badge: "Disabled",
      answer: formatted,
      source,
      detail: "",
      cause: `${instanceName(instId, d, true)} is disabled.`,
      usageLeft,
      reserve,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  const rNote = reserveNote(cfg);
  if (status === "reserve" || rNote) {
    const detail = rNote || (usageLeft !== null && reserve !== null ? `${pctWord(usageLeft)} left, ${pctWord(reserve)} reserve` : "Inside reserve");
    return {
      slot,
      kind: "reserve",
      mark: "need",
      badge: "At reserve",
      answer: formatted,
      source,
      detail,
      cause: "",
      usageLeft,
      reserve,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  if (status === "unread") {
    return {
      slot,
      kind: "unknown",
      mark: "idle",
      badge: "Usage unknown",
      answer: formatted,
      source,
      detail: reserve ? `Held for ${pctWord(reserve)} reserve` : "No usage reading",
      cause: "",
      usageLeft: null,
      reserve,
      isPool: false,
      poolSummary: "",
      poolPips: [],
      job,
      note,
    };
  }

  return {
    slot,
    kind: "ready",
    mark: "pr-green",
    badge: "Ready",
    answer: formatted,
    source,
    detail: usageLeft !== null ? `${pctWord(usageLeft)} left` : "",
    cause: "",
    usageLeft,
    reserve,
    isPool: false,
    poolSummary: "",
    poolPips: [],
    job,
    note,
  };
}

export function launchLead(items: readonly SlotReadiness[], d: ModelsData | null): LeadState {
  if (!d) {
    return { tone: "loading", headline: "Loading launch models…", highlight: "", tail: "", sub: "Checking configured instances and defaults." };
  }
  const broken = items.filter((x) => x.kind === "broken" || x.kind === "limited").length;
  const reserve = items.filter((x) => x.kind === "reserve").length;
  const unset = items.filter((x) => x.kind === "unset").length;
  const ready = items.filter((x) => x.kind === "ready").length;
  const providers = d.providers?.length ?? 0;

  if (unset === items.length) {
    return {
      tone: "need",
      headline: "",
      highlight: "No launch models set",
      tail: "",
      sub: providers
        ? "Pick one for each job. Everyone on the board uses them."
        : "No T3 instance is enabled. Turn on a provider in T3 to pick models.",
    };
  }
  if (broken > 0) {
    const rest = [ready ? `${ready} ready` : "", reserve ? `${reserve} at reserve` : "", unset ? `${unset} not set` : ""].filter(Boolean).join(" · ");
    return {
      tone: "fail",
      headline: "",
      highlight: `${broken} ${broken === 1 ? "job" : "jobs"} cannot run`,
      tail: rest ? ` · ${rest}` : "",
      sub: SHARED,
    };
  }
  if (reserve > 0 || unset > 0) {
    const warns = [reserve ? `${reserve} at reserve` : "", unset ? `${unset} not set` : ""].filter(Boolean).join(" · ");
    return {
      tone: "need",
      headline: ready ? `${ready} ready · ` : "",
      highlight: warns,
      tail: "",
      sub: SHARED,
    };
  }
  return {
    tone: "done",
    headline: "",
    highlight: `All ${ready} launch jobs ready`,
    tail: "",
    sub: SHARED,
  };
}

export function draftLine(d: ModelsData | null, form: PickerForm): string {
  if (form.mode === "pool") {
    if (!form.pool) return "No pool selected";
    const pool = (d?.pools ?? []).find((p) => p.name === form.pool);
    return pool?.mixed ? `pool ${form.pool} (mixed)` : `pool ${form.pool}`;
  }
  const inst = instanceName(form.provider, d, true);
  return [inst, form.model, form.effort].filter(Boolean).join(" · ") || "unset";
}
