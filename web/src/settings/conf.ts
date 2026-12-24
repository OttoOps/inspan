import type { FieldError } from "../api/generated/FieldError";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { plain } from "../panes/markdown";

export type Json = JsonValue;
export type JsonObj = { [key in string]: Json };
export type Path = readonly string[];

export const CONF_GROUPS = [
  { label: "", sections: [["overview", "Overview"]] },
  {
    label: "Board & appearance",
    sections: [
      ["browser", "This browser"],
      ["themes", "Themes"],
      ["board", "Board"],
      ["access", "Access & pairing"],
    ],
  },
  {
    label: "Shared models & automation",
    sections: [
      ["launches", "Launches"],
      ["workflow", "Workflow"],
      ["flow", "Flow queue"],
      ["pools", "Pools"],
      ["links", "Messages & nudges"],
    ],
  },
  {
    label: "Advanced",
    sections: [
      ["decisions", "Decisions & provider"],
      ["typesafe", "TypeSafe & API key"],
      ["components", "Components & updates"],
      ["runtime", "Runtime"],
      ["upstreams", "Tools & upstreams"],
      ["json", "All keys (JSON)"],
    ],
  },
] as const;

type SectionEntry = (typeof CONF_GROUPS)[number]["sections"][number];
export type Section = SectionEntry[0];
export const CONF_SECTIONS = CONF_GROUPS.flatMap<SectionEntry>((group) => group.sections);
export const SECTION_IDS: readonly Section[] = CONF_SECTIONS.map(([id]) => id);

export function sectionLabel(sec: Section): string {
  return CONF_SECTIONS.find(([id]) => id === sec)?.[1] ?? sec;
}

export const CONF_RESTART: readonly Path[] = [["maxConcurrentRuns"], ["upstreams"], ["board", "remote"], ["harness"]];
export const CONF_WAKE = ["event", "gate", "blocker", "handoff", "closed", "report", "escalate", "reply"];
export const CONF_LEGACY = ["instanceId", "pool", "ticketModel", "ticketEffort"];
export const CONF_MEMBER_STATE: Readonly<Record<string, readonly [string, string]>> = {
  ready: ["Ready", "ready"],
  limited: ["Limited", "wait"],
  constrained: ["Constrained", "wait"],
  disabled: ["Disabled", "bad"],
  "missing-model": ["Model missing", "bad"],
  "missing-effort": ["Effort missing", "bad"],
};
export const CONF_POOL_POLL_MS = 20000;
export const OPT_NULL = "\u0001null";
export const OPT_TYPED = "\u0001typed";
export const NOT_NUMBER = "Enter a number. Clear the field and type it again.";
export const TOO_LARGE = "A number here is too large for the browser to keep exactly. Use inspan config edit for it.";
export const CONF_OBJECTS: readonly Path[] = [["link"], ["board"], ["board", "remote"], ["flow"], ["flow", "optIn"]];

const NUMBER_PART = /^[+-]?\p{Nd}*(?:\.\p{Nd}*)?(?:[eE][+-]?\p{Nd}*)?$/u;

export function localDecimal(): string {
  return (1.5).toLocaleString()[1] ?? ".";
}

export function isObj(v: unknown): v is JsonObj {
  return !!v && typeof v === "object" && !Array.isArray(v);
}

export function hasOwn(o: unknown, k: string): boolean {
  return !!o && typeof o === "object" && Object.prototype.hasOwnProperty.call(o, k);
}

export function copyJson<T extends Json | undefined>(v: T): T {
  return v === undefined ? v : (JSON.parse(JSON.stringify(v)) as T);
}

export function inexact(v: unknown): boolean {
  if (typeof v === "number") return !Number.isFinite(v) || (Number.isInteger(v) && !Number.isSafeInteger(v));
  return !!v && typeof v === "object" && Object.values(v).some(inexact);
}

export function pretty(v: Json | undefined): string {
  return JSON.stringify(v, null, 2);
}

