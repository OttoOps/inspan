import { WORKFLOW_SLOTS, type WorkflowSlot } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { secretText } from "./stashKey";

export const WF_SLOTS = WORKFLOW_SLOTS;
export const WF_NONE = "\u0000none";

export const WF_TITLES: Record<WorkflowSlot, string> = {
  review: "Review",
  passes: "Passes",
  credentials: "Credential renewal",
  delivery: "Delivery",
};

export const WF_HELP: Record<WorkflowSlot, string> = {
  review: "The skill a worker runs on its branch before it opens the PR. None turns the review off; Clear returns to the default reviewer.",
  passes: "Skills a worker runs, in this order, on its finished work and on text it publishes.",
  credentials: "When a command fails with output that matches a pattern, the worker runs that skill to renew the credential. Patterns use Rust regex syntax.",
  delivery: "How a merged PR is delivered. Mode covers merge and tag-deploy. A config with steps or closeAfter is edited as JSON.",
};

type JsonObject = { [key in string]: JsonValue };

export interface WfEntry {
  set: boolean;
  value: JsonValue;
  line: string;
  form: "mode" | "steps";
}

export interface WfOverride {
  slot: string | null;
  source: string;
  title: string;
  repo: string;
  line: string;
  error: string;
}

export interface WfData {
  configPath: string;
  configError: string;
  configProblems: string[];
  slots: Partial<Record<WorkflowSlot, WfEntry>>;
  skills: string[];
  repoOverrides: WfOverride[];
  projectsError: string;
  modelsRev: number | null;
  modelsSession: JsonValue;
}

export interface Cred {
  match: string;
  skill: string;
}

export interface DeliveryDraft {
  form: "mode" | "steps";
  mode: "merge" | "tag-deploy";
  skill: string;
  json: string;
  jsonEdited: boolean;
}

export interface Drafts {
  review: string;
  passes: string[];
  credentials: Cred[];
  delivery: DeliveryDraft;
}

export type SlotDrafts = { [S in WorkflowSlot]?: Drafts[S] };
export type SlotFlags = Partial<Record<WorkflowSlot, boolean>>;
export type RowErrors = Record<number, string>;

export interface WfMsg {
  text: string;
  tone?: "bad" | "good";
}

export interface WfState {
  data: WfData | null;
  appliedSeq: number;
  loadErr: string;
  draft: SlotDrafts;
  dirty: SlotFlags;
  busy: SlotFlags;
  msg: Partial<Record<WorkflowSlot, WfMsg | null>>;
  rowErr: Partial<Record<WorkflowSlot, RowErrors>>;
}

export const EMPTY_STATE: WfState = { data: null, appliedSeq: 0, loadErr: "", draft: {}, dirty: {}, busy: {}, msg: {}, rowErr: {} };

