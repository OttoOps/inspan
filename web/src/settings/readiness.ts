import type { ModelChoice, ModelSlot } from "../api/board";
import { formatModelChoice, instanceName, reserveNote, sourceLabel } from "../launch/refs";
import type { MarkState } from "../panes/Mark";
import { hm } from "../shell/time";
import type { RouteMember, Routing } from "../shell/routing";
import { providerOf, type ModelsData, type PickerForm } from "./models";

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
  source: string;
  detail: string;
  cause: string;
  usageLeft: number | null;
  reserve: number | null;
  isPool: boolean;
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

export function pctWord(n: number): string {
  return n > 0 && n < 0.005 ? "<0.01%" : `${Math.round(n * 100) / 100}%`;
}

function cleanWhy(s: string | null | undefined): string {
  return (s ?? "").trim().replace(/\.+$/, "");
}

const JOBS: Readonly<Record<ModelSlot, string>> = {
  ticket: "Coordinates the work on a new ticket.",
  worker: "Works on pull requests. Project and repo overrides still win.",
  ask: "Answers new questions that start a thread.",
};

function memberByInstance(routing: Routing | null | undefined, id: string | null | undefined): RouteMember | null {
  if (!routing || !id) return null;
  return routing.members.find((m) => m.instanceId === id) ?? null;
}

function resetText(m: RouteMember | null): string {
  if (!m) return "";
  if (m.limitedUntil || m.limitedUntilLocal) return `Resets ${hm(m.limitedUntil, m.limitedUntilLocal)}`;
  return cleanWhy(m.reason);
}

function notEnabled(d: ModelsData, id: string | null | undefined): boolean {
  return !!id && (d.providers?.length ?? 0) > 0 && !providerOf(d, id);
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
  if (notEnabled(d, id)) return { id, name, kind: "broken", mark: "fail", usageLeft: null, reserve, note: "Not enabled" };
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
  if (st === "unread" || st === "unknown") {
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

function elsewhere(m: RouteMember | null, own: boolean): RouteMember | null {
  if (!m || own) return m;
  return { ...m, reserve: null, status: m.status === "limited" || m.status === "disabled" ? m.status : "ready" };
}

type Verdict = Pick<SlotReadiness, "kind" | "mark" | "badge"> & Partial<SlotReadiness>;

function readinessOf(slot: ModelSlot, d: ModelsData | null, verdict: Verdict): SlotReadiness {
  const cfg = d?.[slot];
  return {
    slot,
    source: sourceLabel(cfg?.source),
    detail: "",
    cause: "",
    usageLeft: null,
    reserve: null,
    isPool: cfg?.mode === "pool",
    poolPips: [],
    job: JOBS[slot],
    note: slot === "ask" && d?.askLocal ? "Some answers need no thread" : "",
    ...verdict,
  };
}

function poolVerdict(pips: PoolPip[]): Verdict {
  const count = (k: HealthKind) => pips.filter((p) => p.kind === k).length;
  const canRun = count("ready") + count("unknown");
  if (pips.length && !canRun) {
    if (count("limited") === pips.length) return { kind: "limited", mark: "fail", badge: "Over limit", cause: "Every pool member is over its limit" };
    const cause = count("reserve") === pips.length
      ? "Every pool member is at its reserve"
      : pips.map((p) => `${p.name}: ${p.kind === "reserve" ? "at its reserve" : p.note}`).join(" · ");
    return { kind: "broken", mark: "fail", badge: "Cannot run", cause };
  }
  if (canRun < pips.length) return { kind: "reserve", mark: "need", badge: `${canRun} of ${pips.length} ready` };
  if (pips.length && !count("ready")) return { kind: "unknown", mark: "idle", badge: "Usage unknown" };
  return { kind: "ready", mark: "pr-green", badge: "Ready" };
}

function poolReadiness(slot: ModelSlot, cfg: ModelChoice, d: ModelsData, routing: Routing | null | undefined): SlotReadiness {
  const pool = (d.pools ?? []).find((p) => p.name === cfg.pool);
  if (!pool && d.pools?.length) return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: "Broken", cause: `Pool "${cfg.pool || "?"}" is not configured` });
  const own = routing?.mode === "pool" && routing.pool === cfg.pool;
  const ids = [...new Set((pool?.members ?? []).flatMap((m) => m.instanceId || []))];
  const poolPips = ids.map((id) => pipOf(id, d, elsewhere(memberByInstance(routing, id), own)));
  return readinessOf(slot, d, { ...poolVerdict(poolPips), poolPips });
}

