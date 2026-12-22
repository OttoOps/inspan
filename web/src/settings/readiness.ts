import type { ModelSlot, PoolHealth } from "../api/board";
import { formatModelChoice, instanceName, reserveNote, sourceLabel } from "../launch/refs";
import type { MarkState } from "../panes/Mark";
import { hm, ymdhm } from "../shell/time";
import { providerOf, type ModelsData, type PickerForm } from "./models";

export type HealthKind = "loading" | "ready" | "reserve" | "limited" | "broken" | "unset" | "unknown" | "unchecked";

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

const AUTH_RE = /unauth|authenticat|authoriz|\bsign(ed)?.?(in|out)\b|\blog(ged)? ?(in|out)\b|credential|token (has )?(expired|is invalid)|(expired|invalid) token/i;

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

const unreachable = (error: string | null | undefined): boolean => !!error?.startsWith("T3 capabilities unreachable");

type Limits = Pick<PoolHealth, "limitedUntil" | "limitedUntilLocal" | "usageResetsAt" | "usageResetsAtLocal">;

function resetText(m: Limits): string {
  const limited = m.limitedUntil || m.limitedUntilLocal;
  const [iso, local] = limited ? [m.limitedUntil, m.limitedUntilLocal] : [m.usageResetsAt, m.usageResetsAtLocal];
  const at = ymdhm(iso, local);
  const today = ymdhm(new Date().toISOString()).slice(0, 10);
  return at && `Resets ${at.startsWith(today) ? hm(iso, local) : at}`;
}

function sentence(s: string): string {
  return s && s[0]!.toUpperCase() + s.slice(1);
}

function notEnabled(d: ModelsData, id: string | null | undefined): boolean {
  return !!id && (d.providers?.length ?? 0) > 0 && !providerOf(d, id);
}

function pipOf(m: PoolHealth, i: number, all: readonly PoolHealth[], d: ModelsData): PoolPip {
  const id = m.instanceId;
  const twin = all.some((x, j) => j !== i && x.instanceId === id);
  const prov = providerOf(d, id);
  const usageLeft = num(m.usageLeft);
  const base = { id: `${id}:${i}`, name: [instanceName(id, d, true) || id, twin && m.model].filter(Boolean).join(" "), usageLeft, reserve: num(m.reserve) };
  if (typeof prov?.launchProblem === "string") return { ...base, kind: "broken", mark: "fail", note: cleanWhy(prov.launchProblem) || "Cannot launch" };
  if (notEnabled(d, id)) return { ...base, kind: "broken", mark: "fail", usageLeft: null, note: "Not enabled" };
  switch (m.status) {
    case "ready": return { ...base, kind: "ready", mark: "pr-green", note: usageLeft !== null ? pctWord(usageLeft) : "Ready" };
    case "reserve": return { ...base, kind: "reserve", mark: "need", note: usageLeft !== null ? pctWord(usageLeft) : "At reserve" };
    case "limited": return { ...base, kind: "limited", mark: "fail", usageLeft: usageLeft ?? 0, note: resetText(m) || "No usage left" };
    case "disabled": return { ...base, kind: "broken", mark: "fail", note: sentence(cleanWhy(m.reason)) || "Disabled" };
    case "unread": return { ...base, kind: "unknown", mark: "idle", note: "Usage unknown" };
    default: return { ...base, kind: "unchecked", mark: "idle", note: "Not checked" };
  }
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
  const ready = count("ready");
  if (ready) {
    const out = count("limited") + count("reserve") + count("broken");
    return out ? { kind: "reserve", mark: "need", badge: `${ready} of ${pips.length} ready` } : { kind: "ready", mark: "pr-green", badge: "Ready" };
  }
  if (count("unknown")) return { kind: "unknown", mark: "idle", badge: "Usage unknown" };
  if (!pips.length || count("unchecked")) return { kind: "unchecked", mark: "idle", badge: "Not checked" };
  if (count("limited") === pips.length) return { kind: "limited", mark: "fail", badge: "Over limit", cause: "Every pool member is over its limit" };
  const cause = count("reserve") === pips.length ? "Every pool member is at its reserve" : "No pool member can run";
  return { kind: "broken", mark: "fail", badge: "Cannot run", cause };
}