function isObject(v: unknown): v is JsonObject {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

const str = (v: JsonValue | undefined): string => (typeof v === "string" ? v : "");
const text = (v: JsonValue | undefined): string => (v === undefined || v === null ? "" : String(v));

function entryOf(v: JsonValue | undefined): WfEntry | undefined {
  if (!isObject(v)) return undefined;
  return { set: v.set === true, value: v.value ?? null, line: text(v.line), form: v.form === "steps" ? "steps" : "mode" };
}

function overrideOf(v: JsonValue): WfOverride | null {
  if (!isObject(v)) return null;
  return {
    slot: typeof v.slot === "string" ? v.slot : null,
    source: text(v.source),
    title: text(v.title),
    repo: text(v.repo),
    line: text(v.line),
    error: text(v.error),
  };
}

export function asWorkflow(v: JsonValue | undefined): WfData | null {
  if (!isObject(v)) return null;
  const slots: WfData["slots"] = {};
  const raw = isObject(v.slots) ? v.slots : {};
  for (const slot of WF_SLOTS) {
    const e = entryOf(raw[slot]);
    if (e) slots[slot] = e;
  }
  const list = (x: JsonValue | undefined) => (Array.isArray(x) ? x : []);
  return {
    configPath: text(v.configPath),
    configError: text(v.configError),
    configProblems: list(v.configProblems).map(text).filter(Boolean),
    slots,
    skills: list(v.skills).map((s) => (isObject(s) ? text(s.name) : "")).filter(Boolean),
    repoOverrides: list(v.repoOverrides).flatMap((o) => overrideOf(o) ?? []),
    projectsError: text(v.projectsError),
    modelsRev: typeof v.modelsRev === "number" ? v.modelsRev : null,
    modelsSession: v.modelsSession ?? null,
  };
}

export function stepsSeed(mode: string, skill: string): JsonObject {
  const steps: JsonObject[] = [{ id: "merge", kind: "builtin", gate: "always", scope: "pr" }];
  if (mode === "tag-deploy") steps.push({ id: "deploy", kind: "skill", skill: skill || "", gate: "chain", scope: "pr", watch: true });
  return { steps, closeAfter: "ticket" };
}

export function draftsFrom(data: WfData | null): Drafts {
  const entry = (slot: WorkflowSlot) => data?.slots[slot];
  const valueOf = (slot: WorkflowSlot) => {
    const e = entry(slot);
    return e && e.set ? e.value : undefined;
  };
  const review = valueOf("review");
  const passes = valueOf("passes");
  const creds = valueOf("credentials");
  const del = valueOf("delivery");
  const raw = isObject(del) ? del : {};
  const form = entry("delivery")?.form === "steps" ? "steps" : "mode";
  const mode = raw.mode === "tag-deploy" ? "tag-deploy" : "merge";
  const skill = str(raw.skill);
  return {
    review: review === undefined ? "" : review === null ? WF_NONE : String(review),
    passes: Array.isArray(passes) ? passes.map((p) => String(p)) : [],
    credentials: Array.isArray(creds) ? creds.map((c) => ({ match: isObject(c) ? text(c.match) : "", skill: isObject(c) ? text(c.skill) : "" })) : [],
    delivery: { form, mode, skill, json: JSON.stringify(form === "steps" ? raw : stepsSeed(mode, skill), null, 2), jsonEdited: form === "steps" },
  };
}

export function draftFrom<S extends WorkflowSlot>(data: WfData | null, slot: S): Drafts[S] {
  return draftsFrom(data)[slot];
}

export function withDraft<S extends WorkflowSlot>(draft: SlotDrafts, slot: S, value: Drafts[S] | undefined): SlotDrafts {
  const next: SlotDrafts = { ...draft };
  next[slot] = value;
  return next;
}

export function jsonProblem(source: string): string {
  let v: unknown;
  try {
    v = JSON.parse(source);
  } catch (err) {
    return "Not valid JSON: " + (err instanceof Error ? err.message : String(err));
  }
  if (!isObject(v)) return "The delivery block must be a JSON object.";
  return "";
}

export function payload(slot: WorkflowSlot, draft: SlotDrafts): JsonValue {
  switch (slot) {
    case "review":
      return draft.review === WF_NONE ? null : (draft.review ?? "");
    case "passes":
      return (draft.passes ?? []).slice();
    case "credentials":
      return (draft.credentials ?? []).map((c) => ({ match: c.match, skill: c.skill }));
    case "delivery": {
      const d = draft.delivery;
      if (!d) return { mode: "merge" };
      if (d.form === "steps") return JSON.parse(d.json) as JsonValue;
      return d.mode === "tag-deploy" ? { mode: "tag-deploy", skill: d.skill } : { mode: "merge" };
    }
  }
}

export function draftProblem(slot: WorkflowSlot, draft: SlotDrafts): string {
  if (slot === "review") return draft.review ? "" : "Choose a reviewer, or none.";
  if (slot === "credentials") {
    const i = (draft.credentials ?? []).findIndex((c) => !c.match || !c.skill);
    return i < 0 ? "" : "Give row " + (i + 1) + " a pattern and a skill.";
  }
  if (slot === "delivery") {
    const d = draft.delivery;
    if (d?.form === "steps") return jsonProblem(d.json);
    if (d?.mode === "tag-deploy" && !d.skill) return "Choose the deploy skill.";
  }
  return "";
}

export interface WfOption {
  value: string;
  label: string;
}

export function options(names: string[], current: string, lead: WfOption[] = []): WfOption[] {
  const opts = lead.concat(names.map((n) => ({ value: n, label: n })));
  if (current && current !== WF_NONE && !names.includes(current)) opts.push({ value: current, label: current + " (not installed)" });
  return opts;
}

export function currentLine(data: WfData | null, slot: WorkflowSlot): string {
  const e = data?.slots[slot];
  return e ? e.line.replace(/^[a-z]+: /, "") : "";
}

export function sourceLabel(src: string): string {
  if (src === "user") return "user config";
  if (src === "board") return "board setting";
  if (src === "default") return "default";
  return src;
}

export interface OverrideLine {
  text: string;
  bad: boolean;
}

export function overridesFor(data: WfData | null, slot: WorkflowSlot): OverrideLine[] {
  return (data?.repoOverrides ?? [])
    .filter((o) => o.slot === slot || o.slot === null)
    .map((o) => {
      const label = o.repo ? o.title + " (" + o.repo + ")" : o.title;
      return o.error
        ? { text: label + ": " + sourceLabel(o.source) + " - " + o.error, bad: true }
        : { text: label + ": " + sourceLabel(o.source) + " sets " + o.line.replace(/^[a-z]+: /, ""), bad: false };
    });
}

export function rowErrors(slot: WorkflowSlot, message: string): RowErrors {
  const out: RowErrors = {};
  if (slot !== "credentials") return out;
  const heads = [...message.matchAll(/(?:config\.json\.)?credentials\[(\d+)\](?:\.(?:match|skill))?: /g)];
  heads.forEach((m, k) => {
    const next = heads[k + 1];
    const end = next ? next.index : message.length;
    const said = message.slice(m.index + m[0].length, end).replace(/; $/, "");
    const i = Number(m[1]);
    out[i] = out[i] ? out[i] + "; " + said : said;
  });
  return out;
}

export function snapshotIsOlder(s: WfState, d: WfData, seq: number): boolean {
  const old = s.data;
  if (!old || d.modelsSession !== old.modelsSession) return seq < s.appliedSeq;
  if (d.modelsRev !== old.modelsRev) return (d.modelsRev ?? 0) < (old.modelsRev ?? 0);
  return seq < s.appliedSeq;
}

export function applySnapshot(s: WfState, d: WfData, seq: number): WfState | null {
  if (snapshotIsOlder(s, d, seq)) return null;
  const fresh = draftsFrom(d);
  let draft = s.draft;
  for (const slot of WF_SLOTS) if (!s.dirty[slot] || draft[slot] === undefined) draft = withDraft(draft, slot, fresh[slot]);
  return { ...s, data: d, appliedSeq: Math.max(seq, s.appliedSeq), loadErr: "", draft };
}

export interface WfStash {
  draft: SlotDrafts;
  held?: WorkflowSlot[];
}

const texts = (v: unknown): string[] =>
  typeof v === "string" ? [v] : Array.isArray(v) ? v.flatMap(texts) : v && typeof v === "object" ? Object.values(v).flatMap(texts) : [];

export function wfStash(s: WfState): WfStash | null {
  let draft: SlotDrafts = {};
  const held: WorkflowSlot[] = [];
  for (const slot of WF_SLOTS) {
    const d = s.draft[slot];
    if (!s.dirty[slot] || d === undefined) continue;
    if (texts(d).some(secretText)) held.push(slot);
    else draft = withDraft(draft, slot, d);
  }
  if (!Object.keys(draft).length && !held.length) return null;
  return held.length ? { draft, held } : { draft };
}

export function wfRestore(v: WfStash | null): WfState {
  if (!v || !v.draft || typeof v.draft !== "object") return EMPTY_STATE;
  const slots = WF_SLOTS.filter((slot) => v.draft[slot] !== undefined);
  const held = WF_SLOTS.filter((slot) => v.held?.includes(slot));
  const flag = <T,>(x: T) => Object.fromEntries(slots.map((slot) => [slot, x]));
  const lost = Object.fromEntries(held.map((slot) => [slot, { text: "Your edit from before you signed in was not kept: it may hold a secret.", tone: "bad" as const }]));
  return { ...EMPTY_STATE, draft: v.draft, dirty: flag(true), msg: { ...flag({ text: "Unsaved. Kept from before you signed in." }), ...lost } };
}

export function resetDrafts(s: WfState): WfState {
  return { ...s, draft: s.data ? draftsFrom(s.data) : {}, dirty: {}, msg: {}, rowErr: {} };
}

export function seedMissing(s: WfState): WfState {
  if (!s.data) return s;
  const fresh = draftsFrom(s.data);
  let draft = s.draft;
  for (const slot of WF_SLOTS) if (draft[slot] === undefined) draft = withDraft(draft, slot, fresh[slot]);
  return draft === s.draft ? s : { ...s, draft };
}

export function editDraft<S extends WorkflowSlot>(s: WfState, slot: S, change: (d: Drafts[S]) => Drafts[S]): WfState {
  const cur = s.draft[slot];
  if (cur === undefined) return s;
  return {
    ...s,
    draft: withDraft(s.draft, slot, change(cur)),
    dirty: { ...s.dirty, [slot]: true },
    rowErr: { ...s.rowErr, [slot]: {} },
    msg: { ...s.msg, [slot]: null },
  };
}

export function saveBlocked(s: WfState, slot: WorkflowSlot): boolean {
  return !s.data || !!s.busy[slot] || !!draftProblem(slot, s.draft);
}

export function clearBlocked(s: WfState, slot: WorkflowSlot): boolean {
  const entry = s.data?.slots[slot];
  return !entry || !!s.busy[slot] || !entry.set;
}

export function setDeliveryForm(d: DeliveryDraft, form: "mode" | "steps"): DeliveryDraft {
  if (form === d.form) return d;
  const json = form === "steps" && !d.jsonEdited ? JSON.stringify(stepsSeed(d.mode, d.skill), null, 2) : d.json;
  return { ...d, form, json };
}

export function move<T>(list: T[], from: number, to: number): T[] {
  const next = list.slice();
  const [item] = next.splice(from, 1);
  if (item !== undefined) next.splice(to, 0, item);
  return next;
}