export function pathKey(path: Path): string {
  return path.map((s) => (s === "" || /[."]/.test(s) ? JSON.stringify(s) : s)).join(".");
}

export function within(id: string, parent: string): boolean {
  return id === parent || parent === "" || id.startsWith(parent + ".");
}

export function putOwn(o: object, key: string, value: Json): void {
  Object.defineProperty(o, key, { value, writable: true, enumerable: true, configurable: true });
}

export function getAt(root: Json | undefined, path: Path): Json | undefined {
  let at: Json | undefined = root;
  for (const key of path) {
    if (!hasOwn(at, key)) return undefined;
    at = (at as Record<string, Json>)[key];
  }
  return at;
}

export function sameJson(a: Json | undefined, b: Json | undefined): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object" || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => hasOwn(b, k) && sameJson((a as JsonObj)[k], (b as JsonObj)[k]));
}

export function confListText(file: Json | undefined): string {
  for (const path of CONF_OBJECTS) {
    const v = getAt(file, path);
    if (Array.isArray(v) && v.length) return pathKey(path) + " is a list where the dialog needs an object. Use inspan config edit for it.";
  }
  return "";
}

export function confEntryText(v: Json | undefined): string {
  return typeof v === "string" && !/[\n\r]/.test(v) ? v : JSON.stringify(v);
}

export function confNumberPart(text: string, decimal = localDecimal()): string | null {
  const part = text.trim().replace(/ /g, "").replace(decimal, ".");
  return NUMBER_PART.test(part) ? part : null;
}

export function changedPaths(a: Json | undefined, b: Json | undefined, at: Path = []): string[] {
  if (sameJson(a, b)) return [];
  if (!isObj(a) || !isObj(b)) return [pathKey(at) || "the whole file"];
  return [...new Set([...Object.keys(a), ...Object.keys(b)])].flatMap((k) => changedPaths(getAt(a, [k]), getAt(b, [k]), [...at, k]));
}

export function overDefaults(base: Json | undefined, over: Json | undefined): Json | undefined {
  if (!isObj(base) || !isObj(over)) return copyJson(over);
  const out = copyJson(base);
  for (const [k, v] of Object.entries(over)) putOwn(out, k, hasOwn(base, k) ? (overDefaults(base[k], v) ?? null) : copyJson(v));
  return out;
}

export function shownAt(path: Path, roots: readonly (Json | undefined)[], fallback?: Json): Json | undefined {
  for (const root of roots) {
    const v = getAt(root, path);
    if (v !== undefined) return v;
  }
  return fallback;
}

export function setAt(draft: JsonObj, path: Path, value: Json): JsonObj {
  if (!path.length) return isObj(value) ? value : draft;
  let at: JsonObj = draft;
  for (const [i, key] of path.slice(0, -1).entries()) {
    let next = getAt(at, [key]);
    const emptyList = Array.isArray(next) && !next.length && !/^\d+$/.test(path[i + 1] ?? "");
    if (emptyList || !next || typeof next !== "object") {
      next = {};
      putOwn(at, key, next);
    }
    at = next as JsonObj;
  }
  putOwn(at, path[path.length - 1] as string, value);
  return draft;
}

export function unsetAt(draft: JsonObj, base: JsonObj | null, path: Path): void {
  const parent = getAt(draft, path.slice(0, -1));
  const last = path[path.length - 1];
  if (last === undefined || !hasOwn(parent, last)) return;
  delete (parent as Record<string, Json>)[last];
  let start = Math.min(path[0] === "pools" ? 1 : path.length - 1, path.length - 1);
  if (
    path[0] === "flow" && path[1] === "optIn" && path.length === 3 && isObj(parent) &&
    Object.keys(parent).every((k) => (k === "label" || k === "milestone") && parent[k] === null)
  ) {
    const flowObj = getAt(draft, ["flow"]) as JsonObj;
    delete flowObj.optIn;
    const baseFlow = getAt(base ?? undefined, ["flow"]);
    if (isObj(flowObj) && !Object.keys(flowObj).length && !(isObj(baseFlow) && !Object.keys(baseFlow).length)) {
      delete draft.flow;
      start = 0;
    } else {
      start = 1;
    }
  }
  for (let n = start; n > 0; n--) {
    const at = path.slice(0, n);
    const v = getAt(draft, at);
    const was = getAt(base ?? undefined, at);
    const emptied = path[0] === "instances" && isObj(was) && Object.keys(was).length > 0;
    if (!isObj(v) || Object.keys(v).length || (was !== undefined && !emptied)) break;
    delete (getAt(draft, at.slice(0, -1)) as Record<string, Json>)[path[n - 1] as string];
  }
}

export function withoutRestartKeys(all: Json): Json {
  const out = copyJson(all);
  for (const path of CONF_RESTART) {
    const parent = getAt(out, path.slice(0, -1));
    if (isObj(parent)) delete parent[path[path.length - 1] as string];
  }
  return out;
}

export function runningDiffers(values: Json | null | undefined, running: Json | null | undefined): string[] {
  if (!values || !running) return [];
  return changedPaths(withoutRestartKeys(running), withoutRestartKeys(values));
}

export interface Problem {
  field: string;
  message: string;
}

export function overCap(num: (path: Path) => number | null): Problem[] {
  const max = num(["flow", "maxTickets"]);
  const cap = num(["maxTicketsTotal"]);
  const act = num(["maxActiveWork"]);
  const out: Problem[] = [];
  if (act !== null && cap !== null && act > cap) {
    out.push({ field: "maxActiveWork", message: `Execution slots (${act}) must not exceed the ticket cap (${cap}). Lower them or raise the ticket cap.` });
  }
  if (max !== null && cap !== null && max > cap) {
    out.push({ field: "flow.maxTickets", message: `Flow ticket limit (${max}) must not exceed the ticket cap (${cap}). Lower it or raise the ticket cap.` });
  } else if (max !== null && act !== null && max > act) {
    out.push({ field: "flow.maxTickets", message: `Flow ticket limit (${max}) must not exceed the execution slots (${act}). Lower it or raise the execution slots.` });
  }
  return out;
}

export function renameSent(base: Json | undefined, sent: Json | undefined, renames: ReadonlyMap<string, string>): Record<string, string> {
  const before = getAt(base, ["pools"]);
  const after = getAt(sent, ["pools"]);
  const out: Record<string, string> = {};
  for (const [to, from] of renames) {
    if (hasOwn(before, from) && hasOwn(after, to) && (!hasOwn(after, from) || renames.has(from))) putOwn(out, from, to);
  }
  return out;
}

export interface FieldRef {
  key: string;
  sec: Section;
  uid: string;
  slot: boolean;
}

export function fieldFor(fields: readonly FieldRef[], key: string): FieldRef | null {
  let best: FieldRef | null = null;
  for (const f of fields) {
    if (f.key === key) return f;
    if (f.key && within(key, f.key) && (!best || !best.key || f.key.length > best.key.length)) best = f;
    else if (!f.key && !best) best = f;
  }
  return best;
}

export interface Painted {
  errors: Map<string, string>;
  counts: Map<Section, number>;
}

export function problemLine(p: Problem, ownKey?: string): string {
  const message = plain(p.message);
  return p.field && p.field !== ownKey && !p.message.startsWith(p.field) ? p.field + ": " + message : message;
}

export function paintProblems(fields: readonly FieldRef[], problems: readonly Problem[], bad: ReadonlyMap<string, unknown>): Painted {
  const shown = new Map<string, Problem[]>();
  const counts = new Map<Section, number>();
  const whole = fields.find((f) => f.sec === "json" && !f.slot);
  for (const problem of problems) {
    const f = fieldFor(fields, problem.field);
    if (!f) continue;
    counts.set(f.sec, (counts.get(f.sec) ?? 0) + 1);
    shown.set(f.uid, [...(shown.get(f.uid) ?? []), problem]);
    if (f.sec === "json" || bad.has(problem.field)) continue;
    if (whole) shown.set(whole.uid, [...(shown.get(whole.uid) ?? []), problem]);
  }
  const errors = new Map<string, string>();
  for (const f of fields) {
    const own = shown.get(f.uid) ?? [];
    if (own.length) errors.set(f.uid, own.map((p) => problemLine(p, f.key)).join(" "));
  }
  return { errors, counts };
}

export function errorWords(n: number): string {
  return n ? n + (n === 1 ? " error" : " errors") : "";
}

export function fieldErrorsOf(data: unknown): FieldError[] | null {
  const errors = isObj(data) ? data.errors : undefined;
  if (!Array.isArray(errors) || !errors.length) return null;
  return errors.filter(isObj).map((e) => ({ field: typeof e.field === "string" ? e.field : "", message: typeof e.message === "string" ? e.message : "" }));
}