export function slotReadiness(d: ModelsData | null, slot: ModelSlot): SlotReadiness {
  if (!d) return readinessOf(slot, d, { kind: "loading", mark: "wait", badge: "Loading" });
  const cfg = d[slot];
  const fallsBack = cfg?.mode === "default";
  const error = fallsBack ? null : cfg?.error;
  if (error && !unreachable(error)) return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: "Broken", cause: error });
  if (d.capabilitiesError) return readinessOf(slot, d, { kind: "unchecked", mark: "idle", badge: "Not checked" });
  if (error) return readinessOf(slot, d, { kind: "unchecked", mark: "idle", badge: "Not checked", detail: error });
  if (!cfg || fallsBack || formatModelChoice(cfg, d) === "unset") {
    const detail = cfg?.error || (!d.providers?.length ? "" : slot === "worker" ? "Uses the provider default" : "Pick a model to run");
    return readinessOf(slot, d, { kind: "unset", mark: "need", badge: "Not set", detail });
  }
  if (cfg.mode === "pool") {
    const poolPips = (cfg.members ?? []).map((m, i, all) => pipOf(m, i, all, d));
    return readinessOf(slot, d, { ...poolVerdict(poolPips), poolPips });
  }

  const id = cfg.instanceId || cfg.provider || "";
  const name = instanceName(id, d, true);
  const usageLeft = num(cfg.usageLeft);
  const reserve = num(cfg.reserve);
  const problem = providerOf(d, id)?.launchProblem;
  if (typeof problem === "string") {
    const why = cleanWhy(problem);
    return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: AUTH_RE.test(why) ? "Signed out" : "Cannot run", cause: why || `${name} cannot launch now`, usageLeft, reserve });
  }
  if (notEnabled(d, cfg.instanceId)) return readinessOf(slot, d, { kind: "broken", mark: "fail", badge: "Not enabled", cause: `${name} is not enabled in T3`, reserve });
  const limited = !!(cfg.limitedUntil || cfg.limitedUntilLocal);
  if (limited || (usageLeft !== null && usageLeft <= 0)) {
    const cause = [limited ? "Rate limited" : "No usage left", resetText(cfg)].filter(Boolean).join(" · ");
    return readinessOf(slot, d, { kind: "limited", mark: "fail", badge: "Over limit", cause, usageLeft: usageLeft ?? 0, reserve });
  }
  if (cfg.status === "reserve") {
    return readinessOf(slot, d, { kind: "reserve", mark: "need", badge: "At reserve", detail: reserveNote(cfg) || "Inside its reserve", usageLeft, reserve });
  }
  if (usageLeft === null && reserve) {
    return readinessOf(slot, d, { kind: "unknown", mark: "idle", badge: "Usage unknown", detail: `Keeps ${pctWord(reserve)} in reserve`, reserve });
  }
  return readinessOf(slot, d, { kind: "ready", mark: "pr-green", badge: "Ready", detail: usageLeft === null ? "" : `${pctWord(usageLeft)} left`, usageLeft, reserve });
}

export function launchLead(items: readonly SlotReadiness[], d: ModelsData | null): LeadState {
  if (!d) {
    return { tone: "loading", headline: "Loading launch models…", highlight: "", tail: "", sub: "Checking configured instances and defaults." };
  }
  const broken = items.filter((x) => x.kind === "broken" || x.kind === "limited").length;
  if (d.capabilitiesError) {
    return { tone: "fail", headline: "", highlight: "T3 did not answer", tail: broken ? ` · ${broken} broken` : "", sub: "Your saved models are kept. Whether they can run is not known." };
  }
  const reserve = items.filter((x) => x.kind === "reserve" && !x.isPool).length;
  const unset = items.filter((x) => x.kind === "unset").length;
  const unchecked = items.filter((x) => x.kind === "unchecked").length;
  const canRun = items.length - broken - unset - unchecked;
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
    const rest = [runs, asks, unchecked ? `${unchecked} not checked` : ""].filter(Boolean).join(" · ");
    return { tone: "fail", headline: "", highlight: `${broken} cannot run`, tail: rest ? ` · ${rest}` : "", sub: SHARED };
  }
  const later = unchecked ? ` · ${unchecked} not checked` : "";
  if (asks) return { tone: "need", headline: runs ? `${runs} · ` : "", highlight: asks, tail: later, sub: SHARED };
  if (unchecked) return { tone: "loading", headline: "", highlight: runs || `${unchecked} not checked`, tail: runs && later, sub: SHARED };
  return { tone: "done", headline: "", highlight: runs, tail: "", sub: SHARED };
}

export function draftLine(d: ModelsData | null, form: PickerForm): string {
  if (form.mode === "pool") {
    if (!form.pool) return "No pool selected";
    const pool = (d?.pools ?? []).find((p) => p.name === form.pool);
    return formatModelChoice({ mode: "pool", pool: form.pool, mixed: pool?.mixed, model: pool?.model, effort: pool?.effort }, d);
  }
  const inst = instanceName(form.provider, d, true);
  return [inst, form.model, form.effort].filter(Boolean).join(" · ") || "unset";
}
