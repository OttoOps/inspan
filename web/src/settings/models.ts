import type { ModelChoice, ModelSettingBody, ModelSlot, ModelsView, RepoOverride } from "../api/board";
import { formatModelChoice, instanceName, reserveNote, sourceLabel } from "../launch/refs";

export interface ProviderModel {
  id: string;
  efforts?: string[] | null;
  defaultEffort?: string | null;
}

export interface Provider {
  id: string;
  driver?: string | null;
  name?: string | null;
  models?: ProviderModel[] | null;
  launchProblem?: string | null;
}

export interface PoolMember {
  instanceId?: string | null;
  model?: string | null;
  effort?: string | null;
}

export interface Pool {
  name: string;
  mixed?: boolean | null;
  driver?: string | null;
  model?: string | null;
  effort?: string | null;
  strategy?: string | null;
  members?: PoolMember[] | null;
}

export interface ModelsData extends ModelsView {
  providers?: Provider[] | null;
  knownProviders?: Provider[] | null;
  pools?: Pool[] | null;
  modelsSession?: string | null;
}

export function asModelsData(v: unknown): ModelsData | null {
  return v !== null && typeof v === "object" && !Array.isArray(v) ? (v as ModelsData) : null;
}

export const SLOTS: readonly ModelSlot[] = ["ticket", "worker", "ask"];

export interface Picker {
  said: string;
  title: string;
  group: string;
  save: string;
  overrides: "repoOverrides" | "workerRepoOverrides" | null;
}

export const PICKERS: Readonly<Record<ModelSlot, Picker>> = {
  ticket: { said: "Ticket launch", title: "Ticket launches", group: "Ticket launch mode", save: "Save ticket model", overrides: "repoOverrides" },
  worker: { said: "Worker launch", title: "Worker launches", group: "Worker launch mode", save: "Save worker model", overrides: "workerRepoOverrides" },
  ask: { said: "Ask", title: "Ask box", group: "Ask box mode", save: "Save ask model", overrides: null },
};

export type PickerMode = "model" | "pool";

export interface PickerForm {
  mode: PickerMode;
  provider: string;
  model: string;
  effort: string;
  pool: string;
}

export const BLANK_FORM: PickerForm = { mode: "model", provider: "", model: "", effort: "", pool: "" };

