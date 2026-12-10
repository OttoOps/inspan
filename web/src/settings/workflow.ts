import { WORKFLOW_SLOTS, type WorkflowSlot } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { BLANK_FORM, effortChoice, modelChoice, modelOf, pick, poolChoice, providerChoice, type Choice, type ModelsData, type PickerForm, type ProviderModel } from "./models";
import { secretText } from "./stashKey";

export const WF_SLOTS = WORKFLOW_SLOTS;
const SUB_SLOTS: readonly WorkflowSlot[] = ["reviewer", "reviewArgs"];
export const WF_SECTIONS = WF_SLOTS.filter((slot) => !SUB_SLOTS.includes(slot));
export const WF_NONE = "\u0000none";

export const WF_TITLES: Record<WorkflowSlot, string> = {
  review: "Review",
  reviewer: "Reviewer model",
  reviewArgs: "Review arguments",
  passes: "Passes",
  credentials: "Credential renewal",
  delivery: "Delivery",
};

export const WF_HELP: Record<WorkflowSlot, string> = {
  review: "The skill a worker runs on its branch before it opens the PR. None turns the review off; Clear returns to the default reviewer and removes its arguments.",
  reviewer:
    "The model the review skill runs its reviewer on: one model, a pool, or an ordered list to fall back through. With a list, Inspan takes the first entry that can run and is of another model family than the worker. When every entry that can run shares the worker's family, it takes the first of them and warns that the review is not independent.",
  reviewArgs:
    "The arguments a worker passes to the review skill, saved as review.args beside the skill. With review-loop, rounds sets how many review rounds run, 3 unless set. The loop may add up to 2 more while a blocker or should finding about security, permissions, auth, data loss, or state or concurrency stays open with evidence, or when you ask for them. Focus adds a line to each reviewer's brief. Saving or clearing the arguments leaves the review skill as it is; choosing a different review skill removes them.",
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
  off: boolean;
  skillDefault: string;
  skill: string;
}

export interface WfOverride {
  slot: string | null;
  source: string;
  layer: "repo" | "user";
  title: string;
  repo: string;
  line: string;
  error: string;
  key: string;
}

export interface WfUserRepo {
  key: string;
  value: JsonObject;
  errors: { slot: string | null; error: string }[];
  editable: boolean;
}

export interface WfRepoChoice {
  key: string;
  title: string;
  kind: "project" | "ticket";
}

