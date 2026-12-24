import { WORKFLOW_SLOTS, type WorkflowSlot } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { plain } from "../panes/markdown";
import { BLANK_FORM, effortChoice, modelChoice, modelOf, pick, poolChoice, providerChoice, settle, type Choice, type ModelsData, type PickerForm, type Provider, type ProviderModel } from "./models";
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
  review: "Set the review skill, model and arguments.",
  reviewer: "Choose a model, a pool or a list of reviewers in fallback order.",
  reviewArgs: "Set options for the saved review skill. Changing the skill removes these arguments.",
  passes: "Run skills before publishing work or text.",
  credentials: "Run a renewal skill when a command fails.",
  delivery: "Merge, tag or deploy a pull request.",
};

type JsonObject = { [key in string]: JsonValue };

export interface WfEntry {
  set: boolean;
  value: JsonValue;
  line: string;
  form: "mode" | "steps";
  off: boolean;
  effective?: JsonObject;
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

export interface WfTier {
  name: string;
  builtin: boolean;
  set: boolean;
  editable: boolean;
  value: JsonValue;
  defaultValue: JsonValue;
  defaultLine: string;
  source: string;
  target: string;
  line: string;
  problems: string[];
}

export interface WfRole {
  role: string;
  description: string;
  side: string;
  needs: string[];
  tier: string;
  seats: number;
  minFamilies: number;
  set: boolean;
  binding: JsonValue;
  effectiveBinding?: JsonValue | undefined;
  source: string;
  via: string;
  target: string;
  line: string;
  info: string[];
  problems: string[];
  warnings: string[];
}

export interface WfUnusedRoleBinding {
  role: string;
  binding: JsonValue;
  editable: boolean;
  unused: boolean;
  warning: string;
  problems: string[];
}

export interface WfRepoRoles {
  projectId: string | null;
  title: string;
  repo: string | null;
  key: string | null;
  editable: boolean;
  catalog: string;
  roles: WfRole[];
  unusedBindings: WfUnusedRoleBinding[];
  problems: string[];
}

export type BindingMode = "model" | "pool" | "tier" | "list";

export interface BindingDraft {
  mode: BindingMode;
  single: PickerForm;
  tier: string;
  list: PickerForm[];
}

export interface WfData {
  configPath: string;
  configError: string;
  configProblems: string[];
  slots: Partial<Record<WorkflowSlot, WfEntry>>;
  tiers: WfTier[];
  tiersProblems: string[];
  roles: WfRepoRoles[];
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
const said = (v: JsonValue | undefined): string => plain(text(v));

function entryOf(v: JsonValue | undefined): WfEntry | undefined {
  if (!isObject(v)) return undefined;
  return {
    set: v.set === true,
    value: v.value ?? null,
    line: said(v.line),
    form: v.form === "steps" ? "steps" : "mode",
    off: isObject(v.effective) && v.effective.skill === null,
    effective: isObject(v.effective) ? v.effective : undefined,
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
    line: said(v.line),
    error: said(v.error),
    key: text(v.key),
  };
}

function userRepoOf(v: JsonValue): WfUserRepo | null {
  if (!isObject(v) || typeof v.key !== "string" || !v.key) return null;
  const errors = (Array.isArray(v.errors) ? v.errors : []).flatMap((e) =>
    isObject(e) && typeof e.error === "string" ? [{ slot: typeof e.slot === "string" ? e.slot : null, error: plain(e.error) }] : [],
  );
  return { key: v.key, value: isObject(v.value) ? v.value : {}, errors, editable: v.editable !== false };
}

function repoChoiceOf(v: JsonValue): WfRepoChoice | null {
  if (!isObject(v) || typeof v.key !== "string" || !v.key) return null;
  return { key: v.key, title: text(v.title), kind: v.kind === "project" ? "project" : "ticket" };
}

function stringList(v: JsonValue | undefined): string[] {
  return Array.isArray(v) ? v.map(text).filter(Boolean) : [];
}

const saidList = (v: JsonValue | undefined): string[] => stringList(v).map(plain);

function tierOf(v: JsonValue): WfTier | null {
  if (!isObject(v) || typeof v.name !== "string") return null;
  return {
    name: v.name,
    builtin: v.builtin === true,
    set: v.set === true,
    editable: v.editable !== false && v.name.length > 0,
    value: v.value ?? null,
    defaultValue: v.default ?? null,
    defaultLine: said(v.defaultLine),
    source: text(v.source),
    target: text(v.target),
    line: said(v.line),
    problems: saidList(v.problems),
  };
}

function roleOf(v: JsonValue): WfRole | null {
  if (!isObject(v) || typeof v.role !== "string" || !v.role) return null;
  const binding = v.binding ?? null;
  const effectiveBinding = isObject(v.effective) && "binding" in v.effective ? (v.effective.binding ?? null) : undefined;
  return {
    role: v.role,
    description: said(v.description),
    side: text(v.side),
    needs: stringList(v.needs),
    tier: text(v.tier),
    seats: typeof v.seats === "number" ? v.seats : 1,
    minFamilies: typeof v.minFamilies === "number" ? v.minFamilies : 1,
    set: typeof v.set === "boolean" ? v.set : binding !== null,
    binding,
    ...(effectiveBinding !== undefined ? { effectiveBinding } : {}),
    source: text(v.source),
    via: text(v.via),
    target: text(v.target),
    line: said(v.line),
    info: saidList(v.info),
    problems: saidList(v.problems),
    warnings: saidList(v.warnings),
  };
}

function unusedBindingOf(v: JsonValue): WfUnusedRoleBinding | null {
  if (!isObject(v) || typeof v.role !== "string") return null;
  return {
    role: v.role,
    binding: v.binding ?? null,
    editable: v.editable !== false && v.role.length > 0,
    unused: v.unused === true,
    warning: said(v.warning),
    problems: saidList(v.problems),
  };
}

function repoRolesOf(v: JsonValue): WfRepoRoles | null {
  if (!isObject(v)) return null;
  return {
    projectId: typeof v.projectId === "string" ? v.projectId : null,
    title: text(v.title),
    repo: typeof v.repo === "string" ? v.repo : null,
    key: typeof v.key === "string" ? v.key : null,
    editable: v.editable === true,
    catalog: text(v.catalog),
    roles: (Array.isArray(v.roles) ? v.roles : []).flatMap((r) => roleOf(r) ?? []),
    unusedBindings: (Array.isArray(v.unusedBindings) ? v.unusedBindings : []).flatMap((u) => unusedBindingOf(u) ?? []),
    problems: saidList(v.problems),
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
    configError: said(v.configError),
    configProblems: saidList(v.configProblems),
    slots,
    tiers: list(v.tiers).flatMap((t) => tierOf(t) ?? []),
    tiersProblems: saidList(v.tiersProblems),
    roles: list(v.roles).flatMap((r) => repoRolesOf(r) ?? []),
    skills: list(v.skills).map((s) => (isObject(s) ? text(s.name) : "")).filter(Boolean),
    repoOverrides: list(v.repoOverrides).flatMap((o) => overrideOf(o) ?? []),
    shadowedOverrides: list(v.shadowedOverrides).flatMap((o) => overrideOf(o) ?? []),
    userRepos: list(v.userRepos).flatMap((u) => userRepoOf(u) ?? []),
    repoChoices: list(v.repoChoices).flatMap((c) => repoChoiceOf(c) ?? []),
    projectsError: said(v.projectsError),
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

function modelRow(x: JsonValue): PickerForm {
  if (!isObject(x)) return { ...BLANK_FORM };
  if ("pool" in x) return { ...BLANK_FORM, mode: "pool", pool: text(x.pool) };
  return { ...BLANK_FORM, provider: text(x.provider), model: text(x.model), effort: text(x.effort) };
}

function reviewerRows(v: JsonValue | undefined): PickerForm[] {
  if (Array.isArray(v)) return v.map(modelRow);
  return isObject(v) ? [modelRow(v)] : [];
}

function modelsFromProviders(providers: readonly Provider[]): ProviderModel[] {
  const seen = new Map<string, { efforts: string[]; defaults: Set<string> }>();
  for (const p of providers)
    for (const m of p.models ?? []) {
      const got = seen.get(m.id) ?? { efforts: [], defaults: new Set<string>() };
      for (const e of m.efforts ?? []) if (!got.efforts.includes(e)) got.efforts.push(e);
      got.defaults.add(m.defaultEffort ?? "");
      seen.set(m.id, got);
    }
  return [...seen].map(([id, m]) => ({ id, efforts: m.efforts, defaultEffort: m.defaults.size === 1 ? [...m.defaults][0] || null : null }));
}

function anyModels(d: ModelsData | null): ProviderModel[] {
  return modelsFromProviders(d?.providers ?? []);
}

function matchingProviders(d: ModelsData | null, provider: string): Provider[] {
  const all = d?.providers ?? [];
  if (!provider) return all;
  return all.filter((p) => p.id === provider || p.driver === provider);
}

export function isProviderDriver(d: ModelsData | null, provider: string): boolean {
  if (!provider) return false;
  const all = d?.providers ?? [];
  return !all.some((p) => p.id === provider) && all.some((p) => p.driver === provider);
}

export function isDriverWideProvider(d: ModelsData | null, provider: string): boolean {
  if (!provider) return false;
  const matched = matchingProviders(d, provider);
  if (!matched.length) return false;
  return isProviderDriver(d, provider) || (matched.length > 1 && matched.some((p) => p.driver === provider));
}

export function bindingProviderChoice(d: ModelsData | null, current: string): Choice {
  const base = reviewerProviderChoice(d);
  if (base.disabled) {
    if (!current) return base;
    return { options: [{ value: current, label: `${current} (not offered)` }], disabled: false };
  }
  const options = base.options.map((o) =>
    o.value && isDriverWideProvider(d, o.value) ? { value: o.value, label: `${o.label} (any ${o.value} instance)` } : o,
  );
  if (current && !options.some((o) => o.value === current)) {
    const label = isProviderDriver(d, current) ? `${current} (any ${current} instance)` : `${current} (not offered)`;
    options.push({ value: current, label });
  }
  return { options, disabled: false };
}

export function bindingModelChoice(d: ModelsData | null, provider: string): Choice {
  if (!provider) return reviewerModelChoice(d, "");
  const matched = matchingProviders(d, provider);
  if (matched.length === 1 && matched[0]!.id === provider) return modelChoice(d, provider);
  const models = modelsFromProviders(matched);
  if (!models.length) return { options: [{ value: "", label: "No models listed" }], disabled: true };
  return { options: models.map((m) => ({ value: m.id, label: m.id })), disabled: false };
}

export function bindingModelOf(d: ModelsData | null, provider: string, model: string): ProviderModel | null {
  if (!provider) return reviewerModelOf(d, "", model);
  const matched = matchingProviders(d, provider);
  if (matched.length === 1 && matched[0]!.id === provider) return modelOf(d, provider, model);
  const models = modelsFromProviders(matched);
  return models.find((m) => m.id === model) ?? models[0] ?? null;
}

export function settleBindingRow(d: ModelsData | null, want: PickerForm): PickerForm {
  const keepDriver = isProviderDriver(d, want.provider);
  const provider = !want.provider ? "" : keepDriver ? want.provider : pick(providerChoice(d).options, want.provider);
  const model = pick(bindingModelChoice(d, provider).options, want.model);
  const effort = pick(effortChoice(bindingModelOf(d, provider, model)).options, want.effort);
  const pool = pick(poolChoice(d).options, want.pool);
  return { mode: want.mode, provider, model, effort, pool };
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

function modelEntryPayload(r: PickerForm): JsonObject {
  if (r.mode === "pool") return { mode: "pool", pool: r.pool };
  const body: JsonObject = r.provider ? { mode: "model", provider: r.provider, model: r.model } : { mode: "model", model: r.model };
  if (r.effort) body.effort = r.effort;
  return body;
}

export function payload(slot: WorkflowSlot, draft: SlotDrafts): JsonValue {
  switch (slot) {
    case "review":
      return draft.review === WF_NONE ? null : (draft.review ?? "");
    case "reviewer":
      return (draft.reviewer ?? []).map(modelEntryPayload);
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

export function activeReview(data: WfData | null): string {
  const entry = data?.slots.review;
  if (!entry || entry.off) return "";
  const skill = entry.effective?.skill;
  if (isObject(skill)) return str(skill.name) || str(skill.ref);
  return typeof entry.value === "string" ? entry.value : isObject(entry.value) ? str(entry.value.skill) : "";
}

export function workflowSummary(data: WfData | null, slot: WorkflowSlot): string {
  const entry = data?.slots[slot];
  if (!entry) return "";
  const effective = entry.effective;
  const source = str(effective?.source) || (entry.set ? "user" : "default");
  const qualifier = sourceLabel(source);
  let value = currentLine(data, slot).replace(/ (?:\[user\]|\[default\])$/, "");
  if (slot === "review") {
    value = entry.off || (entry.set && entry.value === null) ? "Off" : activeReview(data) || value;
  } else if (slot === "reviewer") {
    if (!entry.set && !effective?.spec && !effective?.problem) return "Skill default";
    if (isObject(effective?.spec)) value = modelLabel(effective.spec);
    else value = value.replace(/^model reviewer: /, "");
  } else if (slot === "credentials" || slot === "passes") {
    const list = slot === "credentials" ? effective?.renewals : effective?.skills;
    const count = Array.isArray(list) ? list.length : null;
    if (count === 0) value = "None";
    else if (count) value = `${count} ${slot === "credentials" ? "rule" : "skill"}${count === 1 ? "" : "s"}`;
  } else if (slot === "delivery" && effective) {
    if (entry.form === "steps" && Array.isArray(effective.steps)) {
      const count = effective.steps.length;
      value = count ? `${count} step${count === 1 ? "" : "s"}` : "None";
    } else if (typeof effective.mode === "string") value = effective.mode;
  }
  if (value === "none") value = "None";
  return value ? `${value} · ${qualifier}` : "";
}

export const USER_REPO_SOURCE = "user repo override";

export function sourceLabel(src: string): string {
  if (src === "user") return "user config";
  if (src === USER_REPO_SOURCE) return "your repo override";
  if (src === "board") return "board setting";
  if (src === "default") return "default";
  if (src === "built-in tier") return "built-in default";
  if (src === "user tier") return "user tier";
  if (src === "role binding") return "role binding";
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
export const sameKey = (a: string, b: string) => asciiLower(a) === asciiLower(b);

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
    tiers: [],
    tiersProblems: [],
    roles: [],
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

export const valueHoldsSecret = (v: unknown): boolean => texts(v).some(secretText);
export const draftHoldsSecret = (d: SlotDrafts): boolean => valueHoldsSecret(d);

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

export const ROLE_WORD_CAP = 64;
const BUILTIN_TIER_NAMES = ["senior", "mid", "fast"] as const;

export function tierNameProblem(name: string, existing: readonly WfTier[] = []): string {
  const t = name.trim();
  if (!t) return "Give the tier a name.";
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(t)) return "Use letters, digits, -, _ or ., starting with a letter or digit.";
  if (t.length > ROLE_WORD_CAP) return `A tier name has at most ${ROLE_WORD_CAP} characters.`;
  const dup = existing.find((x) => sameKey(x.name, t));
  if (dup) return `Tier ${dup.name} already exists; edit it in the list.`;
  return "";
}

export function bindingSummary(v: JsonValue | undefined): string {
  if (v === undefined || v === null) return "";
  if (Array.isArray(v)) return v.map(modelLabel).join(", ");
  if (isObject(v) && typeof v.tier === "string") {
    return Object.keys(v).length === 1 ? `tier ${v.tier}` : JSON.stringify(v);
  }
  return modelLabel(v);
}

export function bindingIsActive(r: WfRole): boolean {
  if (!r.set) return false;
  if (r.effectiveBinding !== undefined) return r.effectiveBinding !== null;
  if (r.binding === null) return false;
  if (r.source === "role binding") return true;
  if (isObject(r.binding) && typeof r.binding.tier === "string" && Object.keys(r.binding).length === 1) {
    return r.via.toLowerCase() === `tiers.${r.binding.tier.toLowerCase()}`;
  }
  return false;
}

export function roleFallbackLabel(r: WfRole): string {
  if (r.via.startsWith("models.")) return `Fallback to ${r.via}`;
  if (r.source === "built-in tier" && !bindingIsActive(r)) return "Built-in default";
  return "";
}

export function tierChoice(tiers: readonly WfTier[], current: string): Choice {
  const editable = tiers.filter((t) => t.editable);
  const opts = editable.length
    ? editable.map((t) => ({ value: t.name, label: t.target ? `${t.name} (${t.target})` : t.name }))
    : BUILTIN_TIER_NAMES.map((name) => ({ value: name, label: name }));
  if (current && !opts.some((o) => o.value === current)) opts.push({ value: current, label: `${current} (not defined)` });
  return { options: opts, disabled: false };
}

function defaultSeedTier(tiers: readonly WfTier[] | undefined, want?: string): string {
  const editable = (tiers ?? []).filter((t) => t.editable);
  if (want) {
    const match = editable.find((t) => sameKey(t.name, want));
    if (match) return match.name;
    if ((BUILTIN_TIER_NAMES as readonly string[]).includes(want)) return want;
  }
  return editable[0]?.name ?? BUILTIN_TIER_NAMES[0];
}

function seededSingle(models: ModelsData | null, fallbackValue?: JsonValue): PickerForm {
  if (fallbackValue && isObject(fallbackValue) && ("model" in fallbackValue || "provider" in fallbackValue || "effort" in fallbackValue)) {
    const row = modelRow(fallbackValue);
    if (!models) return row;
    const offered = bindingModelChoice(models, row.provider).options.some((o) => o.value === row.model);
    if (offered) return row;
  }
  return models ? settle(models, BLANK_FORM) : { ...BLANK_FORM };
}

export function bindingDraftFrom(
  value: JsonValue | undefined,
  models: ModelsData | null,
  opts: { allowTier: boolean; fallbackValue?: JsonValue; defaultTier?: string; tiers?: readonly WfTier[] },
): BindingDraft {
  const seedTier = defaultSeedTier(opts.tiers, opts.defaultTier);
  const baseSingle = seededSingle(models, opts.fallbackValue);
  if (Array.isArray(value)) {
    const list = value.map(modelRow);
    return { mode: "list", single: list[0] ?? baseSingle, tier: seedTier, list };
  }
  if (isObject(value)) {
    if (opts.allowTier && typeof value.tier === "string") {
      const rawT = value.tier.trim();
      const canonical = (opts.tiers ?? []).find((t) => t.editable && sameKey(t.name, rawT))?.name ?? rawT;
      return { mode: "tier", single: baseSingle, tier: canonical, list: [] };
    }
    if ("pool" in value) {
      return { mode: "pool", single: modelRow(value), tier: seedTier, list: [] };
    }
    if ("model" in value || "provider" in value || "effort" in value) {
      return { mode: "model", single: modelRow(value), tier: seedTier, list: [] };
    }
  }
  return { mode: "model", single: baseSingle, tier: seedTier, list: [] };
}

export function switchBindingMode(d: BindingDraft, mode: BindingMode, models: ModelsData | null, tiers: readonly WfTier[] = []): BindingDraft {
  if (mode === d.mode) return d;
  if (mode === "list") {
    if (d.list.length) return { ...d, mode: "list" };
    const first = d.mode === "model" || d.mode === "pool" ? { ...d.single, mode: d.mode } : models ? settle(models, BLANK_FORM) : { ...BLANK_FORM };
    return { ...d, mode: "list", list: [first] };
  }
  if (mode === "tier") {
    return { ...d, mode: "tier", tier: d.tier || defaultSeedTier(tiers) };
  }
  const base: PickerForm = d.mode === "list" && d.list[0] ? { ...d.list[0], mode } : { ...d.single, mode };
  const single = models ? (mode === "model" && !base.model && !base.provider ? settle(models, BLANK_FORM) : settleBindingRow(models, base)) : base;
  return { ...d, mode, single };
}

export function bindingPayload(d: BindingDraft): JsonValue {
  if (d.mode === "tier") return { tier: d.tier.trim() };
  if (d.mode === "list") return d.list.map(modelEntryPayload);
  return modelEntryPayload({ ...d.single, mode: d.mode });
}

export function bindingProblem(d: BindingDraft): string {
  if (d.mode === "tier") return d.tier.trim() ? "" : "Choose a tier.";
  if (d.mode === "model") return d.single.model ? "" : "Choose a model.";
  if (d.mode === "pool") return d.single.pool ? "" : "Choose a pool.";
  if (!d.list.length) return "Add at least one model or pool.";
  const i = d.list.findIndex((r) => (r.mode === "pool" ? !r.pool : !r.model));
  return i < 0 ? "" : `Give entry ${i + 1} a ${d.list[i]?.mode === "pool" ? "pool" : "model"}.`;
}

export function bindingRowErrors(prefix: string, message: string): RowErrors {
  const out: RowErrors = {};
  const escaped = prefix.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const m = new RegExp(`^${escaped} (\\d+): (.*)$`, "s").exec(message);
  if (m) out[Number(m[1]) - 1] = m[2] ?? "";
  return out;
}

export function roleTargetExists(data: WfData | null, repo: string, role: string, projectId?: string | null, isUnused?: boolean): boolean {
  if (!data) return false;
  const groups = data.roles.filter((r) => r.editable && r.key === repo && (projectId === undefined || r.projectId === projectId));
  return groups.some((g) => {
    const hasDeclared = g.roles.some((r) => r.role === role);
    const hasUnused = g.unusedBindings.some((u) => u.editable && u.role === role);
    if (isUnused === true) return hasUnused;
    if (isUnused === false) return hasDeclared;
    return hasDeclared || hasUnused;
  });
}

export function resolveRoleAnchor(
  data: WfData | null,
  ed: { projectId: string | null; repo: string; role: string; isUnused: boolean },
): { projectId: string | null; repo: string; isUnused: boolean; role: string } | null {
  if (!data) return null;
  if (data.projectsError && (ed.projectId !== null || !ed.isUnused)) return null;
  const hasSavedCaseDup = data.roles.some(
    (g) => g.projectId === null && g.key !== null && sameKey(g.key, ed.repo) && g.key !== ed.repo,
  );
  const groups = data.roles.filter(
    (g) =>
      g.editable &&
      g.key !== null &&
      (g.key === ed.repo || (!hasSavedCaseDup && g.projectId !== null && sameKey(g.key, ed.repo))),
  );
  const exact = groups.find((g) => g.projectId === ed.projectId && g.key === ed.repo) ?? groups.find((g) => g.projectId === ed.projectId);
  const findDeclared = (g: WfRepoRoles | undefined): string | null => {
    if (!g) return null;
    const hit = g.roles.find((r) => r.role === ed.role) ?? g.roles.find((r) => sameKey(r.role, ed.role));
    return hit ? hit.role : null;
  };
  const findDeclaredExact = (): { projectId: string | null; repo: string; isUnused: boolean; role: string } | null => {
    for (const g of groups) {
      if (g.projectId === null || g.key === null) continue;
      if (g.roles.some((r) => r.role === ed.role)) return { projectId: g.projectId, repo: g.key, isUnused: false, role: ed.role };
    }
    return null;
  };
  const findDeclaredFold = (): { projectId: string | null; repo: string; isUnused: boolean; role: string } | null => {
    for (const g of groups) {
      if (g.projectId === null || g.key === null) continue;
      const hit = g.roles.find((r) => sameKey(r.role, ed.role));
      if (hit) return { projectId: g.projectId, repo: g.key, isUnused: false, role: hit.role };
    }
    return null;
  };
  const findExactUnused = (): { projectId: string | null; repo: string; isUnused: boolean; role: string } | null => {
    if (exact && exact.key !== null && exact.projectId !== null && exact.unusedBindings.some((u) => u.editable && u.role === ed.role)) {
      return { projectId: exact.projectId, repo: exact.key, isUnused: true, role: ed.role };
    }
    for (const g of groups) {
      if (g.key === null) continue;
      if (g.unusedBindings.some((u) => u.editable && u.role === ed.role)) {
        return { projectId: g.projectId, repo: g.key, isUnused: true, role: ed.role };
      }
    }
    return null;
  };

  if (!ed.isUnused) {
    const exactDecl = findDeclared(exact);
    if (exact && exact.key !== null && exactDecl !== null) {
      return { projectId: exact.projectId, repo: exact.key, isUnused: false, role: exactDecl };
    }
    const exactSurviving = findDeclaredExact();
    if (exactSurviving) return exactSurviving;
    const foldSurviving = findDeclaredFold();
    if (foldSurviving) {
      const foldGroup = groups.find((g) => g.projectId === foldSurviving.projectId && g.key === foldSurviving.repo);
      if (foldGroup?.unusedBindings.some((u) => u.editable && u.role === ed.role)) {
        return { projectId: foldSurviving.projectId, repo: foldSurviving.repo, isUnused: true, role: ed.role };
      }
      return foldSurviving;
    }
    const exactUnused = findExactUnused();
    if (exactUnused && exactUnused.projectId !== null) return exactUnused;
    return null;
  }

  if (exact && exact.key !== null && exact.unusedBindings.some((u) => u.editable && u.role === ed.role)) {
    return { projectId: exact.projectId, repo: exact.key, isUnused: true, role: ed.role };
  }
  const exactDecl = findDeclared(exact);
  if (exact && exact.key !== null && exactDecl !== null) {
    return { projectId: exact.projectId, repo: exact.key, isUnused: false, role: exactDecl };
  }
  const unused = findExactUnused();
  if (unused) return unused;
  return findDeclaredExact() ?? findDeclaredFold();
}