export interface Option {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface Choice {
  options: Option[];
  disabled: boolean;
}

const list = <T>(v: T[] | null | undefined): T[] => (Array.isArray(v) ? v : []);

export function pick(options: readonly Option[], wanted: string): string {
  if (options.some((o) => o.value === wanted)) return wanted;
  return options[0]?.value ?? "";
}

export function providerOf(d: ModelsData | null, id: string): Provider | null {
  return list(d?.providers).find((p) => p.id === id) ?? null;
}

export function modelOf(d: ModelsData | null, provider: string, model: string): ProviderModel | null {
  const models = list(providerOf(d, provider)?.models);
  return models.find((m) => m.id === model) ?? models[0] ?? null;
}

export function providerChoice(d: ModelsData | null): Choice {
  const providers = list(d?.providers);
  if (!providers.length) return { options: [{ value: "", label: "No enabled instances" }], disabled: true };
  return { options: providers.map((p) => ({ value: p.id, label: instanceName(p.id, d, true) })), disabled: false };
}

const canLaunch = (p: Provider) => typeof p.launchProblem !== "string";

export function launchLists(d: ModelsData | null): ModelsData | null {
  return d?.capabilitiesError && d.knownProviders ? { ...d, providers: d.knownProviders } : d;
}

export function launchProblem(d: ModelsData | null, provider: string): string | null {
  const prov = providerOf(d, provider);
  if (!prov || canLaunch(prov)) return null;
  const why = (prov.launchProblem ?? "").trim().replace(/\.+$/, "");
  return `${instanceName(prov.id, d, true)} cannot launch now${why ? `: ${why}` : ""}`;
}

export function launchProblems(d: ModelsData | null): { id: string; text: string }[] {
  return list(d?.providers).flatMap((p) => {
    const text = launchProblem(d, p.id);
    return text === null ? [] : [{ id: p.id, text }];
  });
}

export function launchProviderChoice(d: ModelsData | null): Choice {
  const blocked = new Set(launchProblems(d).map((p) => p.id));
  const all = providerChoice(d);
  return { ...all, options: all.options.map((o) => (blocked.has(o.value) ? { ...o, label: `${o.label} (unavailable)`, disabled: true } : o)) };
}

export function modelChoice(d: ModelsData | null, provider: string): Choice {
  const prov = providerOf(d, provider);
  const models = list(prov?.models);
  if (!models.length) return { options: [{ value: "", label: prov ? "No models listed" : "No enabled instances" }], disabled: true };
  return { options: models.map((m) => ({ value: m.id, label: m.id })), disabled: false };
}

export function effortChoice(m: ProviderModel | null): Choice {
  const efforts = list(m?.efforts);
  if (!m || !efforts.length) return { options: [{ value: "", label: "No effort options" }], disabled: true };
  const def = m.defaultEffort ? `Default (${m.defaultEffort})` : "Default";
  return { options: [{ value: "", label: def }, ...efforts.map((e) => ({ value: e, label: e }))], disabled: false };
}

export function poolChoice(d: ModelsData | null): Choice {
  const pools = list(d?.pools);
  if (!pools.length) return { options: [{ value: "", label: "No pools configured" }], disabled: true };
  return { options: pools.map((p) => ({ value: p.name, label: p.name })), disabled: false };
}

export function settle(d: ModelsData | null, want: PickerForm): PickerForm {
  const provider = pick(providerChoice(d).options, want.provider);
  const model = pick(modelChoice(d, provider).options, want.model);
  const effort = pick(effortChoice(modelOf(d, provider, model)).options, want.effort);
  const pool = pick(poolChoice(d).options, want.pool);
  return { mode: want.mode, provider, model, effort, pool };
}

export function settleLaunch(d: ModelsData | null, want: PickerForm): PickerForm {
  const ready = list(d?.providers).filter((p) => canLaunch(p) && list(p.models).length);
  return settle(d && ready.length ? { ...d, providers: ready } : d, want);
}

export function configForm(cfg: ModelChoice | null | undefined): PickerForm {
  const c = cfg ?? {};
  return {
    mode: c.mode === "pool" ? "pool" : "model",
    provider: c.instanceId || c.provider || "",
    model: c.model || "",
    effort: c.effort || "",
    pool: c.pool || "",
  };
}

export function syncForm(d: ModelsData, slot: ModelSlot, form: PickerForm, dirty: boolean): PickerForm {
  if (dirty && (form.mode === "pool" ? form.pool : form.provider)) return settle(d, form);
  const fresh = settle(d, configForm(d[slot]));
  return dirty ? { ...fresh, mode: form.mode } : fresh;
}

export function formValid(d: ModelsData | null, form: PickerForm): boolean {
  if (!d) return false;
  if (form.mode === "pool") return !!(list(d.pools).length && form.pool);
  return !!(list(d.providers).length && form.provider && form.model);
}

export function canClear(d: ModelsData | null, slot: ModelSlot): boolean {
  return !!d?.[slot] && d[slot]?.source === "user";
}

export function savePayload(form: PickerForm): ModelSettingBody {
  if (form.mode === "pool") return { mode: "pool", pool: form.pool };
  return { mode: "model", provider: form.provider, model: form.model, ...(form.effort ? { effort: form.effort } : {}) };
}

export interface Line {
  text: string;
  bad: boolean;
  warn: string;
}

function reserveWarn(m: ModelChoice | null | undefined): string {
  const note = reserveNote(m);
  return note ? `At reserve: ${note}` : "";
}

export function currentLine(d: ModelsData, slot: ModelSlot): Line {
  const cfg = d[slot] ?? {};
  if (cfg.error) return { text: [sourceLabel(cfg.source), cfg.error].filter(Boolean).join(" · "), bad: true, warn: "" };
  return { text: [formatModelChoice(cfg, d), sourceLabel(cfg.source)].filter(Boolean).join(" · "), bad: false, warn: reserveWarn(cfg) };
}

export function overrideLines(d: ModelsData | null, key: "repoOverrides" | "workerRepoOverrides"): Line[] {
  return list<RepoOverride>(d?.[key]).map((o) => {
    const label = o.repo ? `${o.title} (${o.repo})` : o.title;
    return o.error
      ? { text: `${label}: ${sourceLabel(o.source)} - ${o.error}`, bad: true, warn: "" }
      : { text: `${label}: ${sourceLabel(o.source)} sets ${formatModelChoice(o, d)}`, bad: false, warn: reserveWarn(o) };
  });
}

export function poolInfo(d: ModelsData | null, name: string): string {
  const pools = list(d?.pools);
  if (!pools.length) return "No pools are configured in Inspan's config.json.";
  const chosen = pools.find((p) => p.name === name);
  if (!chosen) return "";
  const members = list(chosen.members);
  const membersWord = members.length === 1 ? "1 member" : `${members.length} members`;
  if (chosen.mixed) {
    const desc = members.map((m) => `${instanceName(m.instanceId, d, true)}: ${m.model}${m.effort ? ` ${m.effort}` : ""}`).join(", ");
    return `Mixed pool · ${chosen.strategy} (${membersWord}): ${desc}`;
  }
  return [chosen.driver, chosen.model, chosen.effort, `${chosen.strategy} (${membersWord})`].filter(Boolean).join(" · ");
}

export function modelsErrors(d: ModelsData | null, refreshErr: string | null): string {
  return [refreshErr || "", d?.capabilitiesError ? `T3 capabilities: ${d.capabilitiesError}` : "", d?.projectsError ? `Projects: ${d.projectsError}` : ""]
    .filter(Boolean)
    .join(" · ");
}

export interface Overlay {
  data: ModelsData;
  base: number | null;
}

const revOf = (d: ModelsData) => (typeof d.modelsRev === "number" && d.modelsRev >= 0 ? d.modelsRev : null);

export function latestModels(store: ModelsData | null, at: number | null, overlay: Overlay | null): ModelsData | null {
  if (!overlay) return store;
  if (!store) return overlay.data;
  const a = revOf(store);
  const b = revOf(overlay.data);
  if (a !== null && b !== null && (store.modelsSession ?? null) === (overlay.data.modelsSession ?? null)) return a >= b ? store : overlay.data;
  return at !== overlay.base ? store : overlay.data;
}

export function savedSaid(slot: ModelSlot, reply: ModelsData | null, verb: "saved" | "cleared"): string {
  return `${PICKERS[slot].said} model ${verb}: ${formatModelChoice(reply?.[slot], reply)}.`;
}

export function overrideProblem(d: ModelsData, form: PickerForm): string | null {
  if (form.mode === "pool") return d.pools?.some((p) => p.name === form.pool) ? null : "Choose a configured pool.";
  const model = providerOf(d, form.provider)?.models?.find((m) => m.id === form.model);
  if (!model) return "Choose an available model.";
  if (form.effort ? !model.efforts?.includes(form.effort) : model.efforts?.length && !model.defaultEffort) return "Choose an effort.";
  return null;
}
