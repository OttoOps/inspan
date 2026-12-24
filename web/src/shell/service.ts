import type { AutoUpdate } from "../api/generated/AutoUpdate";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { RestartView } from "../api/generated/RestartView";
import type { UpdateProgress } from "../api/generated/UpdateProgress";
import type { UpdateStage } from "../api/generated/UpdateStage";

export const UPDATE_HIDDEN_KEY = "t3board.update.hidden";
export const UPDATE_RELOADED_KEY = "t3board.update.reloaded";
export const UPDATE_SEEN_KEY = "t3board.update.seen";

export interface SessionStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export function sessionStore(): SessionStore | null {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export function reloadedFor(session: SessionStore | null): string[] {
  try {
    return (session?.getItem(UPDATE_RELOADED_KEY) ?? "").split(" ").filter(Boolean);
  } catch {
    return [];
  }
}

export function markReloaded(session: SessionStore | null, version: string): boolean {
  if (!session) return false;
  const seen = [...new Set([...reloadedFor(session), version])].join(" ");
  try {
    session.setItem(UPDATE_RELOADED_KEY, seen);
    return session.getItem(UPDATE_RELOADED_KEY) === seen;
  } catch {
    return false;
  }
}

export function forgetReloaded(session: SessionStore | null): void {
  try {
    session?.removeItem(UPDATE_RELOADED_KEY);
  } catch {
    return;
  }
}

type Obj = { [key: string]: JsonValue | undefined };

function obj(v: JsonValue | undefined): Obj | null {
  return v !== null && v !== undefined && typeof v === "object" && !Array.isArray(v) ? v : null;
}

const str = (v: JsonValue | undefined): string | null => (typeof v === "string" && v ? v : null);
const strs = (v: JsonValue | undefined): string[] => (Array.isArray(v) ? v.flatMap((x) => str(x) ?? []) : []);

export interface UpdateOffer {
  current: string;
  latest: string;
  command: string;
  notes: string | null;
  automatic: AutoUpdate | null;
}

const link = (v: JsonValue | undefined): string | null => {
  const url = str(v);
  return url && /^https?:\/\//.test(url) ? url : null;
};

function automatic(v: JsonValue | undefined): AutoUpdate | null {
  const a = obj(v);
  switch (a?.state) {
    case "ready":
    case "waiting":
    case "tried":
      return { state: a.state };
    case "unavailable":
      return { state: "unavailable", reason: str(a.reason) ?? "" };
    default:
      return null;
  }
}

export function installsItself(offer: UpdateOffer): boolean {
  return offer.automatic?.state === "ready" || offer.automatic?.state === "waiting";
}

export type UpdateView = { kind: "reload"; version: string } | ({ kind: "offer" } & UpdateOffer);

export function updateView(update: JsonValue | undefined, running: string | null, page: string | null, hidden: string): UpdateView | null {
  if (running && page && running !== page) return { kind: "reload", version: running };
  const u = obj(update);
  const latest = str(u?.latest);
  if (!u || u.available !== true || !latest) return null;
  const offer: UpdateOffer = {
    current: str(u.current) ?? "",
    latest,
    command: str(u.command) ?? "inspan update",
    notes: link(u.notes),
    automatic: automatic(u.automatic),
  };
  return latest === hidden && !installsItself(offer) ? null : { kind: "offer", ...offer };
}

const STAGES: readonly string[] = ["started", "downloading", "waiting", "restarting", "done", "failed", "cancelled"] satisfies UpdateStage[];

function progress(v: JsonValue | undefined): UpdateProgress | null {
  const p = obj(v);
  const id = str(p?.id);
  const stage = str(p?.stage);
  if (!p || !id || !stage || !STAGES.includes(stage)) return null;
  const notes = link(p.notes);
  const nextStep = str(p.nextStep);
  return {
    id,
    stage: stage as UpdateStage,
    from: str(p.from) ?? "",
    to: str(p.to),
    error: str(p.error),
    note: str(p.note),
    at: str(p.at) ?? "",
    automatic: p.automatic === true,
    ...(typeof p.windowStart === "string" ? { windowStart: p.windowStart } : {}),
    ...(notes ? { notes } : {}),
    ...(nextStep ? { nextStep } : {}),
  };
}

export function updateProgress(update: JsonValue | undefined): UpdateProgress | null {
  return progress(obj(update)?.progress);
}

export function updateFinished(p: UpdateProgress): boolean {
  return p.stage === "done" || p.stage === "failed" || p.stage === "cancelled";
}

export function unattendedResult(p: UpdateProgress | null, running: string | null, seen: string): UpdateProgress | null {
  if (!p?.automatic || p.id === seen) return null;
  if (p.stage === "done") return p.to === running ? p : null;
  return p.stage === "failed" && p.from === running ? p : null;
}

export function runningCalls(restart: RestartView | null | undefined): string | null {
  const calls = restart?.calls ?? 0;
  return calls < 1 ? null : `${calls} tool ${calls === 1 ? "call is" : "calls are"} running.`;
}

export function callsLine(restart: RestartView | null | undefined): string | null {
  const calls = restart?.calls ?? 0;
  const secs = restart?.drainSecs;
  const running = runningCalls(restart);
  if (!running || secs === undefined) return null;
  const one = calls === 1;
  if (secs === null) return `${running} The restart will interrupt ${one ? "it" : "them"}.`;
  return `${running} ${one ? "It gets" : "They get"} up to ${secs} ${secs === 1 ? "second" : "seconds"} to finish.`;
}

export type UpdateRefusal = { kind: "busy"; progress: UpdateProgress | null } | { kind: "manual" } | { kind: "error"; message: string };

export function updateRefusal(status: number, data: unknown, message: string): UpdateRefusal {
  const body = data !== null && typeof data === "object" && !Array.isArray(data) ? (data as Obj) : null;
  if (status === 409) return { kind: "busy", progress: progress(body?.progress) };
  if (status === 503 && body !== null && "progress" in body) return { kind: "manual" };
  return { kind: "error", message };
}

export interface Drift {
  label: string;
  lines: string[];
  fixes: string[];
}

const STEP_NAMES: Readonly<Record<string, string>> = { "rule:filed-issues": "The filed-issue rule" };

export function driftOf(skills: JsonValue | undefined): Drift | null {
  const k = obj(skills);
  if (!k || k.present !== true) return null;
  const error = str(k.error);
  if (error) return { label: "Skills check failed", lines: [`Inspan could not read its workflow skills: ${error}`], fixes: ["inspan skills status"] };
  const fixes = strs(k.fixes);
  if (!fixes.length) return null;
  const release = str(k.release) ?? "";
  const installed = str(k.installed);
  if (k.serviceStale === true) {
    return {
      label: "Service needs a restart",
      lines: [
        `The Inspan workflow skills are at ${installed ?? ""}, newer than the Inspan ${release} this service runs. Restart the service to load ${installed ?? ""}.`,
      ],
      fixes,
    };
  }
  const lines: string[] = [];
  let label = "";
  const fix = str(k.fix);
  const foreign = obj(k.foreign);
  if (foreign) {
    label = "Skills not managed";
    const tool = str(foreign.tool) ?? "another tool";
    const matches = foreign.matchesRelease === true;
    const differing = typeof foreign.differingFiles === "number" ? foreign.differingFiles : 0;
    lines.push(
      `The Inspan workflow skills were installed by ${tool}${matches ? ` and match Inspan ${release}.` : `, and ${differing} of their files differ from Inspan ${release}.`} Inspan can take them over and keep them on its release.`,
    );
  } else if (fix && !installed) {
    label = "Skills not managed";
    lines.push(`The workflow skills are not recorded by Inspan, so it cannot keep them on release ${release}.`);
  } else if (fix && installed !== release) {
    label = "Skills out of date";
    lines.push(`The Inspan workflow skills are at ${installed}; Inspan runs ${release}.`);
  } else if (fix && /--force$/.test(fix)) {
    label = "Skills edited";
    lines.push("Some Inspan workflow skill files were edited locally. The update below discards those edits.");
  } else if (fix) {
    label = "Skills out of date";
    lines.push(`Some Inspan workflow skill files are missing or out of date for ${release}.`);
  }
  const steps = (Array.isArray(k.missingSteps) ? k.missingSteps : []).flatMap((m): Obj[] => {
    const o = obj(m);
    return o ? [o] : [];
  });
  for (const m of steps) {
    if (m.kind !== "auto") continue;
    const id = str(m.id) ?? "";
    lines.push(`${STEP_NAMES[id] ?? `Setup step ${id}`} is missing or out of date.`);
  }
  const slots = [...new Set(steps.filter((m) => m.kind === "interview").map((m) => str(m.slot) ?? str(m.id) ?? ""))];
  const problem = str(k.problem);
  if (problem) lines.push(`The Inspan workflow config is ignored: ${problem}.`);
  else if (slots.length && k.configState === "absent") lines.push("The Inspan workflow is not set up yet: setup picks its reviewer, passes, delivery and models.");
  else if (slots.length) lines.push(`Setup has ${slots.length === 1 ? "a new slot" : "new slots"} to pick: ${slots.join(", ")}.`);
  if (!label) label = problem ? "Workflow config ignored" : "Setup step missing";
  return { label, lines, fixes };
}