export function slotReadiness(d: ModelsData | null, slot: ModelSlot, routing?: Routing | null): SlotReadiness {
  if (!d) return readinessOf(slot, d, { kind: "loading", mark: "wait", badge: "Loading" });
  if (d.capabilitiesError) return readinessOf(slot, d, { kind: "unknown", mark: "idle", badge: "Not checked" });
  const cfg = d[slot];
  if (cfg?.error) return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: "Broken", cause: cfg.error });
  if (!cfg || formatModelChoice(cfg, d) === "unset") {
    const detail = !d.providers?.length ? "" : slot === "worker" ? "Uses workflow default" : "Pick a model to run";
    return readinessOf(slot, d, { kind: "unset", mark: "need", badge: "Not set", detail });
  }
  if (cfg.mode === "pool") return poolReadiness(slot, cfg, d, routing);

  const id = cfg.instanceId || cfg.provider || "";
  const name = instanceName(id, d, true);
  const member = memberByInstance(routing, id);
  const usageLeft = num(cfg.usageLeft) ?? num(member?.usageLeft);
  const reserve = num(cfg.reserve) ?? num(member?.reserve);
  const problem = providerOf(d, id)?.launchProblem;
  if (typeof problem === "string") {
    const why = cleanWhy(problem);
    return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: AUTH_RE.test(why) ? "Signed out" : "Cannot run", cause: why || `${name} cannot launch now`, usageLeft, reserve });
  }
  if (notEnabled(d, cfg.instanceId)) return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: "Not enabled", cause: `${name} is not enabled in T3`, reserve });

  const status = cfg.status ?? member?.status;
  if (status === "limited") {
    const reset = resetText(member);
    return readinessOf(slot, d, { kind: "limited", mark: "fail", badge: "Over limit", cause: reset ? `Rate limited · ${reset}` : "Rate limit reached", usageLeft: usageLeft ?? 0, reserve });
  }
  if (status === "disabled") return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: "Disabled", cause: `${name} is disabled`, usageLeft, reserve });
  const held = reserveNote(cfg);
  if (status === "reserve" || held) {
    const detail = held || (usageLeft !== null && reserve !== null ? `${pctWord(usageLeft)} left, ${pctWord(reserve)} reserve` : "Inside its reserve");
    return readinessOf(slot, d, { kind: "reserve", mark: "need", badge: "At reserve", detail, usageLeft, reserve });
  }
  if (status === "unread" || status === "unknown") {
    return readinessOf(slot, d, { kind: "unknown", mark: "idle", badge: "Usage unknown", detail: reserve ? `Keeps ${pctWord(reserve)} in reserve` : "No usage reading", reserve });
  }
  return readinessOf(slot, d, { kind: "ready", mark: "pr-green", badge: "Ready", detail: usageLeft === null ? "" : `${pctWord(usageLeft)} left`, usageLeft, reserve });
}

export function launchLead(items: readonly SlotReadiness[], d: ModelsData | null): LeadState {
  if (!d) {
    return { tone: "loading", headline: "Loading launch models…", highlight: "", tail: "", sub: "Checking configured instances and defaults." };
  }
  if (d.capabilitiesError) {
    return { tone: "fail", headline: "", highlight: "T3 did not answer", tail: "", sub: "Your saved models are kept. Whether they can run is not known." };
  }
  const broken = items.filter((x) => x.kind === "broken" || x.kind === "limited").length;
  const reserve = items.filter((x) => x.kind === "reserve" && !x.isPool).length;
  const unset = items.filter((x) => x.kind === "unset").length;
  const canRun = items.length - broken - unset;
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
  const runs = canRun === items.length ? `All ${canRun} can run` : canRun ? `${canRun} can run` : "";
  const asks = [reserve ? `${reserve} at reserve` : "", unset ? `${unset} not set` : ""].filter(Boolean).join(" · ");
  if (broken > 0) {
    const rest = [runs, asks].filter(Boolean).join(" · ");
    return { tone: "fail", headline: "", highlight: `${broken} cannot run`, tail: rest ? ` · ${rest}` : "", sub: SHARED };
  }
  if (asks) return { tone: "need", headline: runs ? `${runs} · ` : "", highlight: asks, tail: "", sub: SHARED };
  return { tone: "done", headline: "", highlight: runs, tail: "", sub: SHARED };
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