export interface WfData {
  configPath: string;
  configError: string;
  configProblems: string[];
  slots: Partial<Record<WorkflowSlot, WfEntry>>;
  skills: string[];
  repoOverrides: WfOverride[];
  shadowedOverrides: WfOverride[];
  userRepos: WfUserRepo[];
  repoChoices: WfRepoChoice[];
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

export interface ReviewArgsDraft {
  skill: string;
  form: "loop" | "raw";
  rounds: string;
  focus: string;
  raw: string;
}

export interface Drafts {
  review: string;
  reviewer: PickerForm[];
  reviewArgs: ReviewArgsDraft;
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
  return {
    set: v.set === true,
    value: v.value ?? null,
    line: text(v.line),
    form: v.form === "steps" ? "steps" : "mode",
    off: isObject(v.effective) && v.effective.skill === null,
    skillDefault: text(v.skillDefault),
    skill: text(v.skill),
  };
}

function overrideOf(v: JsonValue): WfOverride | null {
  if (!isObject(v)) return null;
  return {
    slot: typeof v.slot === "string" ? v.slot : null,
    source: text(v.source),
    layer: v.layer === "user" ? "user" : "repo",
    title: text(v.title),
    repo: text(v.repo),
    line: text(v.line),
    error: text(v.error),
    key: text(v.key),
  };
}

function userRepoOf(v: JsonValue): WfUserRepo | null {
  if (!isObject(v) || typeof v.key !== "string" || !v.key) return null;
  const errors = (Array.isArray(v.errors) ? v.errors : []).flatMap((e) =>
    isObject(e) && typeof e.error === "string" ? [{ slot: typeof e.slot === "string" ? e.slot : null, error: e.error }] : [],
  );
  return { key: v.key, value: isObject(v.value) ? v.value : {}, errors, editable: v.editable !== false };
}

function repoChoiceOf(v: JsonValue): WfRepoChoice | null {
  if (!isObject(v) || typeof v.key !== "string" || !v.key) return null;
  return { key: v.key, title: text(v.title), kind: v.kind === "project" ? "project" : "ticket" };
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
    shadowedOverrides: list(v.shadowedOverrides).flatMap((o) => overrideOf(o) ?? []),
    userRepos: list(v.userRepos).flatMap((u) => userRepoOf(u) ?? []),
    repoChoices: list(v.repoChoices).flatMap((c) => repoChoiceOf(c) ?? []),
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
  const reviewer = valueOf("reviewer");
  const args = valueOf("reviewArgs");
  const passes = valueOf("passes");
  const creds = valueOf("credentials");
  const del = valueOf("delivery");
  const raw = isObject(del) ? del : {};
  const form = entry("delivery")?.form === "steps" ? "steps" : "mode";
  const mode = raw.mode === "tag-deploy" ? "tag-deploy" : "merge";
  const skill = str(raw.skill);
  return {
    review: review === undefined ? "" : review === null ? WF_NONE : isObject(review) ? text(review.skill) : String(review),
    reviewer: reviewerRows(reviewer),
    reviewArgs: reviewArgsDraft(entry("reviewArgs")?.skill ?? "", typeof args === "string" ? args : ""),
    passes: Array.isArray(passes) ? passes.map((p) => String(p)) : [],
    credentials: Array.isArray(creds) ? creds.map((c) => ({ match: isObject(c) ? text(c.match) : "", skill: isObject(c) ? text(c.skill) : "" })) : [],
    delivery: { form, mode, skill, json: JSON.stringify(form === "steps" ? raw : stepsSeed(mode, skill), null, 2), jsonEdited: form === "steps" },
  };
}

export const isReviewLoop = (skill: string): boolean => skill.split(":").pop() === "review-loop";

export function parseLoopArgs(args: string): { rounds: string; focus: string } | null {
  if (/[\r\n]/.test(args)) return null;
  let rest = args.trim();
  let rounds: string | null = null;
  while (rest) {
    const m = /^([a-z]+)=(\S*)\s*/.exec(rest);
    if (!m) return null;
    if (m[1] === "focus") return { rounds: rounds ?? "", focus: rest.slice("focus=".length).trim() };
    if (m[1] !== "rounds" || rounds !== null || !m[2]) return null;
    rounds = m[2];
    rest = rest.slice(m[0].length);
  }
  return { rounds: rounds ?? "", focus: "" };
}

export function reviewArgsDraft(skill: string, args: string): ReviewArgsDraft {
  const loop = isReviewLoop(skill) ? parseLoopArgs(args) : null;
  return loop ? { skill, form: "loop", ...loop, raw: args } : { skill, form: "raw", rounds: "", focus: "", raw: args };
}

export function loopArgs(rounds: string, focus: string): string {
  return [rounds.trim() && "rounds=" + rounds.trim(), focus.trim() && "focus=" + focus.trim()].filter(Boolean).join(" ");
}

export function fitArgs(d: ReviewArgsDraft, skill: string): ReviewArgsDraft {
  const loop = isReviewLoop(skill);
  if (loop && d.form === "raw") {
    const parsed = parseLoopArgs(d.raw);
    return parsed ? { skill, form: "loop", ...parsed, raw: d.raw } : { ...d, skill };
  }
  if (!loop && d.form === "loop") return { skill, form: "raw", rounds: "", focus: "", raw: loopArgs(d.rounds, d.focus) };
  return { ...d, skill };
}

function reviewerRows(v: JsonValue | undefined): PickerForm[] {
  const row = (x: JsonValue): PickerForm => {
    if (!isObject(x)) return { ...BLANK_FORM };
    if ("pool" in x) return { ...BLANK_FORM, mode: "pool", pool: text(x.pool) };
    return { ...BLANK_FORM, provider: text(x.provider), model: text(x.model), effort: text(x.effort) };
  };
  if (Array.isArray(v)) return v.map(row);
  return isObject(v) ? [row(v)] : [];
}

function anyModels(d: ModelsData | null): ProviderModel[] {
  const seen = new Map<string, { efforts: string[]; defaults: Set<string> }>();
  for (const p of d?.providers ?? [])
    for (const m of p.models ?? []) {
      const got = seen.get(m.id) ?? { efforts: [], defaults: new Set<string>() };
      for (const e of m.efforts ?? []) if (!got.efforts.includes(e)) got.efforts.push(e);
      got.defaults.add(m.defaultEffort ?? "");
      seen.set(m.id, got);
    }
  return [...seen].map(([id, m]) => ({ id, efforts: m.efforts, defaultEffort: m.defaults.size === 1 ? [...m.defaults][0] || null : null }));
}

export function reviewerProviderChoice(d: ModelsData | null): Choice {
  const base = providerChoice(d);
  if (base.disabled) return base;
  return { options: [{ value: "", label: "Any instance with the model" }, ...base.options], disabled: false };
}

export function reviewerModelChoice(d: ModelsData | null, provider: string): Choice {
  if (provider) return modelChoice(d, provider);
  const models = anyModels(d);
  if (!models.length) return { options: [{ value: "", label: "No models listed" }], disabled: true };
  return { options: models.map((m) => ({ value: m.id, label: m.id })), disabled: false };
}

export function reviewerModelOf(d: ModelsData | null, provider: string, model: string): ProviderModel | null {
  if (provider) return modelOf(d, provider, model);
  const models = anyModels(d);
  return models.find((m) => m.id === model) ?? models[0] ?? null;
}

export function settleReviewer(d: ModelsData | null, want: PickerForm): PickerForm {
  const provider = want.provider ? pick(providerChoice(d).options, want.provider) : "";
  const model = pick(reviewerModelChoice(d, provider).options, want.model);
  const effort = pick(effortChoice(reviewerModelOf(d, provider, model)).options, want.effort);
  const pool = pick(poolChoice(d).options, want.pool);
  return { mode: want.mode, provider, model, effort, pool };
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
    case "reviewer":
      return (draft.reviewer ?? []).map((r): JsonObject => {
        if (r.mode === "pool") return { mode: "pool", pool: r.pool };
        const body: JsonObject = r.provider ? { mode: "model", provider: r.provider, model: r.model } : { mode: "model", model: r.model };
        if (r.effort) body.effort = r.effort;
        return body;
      });
    case "reviewArgs": {
      const a = draft.reviewArgs;
      if (!a) return null;
      return { skill: a.skill, args: a.form === "loop" ? loopArgs(a.rounds, a.focus) : a.raw };
    }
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
  if (slot === "reviewer") {
    const rows = draft.reviewer ?? [];
    if (!rows.length) return "Add a reviewer model, or Clear to use the review skill's default.";
    const i = rows.findIndex((r) => (r.mode === "pool" ? !r.pool : !r.model));
    return i < 0 ? "" : "Give reviewer " + (i + 1) + (rows[i]?.mode === "pool" ? " a pool." : " a model.");
  }
  if (slot === "reviewArgs") {
    const a = draft.reviewArgs;
    if (!a) return "";
    if (a.form === "raw") return a.raw.trim() ? "" : "Give the arguments, or Clear to remove them.";
    if (a.rounds.trim() && !/^[1-9]\d*$/.test(a.rounds.trim())) return "Rounds must be a whole number of 1 or more.";
    return a.rounds.trim() || a.focus.trim() ? "" : "Set rounds or a focus, or Clear to remove the arguments.";
  }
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

export const USER_REPO_SOURCE = "user repo override";

export function sourceLabel(src: string): string {
  if (src === "user") return "user config";
  if (src === USER_REPO_SOURCE) return "your repo override";
  if (src === "board") return "board setting";
  if (src === "default") return "default";
  return src;
}

export interface OverrideRow {
  id: string;
  name: string;
  where: string;
  source: string;
  text: string;
  error: string;
  shadowed: boolean;
  key: string | null;
  value: JsonValue | undefined;
  fixInFile: boolean;
}

export function overrideValue(entry: JsonObject, slot: WorkflowSlot): JsonValue | undefined {
  if (slot === "reviewer") return isObject(entry.models) ? entry.models.reviewer : undefined;
  if (slot === "reviewArgs") return isObject(entry.review) ? entry.review.args : undefined;
  return entry[slot];
}

export function reviewSkillOf(entry: JsonObject | undefined): string {
  const r = entry?.review;
  if (typeof r === "string") return r;
  return isObject(r) && typeof r.skill === "string" ? r.skill : "";
}

const lineText = (line: string) => line.replace(/^(?:model )?[a-z]+: /, "");

function modelLabel(v: JsonValue): string {
  if (!isObject(v)) return JSON.stringify(v);
  if (typeof v.pool === "string") return "pool " + v.pool;
  return [v.provider ? text(v.provider) + "/" : "", text(v.model), v.effort ? " " + text(v.effort) : ""].join("");
}

export function valueSummary(slot: WorkflowSlot, v: JsonValue | undefined): string {
  if (v === undefined) return "";
  switch (slot) {
    case "review":
      if (v === null) return "none (review off)";
      if (typeof v === "string") return v;
      return isObject(v) && typeof v.skill === "string" ? v.skill : JSON.stringify(v);
    case "reviewer":
      return Array.isArray(v) ? v.map(modelLabel).join(", ") : modelLabel(v);
    case "reviewArgs":
      return typeof v === "string" ? v : JSON.stringify(v);
    case "passes":
      return Array.isArray(v) ? (v.length ? v.map(text).join(", ") : "none") : JSON.stringify(v);
    case "credentials":
      if (!Array.isArray(v)) return JSON.stringify(v);
      return v.length ? v.map((c) => (isObject(c) ? text(c.match) + " -> " + text(c.skill) : JSON.stringify(c))).join("; ") : "none";
    case "delivery":
      if (!isObject(v)) return JSON.stringify(v);
      if (Array.isArray(v.steps)) return "steps: " + v.steps.map((x) => (isObject(x) ? text(x.id) : "?")).join(", ");
      return [text(v.mode), text(v.skill)].filter(Boolean).join(" ");
  }
}

const asciiLower = (s: string) => s.replace(/[A-Z]/g, (c) => c.toLowerCase());
const sameKey = (a: string, b: string) => asciiLower(a) === asciiLower(b);

export function overrideRows(data: WfData | null, slot: WorkflowSlot): OverrideRow[] {
  if (!data) return [];
  const forSlot = (o: WfOverride) => o.slot === slot || (o.slot === null && !SUB_SLOTS.includes(slot));
  const projectOf = (key: string) => data.repoChoices.find((c) => c.kind === "project" && sameKey(c.key, key))?.title ?? "";
  const rows: OverrideRow[] = [];
  for (const u of data.userRepos) {
    const value = overrideValue(u.value, slot);
    const own = u.errors.filter((e) => e.slot === slot);
    if (value === undefined && !own.length) continue;
    const error = own
      .concat(u.errors.filter((e) => e.slot === null))
      .map((e) => e.error)
      .join("; ");
    const live = data.repoOverrides.find((o) => o.layer === "user" && o.slot === slot && o.key === u.key);
    rows.push({
      id: "user:" + u.key,
      name: projectOf(u.key) || u.key,
      where: projectOf(u.key) ? u.key : "",
      source: sourceLabel(USER_REPO_SOURCE),
      text: live && live.line ? lineText(live.line) : valueSummary(slot, value),
      error,
      shadowed: false,
      key: u.key,
      fixInFile: !u.editable,
      value,
    });
  }
  const repoRow = (o: WfOverride, shadowed: boolean, i: number): OverrideRow => ({
    id: (shadowed ? "shadowed:" : "repo:") + i,
    name: o.title,
    where: o.repo,
    source: sourceLabel(o.source),
    text: o.error ? "" : lineText(o.line),
    error: o.error,
    shadowed,
    key: null,
    fixInFile: false,
    value: undefined,
  });
  data.repoOverrides.forEach((o, i) => {
    if (o.layer !== "user" && forSlot(o)) rows.push(repoRow(o, false, i));
  });
  data.shadowedOverrides.forEach((o, i) => {
    if (forSlot(o)) rows.push(repoRow(o, true, i));
  });
  return rows;
}

export function overrideProblem(slot: WorkflowSlot, draft: SlotDrafts): string {
  if (slot === "reviewer" && !(draft.reviewer ?? []).length) return "Add a reviewer model.";
  return draftProblem(slot, draft).replace(/, or Clear to [^.]*\./, ".");
}

export interface RepoOption {
  key: string;
  label: string;
}

export function repoOptions(data: WfData | null): RepoOption[] {
  const choices = data?.repoChoices ?? [];
  const saved = (data?.userRepos ?? []).filter((u) => u.editable);
  const label = (key: string, c: WfRepoChoice | undefined) => (!c ? key + " (saved override)" : c.kind === "project" && c.title ? c.title + " (" + key + ")" : key + " (board tickets)");
  const out: RepoOption[] = saved.map((u) => ({ key: u.key, label: label(u.key, choices.find((c) => sameKey(c.key, u.key))) }));
  for (const c of choices) if (!saved.some((u) => sameKey(u.key, c.key))) out.push({ key: c.key, label: label(c.key, c) });
  return out.sort((a, b) => a.key.toLowerCase().localeCompare(b.key.toLowerCase()));
}

export function savedKey(data: WfData | null, key: string): string | null {
  const saved = data?.userRepos ?? [];
  return (saved.find((u) => u.key === key) ?? saved.find((u) => sameKey(u.key, key)))?.key ?? null;
}

export function userEntry(data: WfData | null, key: string): JsonObject | undefined {
  const k = savedKey(data, key);
  return data?.userRepos.find((u) => u.key === k)?.value;
}

export function overrideDraft<S extends WorkflowSlot>(slot: S, value: JsonValue | undefined, reviewSkill: string): Drafts[S] {
  const entry = (v: JsonValue | undefined, skill = ""): WfEntry => ({
    set: v !== undefined,
    value: v ?? null,
    line: "",
    form: isObject(v) && !("mode" in v && Object.keys(v).every((k) => k === "mode" || (k === "skill" && v.mode === "tag-deploy"))) ? "steps" : "mode",
    off: false,
    skillDefault: "",
    skill,
  });
  const data: WfData = {
    configPath: "",
    configError: "",
    configProblems: [],
    slots: { [slot]: entry(value), reviewArgs: entry(slot === "reviewArgs" ? value : undefined, reviewSkill) },
    skills: [],
    repoOverrides: [],
    shadowedOverrides: [],
    userRepos: [],
    repoChoices: [],
    projectsError: "",
    modelsRev: null,
    modelsSession: null,
  };
  return draftFrom(data, slot);
}

export function rowErrors(slot: WorkflowSlot, message: string): RowErrors {
  const out: RowErrors = {};
  if (slot === "reviewer") {
    const m = /^reviewer (\d+): (.*)$/s.exec(message);
    if (m) out[Number(m[1]) - 1] = m[2] ?? "";
    return out;
  }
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
  const skill = d.slots.reviewArgs?.skill ?? "";
  const args = draft.reviewArgs;
  if (args && (!s.data || skill !== (s.data.slots.reviewArgs?.skill ?? ""))) draft = withDraft(draft, "reviewArgs", fitArgs(args, skill));
  return { ...s, data: d, appliedSeq: Math.max(seq, s.appliedSeq), loadErr: "", draft };
}

export interface WfStash {
  draft: SlotDrafts;
  held?: WorkflowSlot[];
}

const texts = (v: unknown): string[] =>
  typeof v === "string" ? [v] : Array.isArray(v) ? v.flatMap(texts) : v && typeof v === "object" ? Object.values(v).flatMap(texts) : [];

export const draftHoldsSecret = (d: SlotDrafts): boolean => texts(d).some(secretText);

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

const PAIRED: Partial<Record<WorkflowSlot, WorkflowSlot>> = { review: "reviewArgs", reviewArgs: "review" };

export function busyFor(s: WfState, slot: WorkflowSlot): boolean {
  const pair = PAIRED[slot];
  return !!s.busy[slot] || (pair !== undefined && !!s.busy[pair]);
}

export function saveBlocked(s: WfState, slot: WorkflowSlot): boolean {
  return !s.data || busyFor(s, slot) || !!draftProblem(slot, s.draft);
}

export function clearBlocked(s: WfState, slot: WorkflowSlot): boolean {
  const entry = s.data?.slots[slot];
  return !entry || busyFor(s, slot) || !entry.set;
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
