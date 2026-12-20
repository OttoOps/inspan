import type { ModelSlot, ModelsView, PoolsReply } from "../api/board";
import type { FieldError } from "../api/generated/FieldError";
import type { Saved } from "../api/generated/Saved";
import type { SettingsBody } from "../api/generated/SettingsBody";
import type { SettingsView } from "../api/generated/SettingsView";
import { instanceName } from "../launch/refs";
import {
  changedPaths,
  confListText,
  copyJson,
  fieldErrorsOf,
  fieldFor,
  getAt,
  hasOwn,
  inexact,
  isObj,
  overCap,
  pathKey,
  putOwn,
  renameSent,
  runningDiffers,
  sameJson,
  SECTION_IDS,
  sectionLabel,
  setAt,
  shownAt,
  unsetAt,
  within,
  CONF_RESTART,
  TOO_LARGE,
  type FieldRef,
  type Json,
  type JsonObj,
  type Path,
  type Problem,
  type Section,
} from "./conf";
import { buildSection, collectFields, type Item, type SectionField } from "./sections";
import { applyEdits, confStash, editClashes, type ConfStash } from "./stash";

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
}

export interface SettingsModels extends ModelsView {
  providers?: Provider[] | null;
}

export interface LiveMember {
  instanceId?: string | null;
  state?: string | null;
  reason?: string | null;
  limitedUntil?: string | null;
  limitedUntilLocal?: string | null;
  limitReason?: string | null;
  running?: number | null;
  usageLeft?: number | null;
  usageResetsAt?: string | null;
  usageResetsAtLocal?: string | null;
}

export interface LivePool {
  pool?: string | null;
  error?: string | null;
  warnings?: string[] | null;
  members?: LiveMember[] | null;
}

export interface Bad {
  message: string;
  text?: string;
}

export interface Note {
  tone: "bad" | "wait";
  head: string;
  text?: string;
  errors?: Problem[];
  retry?: string;
  load?: boolean;
}

export interface FocusRequest {
  sec?: Section;
  key?: string;
  uid?: string;
  nav?: boolean;
}

export interface ConfEnv {
  get(): Promise<SettingsView>;
  save(body: SettingsBody): Promise<Saved>;
  pools(): Promise<PoolsReply>;
  refreshModels(): void;
  flowChanged(): void;
  activeConf(sec: Section): string | undefined;
  takeStash?(): ConfStash | null;
}

interface Unmixed {
  model: Json | undefined;
  effort: Json | undefined;
  members: Map<Json | undefined, { model: Json | undefined; effort: Json | undefined }>;
}

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function errStatus(e: unknown): number {
  const s = e !== null && typeof e === "object" ? (e as { status?: unknown }).status : undefined;
  return typeof s === "number" ? s : 0;
}

function errData(e: unknown): unknown {
  return e !== null && typeof e === "object" ? (e as { data?: unknown }).data : undefined;
}

export class ConfModel {
  data: SettingsView | null = null;
  revision: string | null = null;
  base: JsonObj | null = null;
  draft: JsonObj | null = null;
  bad = new Map<string, Bad>();
  errors: FieldError[] = [];
  rejected = false;
  saveError = "";
  loadError = "";
  warnings: string[] = [];
  restart: string[] | null = null;
  stale: { changed: string[] } | null = null;
  busy = false;
  asking = false;
  askNote = "Saving the ask model.";
  said = "";
  seq = 0;
  tab: Section = "overview";
  isOpen = false;
  confirming = false;
  live: LivePool[] | null = null;
  liveAt = "";
  liveError = "";
  liveSeq = 0;
  liveBusy = false;
  newPool = "";
  newPoolMsg = "";
  newPoolInvalid = false;
  renames = new Map<string, string>();
  renaming: string | null = null;
  renameText = "";
  renameMsg = "";
  renameInvalid = false;
  unmixed = new Map<string, Unmixed>();
  models: SettingsModels | null = null;
  modelsError = "";
  builds = Object.fromEntries(SECTION_IDS.map((s) => [s, 0])) as Record<Section, number>;
  focusReq: FocusRequest | null = null;
  scrollSeq = 0;
  alertText = "";
  alertSeq = 0;

  private restored = false;
  private staleKept = false;
  private version = 0;
  private readonly listeners = new Set<() => void>();

  constructor(private readonly env: ConfEnv) {}

  readonly subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  };

  readonly getVersion = (): number => this.version;

  emit(): void {
    this.version++;
    for (const fn of [...this.listeners]) fn();
  }

  alert(text: string): void {
    this.alertText = text;
    this.alertSeq++;
  }

  modelsReady(): boolean {
    return !!(this.models || this.modelsError);
  }

  instanceName(id: string | null | undefined): string {
    return instanceName(id, this.models, this.modelsReady());
  }

  providers(): Provider[] {
    return this.models?.providers ?? [];
  }

  shown(path: Path, fallback?: Json): Json | undefined {
    return shownAt(path, [this.draft ?? undefined, this.data?.defaults], fallback);
  }

  renameHeld(): boolean {
    return this.renaming !== null && this.renameText.trim() !== this.renaming;
  }

  dirty(): boolean {
    return !!this.draft && (this.bad.size > 0 || !!this.newPool.trim() || this.renameHeld() || !sameJson(this.base, this.draft));
  }

  modifiedSections(fields: readonly FieldRef[]): Set<Section> {
    const sections = new Set<Section>();
    if (!this.draft) return sections;
    if (this.newPool.trim() || this.renameHeld()) sections.add("pools");
    const before = { board: {}, ...this.base };
    const after = { board: {}, ...this.draft };
    for (const key of [...changedPaths(before, after), ...this.bad.keys()]) {
      sections.add(fieldFor(fields, key)?.sec ?? "json");
    }
    if (!sections.size && !sameJson(this.base, this.draft)) sections.add("json");
    return sections;
  }

  otherBad(): string | undefined {
    return this.bad.has("") ? undefined : [...this.bad.keys()][0];
  }

  differs(): string[] {
    return runningDiffers(this.data?.values, this.data?.running);
  }

  poolOrigin(name: string): string {
    return this.renames.get(name) ?? name;
  }

  edited(path: Path): void {
    const id = pathKey(path);
    this.errors = this.errors.filter((e) => !within(e.field, id) && !within(id, e.field));
    if (!this.errors.length) this.rejected = false;
    this.saveError = "";
    this.said = "";
    this.emit();
  }

  set(path: Path, value: Json): void {
    this.bad.delete(pathKey(path));
    if (!path.length) {
      if (isObj(value)) this.draft = value;
    } else if (this.draft) {
      setAt(this.draft, path, value);
    }
    this.edited(path);
  }

  unset(path: Path): void {
    this.bad.delete(pathKey(path));
    if (this.draft) unsetAt(this.draft, this.base, path);
    this.edited(path);
  }

  commit(path: Path, value: Json, fallback?: Json): void {
    const was = getAt(this.base ?? undefined, path);
    const preset = getAt(this.data?.defaults, path);
    if (was === undefined && sameJson(value, preset === undefined ? fallback : preset)) this.unset(path);
    else this.set(path, value);
  }

  markBad(path: Path, message: string, text?: string): void {
    this.bad.set(pathKey(path), text === undefined ? { message } : { message, text });
    this.said = "";
    this.emit();
  }

  rebuild(sec: Section): void {
    const kept = this.env.activeConf(sec);
    this.builds = { ...this.builds, [sec]: this.builds[sec] + 1 };
    if (sec === "pools") {
      this.newPoolMsg = "";
      this.newPoolInvalid = false;
      this.renameMsg = "";
      this.renameInvalid = false;
    }
    if (kept !== undefined && !this.focusReq) this.focusReq = { sec, key: kept };
  }

  buildAll(): void {
    for (const sec of SECTION_IDS) this.rebuild(sec);
  }

  focusKey(sec: Section, key: string): void {
    this.focusReq = { sec, key };
  }

  sections(): Map<Section, Item[]> {
    return new Map(SECTION_IDS.map((sec) => [sec, buildSection(this, sec)]));
  }

  fields(): SectionField[] {
    return [...this.sections()].flatMap(([sec, items]) => collectFields(sec, items));
  }

  flowLimitProblems(): Problem[] {
    const problems = overCap((path) => {
      const v = this.shown(path);
      return typeof v === "number" && !this.bad.has(pathKey(path)) ? v : null;
    });
    const mode = this.shown(["flow", "launch"]);
    if ((mode === "auto" || mode === "ask") && this.shown(["flow", "maxTickets"]) == null && !this.bad.has("flow.maxTickets")) {
      problems.push({ field: "flow.maxTickets", message: "Set a Flow ticket limit to use this launch mode, or choose Off." });
    }
    return problems;
  }

  private localProblems(fields: readonly SectionField[]): Problem[] {
    const limits: Problem[] = [];
    for (const { spec, key } of fields) {
      if (spec?.kind !== "number" || spec.step === "any" || this.bad.has(key)) continue;
      const n = getAt(this.draft ?? undefined, spec.path);
      if (typeof n !== "number" || n === getAt(this.base ?? undefined, spec.path)) continue;
      if (!Number.isInteger(n)) limits.push({ field: key, message: "Enter a whole number." });
      else if (spec.min !== undefined && n < spec.min) limits.push({ field: key, message: `Enter ${spec.min} or more.` });
      else if (spec.max !== undefined && n > spec.max) limits.push({ field: key, message: `Enter ${spec.max} or less.` });
    }
    return [...limits, ...this.flowLimitProblems().filter((p) => !limits.some((l) => l.field === p.field))];
  }

  problems(fields: readonly SectionField[] = this.fields()): Problem[] {
    const local = this.localProblems(fields).filter((problem) => !this.errors.some((e) => e.field === problem.field));
    return [...[...this.bad].map(([field, { message }]) => ({ field, message })), ...this.errors, ...local];
  }

  goTo(key: string): void {
    let f = fieldFor(this.fields(), key);
    if (!f) return;
    if (f.sec !== this.tab) {
      this.showSection(f.sec);
      f = fieldFor(this.fields(), key);
      if (!f) return;
    }
    this.focusReq = { sec: f.sec, uid: f.uid };
    this.emit();
  }

  repaintPools(change: () => void, focus?: string): void {
    change();
    this.focusReq = null;
    this.rebuild("pools");
    if (focus !== undefined) this.focusKey("pools", focus);
    this.emit();
  }

  editMembers(path: Path, change: (all: Json[]) => Json[], focus: string): void {
    const held = [...this.bad.keys()].find((key) => within(key, pathKey(path)));
    if (held !== undefined) return this.goTo(held);
    this.repaintPools(() => {
      const old = getAt(this.draft ?? undefined, path);
      this.set(path, change(Array.isArray(old) ? copyJson(old) : []));
    }, focus);
  }

  setMixed(name: string, on: boolean): void {
    const path = ["pools", name];
    const pool = copyJson(getAt(this.draft ?? undefined, path));
    if (!isObj(pool)) return;
    const members = Array.isArray(pool.members) ? pool.members.filter(isObj) : [];
    if (on) {
      pool.mixed = true;
      const was = this.unmixed.get(name);
      const untouched = was && was.model === pool.model && was.effort === pool.effort;
      for (const m of members) {
        const from = (untouched && was.members.get(m.instanceId)) || pool;
        for (const key of ["model", "effort"] as const) {
          const v = from[key];
          if (!m[key] && v) m[key] = v;
        }
      }
      for (const key of ["driver", "model", "effort"]) delete pool[key];
    } else {
      if (hasOwn(getAt(this.base ?? undefined, path), "mixed")) pool.mixed = false;
      else delete pool.mixed;
      const first: JsonObj = members[0] ?? {};
      const p = this.providers().find((x) => x.id === first.instanceId);
      if (!pool.driver && p?.driver) pool.driver = p.driver;
      for (const key of ["model", "effort"] as const) {
        const v = first[key];
        if (!pool[key] && v) pool[key] = v;
      }
      this.unmixed.set(name, {
        model: pool.model,
        effort: pool.effort,
        members: new Map(members.map((m) => [m.instanceId, { model: m.model, effort: m.effort }])),
      });
      for (const m of members) for (const key of ["model", "effort"]) delete m[key];
    }
    this.repaintPools(() => this.set(path, pool), pathKey([...path, "mixed"]));
  }

  renamePool(from: string, to: string): void {
    if (!this.draft) return;
    const moved = {};
    for (const [key, value] of Object.entries(getAt(this.draft, ["pools"]) as JsonObj)) putOwn(moved, key === from ? to : key, value);
    putOwn(this.draft, "pools", moved);
    const board = getAt(this.draft, ["board"]);
    const refs = ["askPool", "pool"].filter((key) => isObj(board) && board[key] === from);
    for (const key of refs) (board as JsonObj)[key] = to;
    const was = pathKey(["pools", from]);
    const now = pathKey(["pools", to]);
    for (const [key, bad] of [...this.bad]) {
      if (!within(key, was)) continue;
      this.bad.delete(key);
      this.bad.set(now + key.slice(was.length), bad);
    }
    const unmixed = this.unmixed.get(from);
    if (unmixed) {
      this.unmixed.set(to, unmixed);
      this.unmixed.delete(from);
    }
    const origin = this.poolOrigin(from);
    this.renames.delete(from);
    if (origin !== to) this.renames.set(to, origin);
    this.errors = this.errors.filter((e) => !within(e.field, was));
    for (const key of refs) this.edited(["board", key]);
    this.edited(["pools", to]);
    this.said = `Pool ${from} renamed to ${to}. Save to apply, or discard changes to bring the old name back.`;
  }

  typeNewPool(text: string): void {
    this.newPool = text;
    this.said = "";
    this.newPoolMsg = "";
    this.newPoolInvalid = false;
    this.emit();
  }

  addPool(): void {
    const pools = getAt(this.draft ?? undefined, ["pools"]);
    const name = this.newPool.trim();
    const why = !name ? "Give the pool a name." : hasOwn(pools, name) ? "A pool with that name exists." : "";
    if (why) {
      this.newPoolMsg = why;
      this.newPoolInvalid = true;
      this.focusKey("pools", "op:pools:name");
      this.emit();
      return;
    }
    this.newPool = "";
    this.repaintPools(() => this.set(["pools", name], { members: [{ instanceId: "" }] }), pathKey(["pools", name, "driver"]));
  }

  removePool(name: string): void {
    const path = ["pools", name];
    this.repaintPools(() => {
      for (const key of [...this.bad.keys()]) if (within(key, pathKey(path))) this.bad.delete(key);
      this.unmixed.delete(name);
      this.renames.delete(name);
      if (this.renaming === name) {
        this.renaming = null;
        this.renameText = "";
      }
      this.unset(path);
      this.said = `Pool ${name} removed. Save to apply, or discard changes to bring it back.`;
    }, "op:pools:name");
  }

  openRename(name: string): void {
    this.repaintPools(() => {
      this.renaming = name;
      this.renameText = name;
    }, `op:${pathKey(["pools", name])}:rename`);
  }

  typeRename(text: string): void {
    this.renameText = text;
    this.said = "";
    this.renameMsg = "";
    this.renameInvalid = false;
    this.emit();
  }

  private renameDone(change: () => void, focus: string): void {
    this.repaintPools(() => {
      this.renaming = null;
      this.renameText = "";
      change();
    }, focus);
  }

  cancelRename(name: string): void {
    this.renameDone(() => {}, `op:${pathKey(["pools", name])}:rename-open`);
  }

  submitRename(name: string): void {
    const pools = getAt(this.draft ?? undefined, ["pools"]);
    const to = this.renameText.trim();
    const why = !to ? "Give the pool a name." : to !== name && hasOwn(pools, to) ? "A pool with that name exists." : "";
    if (why) {
      this.renameMsg = why;
      this.renameInvalid = true;
      this.focusKey("pools", `op:${pathKey(["pools", name])}:rename`);
      this.emit();
      return;
    }
    if (to === name) return this.renameDone(() => {}, `op:${pathKey(["pools", name])}:rename-open`);
    this.renameDone(() => this.renamePool(name, to), `op:${pathKey(["pools", to])}:rename-open`);
  }

  addMember(name: string, count: number): void {
    const list = ["pools", name, "members"];
    this.editMembers(list, (all) => [...all, { instanceId: "" }], pathKey([...list, String(count), "instanceId"]));
  }

  moveMember(name: string, i: number, what: "up" | "down", count: number): void {
    const to = what === "up" ? i - 1 : i + 1;
    if (to < 0 || to >= count) return;
    const list = ["pools", name, "members"];
    this.editMembers(
      list,
      (all) => {
        const [m] = all.splice(i, 1);
        if (m !== undefined) all.splice(to, 0, m);
        return all;
      },
      `op:${pathKey([...list, String(to)])}:${what}`,
    );
  }

  removeMember(name: string, i: number): void {
    const list = ["pools", name, "members"];
    this.editMembers(
      list,
      (all) => {
        all.splice(i, 1);
        return all;
      },
      `op:${pathKey(list)}:add`,
    );
  }

  notes(): Note[] {
    const d = this.data;
    const notes: Note[] = [];
    if (this.loadError) notes.push({ tone: "bad", head: "Could not load settings.", text: this.loadError, retry: "Try again" });
    if (d && !this.draft) {
      notes.push({
        tone: "bad",
        head: "This file can't be edited here.",
        retry: "Check again",
        text: inexact(d.file)
          ? TOO_LARGE
          : confListText(d.file ?? undefined) || [...(d.errors ?? []).map((e) => e.message), "Run inspan config edit to repair it, then check again."].join(" "),
      });
    }
    if (this.stale) {
      const changed = this.stale.changed;
      const keys = changed.length
        ? ` Changed there: ${changed.slice(0, 8).join(", ")}${changed.length > 8 ? ` and ${changed.length - 8} more` : ""}.`
        : "";
      notes.push({
        tone: "bad",
        head: "The file changed on disk since you opened it.",
        load: true,
        text: `Your edits can't be saved over it.${keys} Copy what you need from All keys (JSON) first.`,
      });
    }
    const otherBad = this.tab === "json" ? this.otherBad() : undefined;
    if (otherBad !== undefined) {
      const sec = fieldFor(this.fields(), otherBad)?.sec;
      notes.push({
        tone: "wait",
        head: "All keys (JSON) is read-only.",
        errors: [{ field: otherBad, message: `fix it under ${sec ? sectionLabel(sec) : ""} to edit the file here.` }],
      });
    }
    if (this.saveError) notes.push({ tone: "bad", head: "Not confirmed.", text: this.saveError });
    if (this.draft && this.errors.length) {
      notes.push({
        tone: "bad",
        head: this.rejected ? "Not saved. The file is unchanged." : "The file is invalid, so the service keeps the config it is running.",
        errors: this.errors,
      });
    }
    for (const text of this.warnings) notes.push({ tone: "wait", head: "Warning:", text });
    const differs = this.draft && !this.stale ? this.differs() : [];
    if (differs.length) {
      notes.push({
        tone: "wait",
        head: "The service isn't running all of the saved file.",
        text: `Save settings also applies these keys from the file: ${differs.join(", ")}.`,
      });
    }
    if (this.restart?.length) {
      notes.push({
        tone: "wait",
        head: `Saved and waiting for a restart: ${this.restart.join(", ")}.`,
        text: "Restart the Inspan service to apply them. This lists every waiting key, earlier changes included.",
      });
    }
    return notes;
  }

  canSave(): boolean {
    return !!this.draft && !this.stale && !this.busy && !this.asking && (this.dirty() || this.differs().length > 0);
  }

  locked(sec: Section): boolean {
    return this.asking || this.busy || (this.bad.has("") && sec !== "json");
  }

  status(): string {
    if (this.busy) return "Saving...";
    if (this.asking) return this.askNote + " You can edit the other settings when it finishes.";
    if (this.bad.has("")) return "Fix All keys (JSON) before you edit another section or save.";
    if (this.bad.size) return `Fix ${this.bad.size}${this.bad.size === 1 ? " field" : " fields"} before you save.`;
    if (!this.said && this.dirty()) {
      const later = CONF_RESTART.filter((path) => !sameJson(getAt(this.base ?? undefined, path), getAt(this.draft ?? undefined, path))).map(pathKey);
      return "Unsaved changes." + (later.length ? ` Needs a restart after you save: ${later.join(", ")}.` : "");
    }
    return this.said;
  }

  apply(d: SettingsView): void {
    const fresh = !this.data || d.revision !== this.revision;
    this.data = d;
    this.restart = d.restart;
    if (!fresh) return;
    this.staleKept = false;
    this.revision = d.revision;
    this.base = isObj(d.file) && !inexact(d.file) && !confListText(d.file) ? copyJson(d.file) : null;
    this.draft = copyJson(this.base);
    this.bad.clear();
    this.unmixed.clear();
    this.renames.clear();
    this.renaming = null;
    this.renameText = "";
    this.errors = d.errors ?? [];
    this.rejected = false;
    this.buildAll();
  }

  async refresh(): Promise<void> {
    const seq = ++this.seq;
    try {
      const d = await this.env.get();
      if (seq !== this.seq) return;
      this.loadError = "";
      if (this.dirty() && d.revision !== this.revision) {
        const changed = isObj(d.file) ? changedPaths(this.base ?? undefined, d.file) : ["the whole file"];
        this.stale = { changed };
        this.alert("The file changed on disk since you opened it. Your edits can't be saved over it.");
      } else {
        if (!this.dirty()) this.staleKept = false;
        if (!this.staleKept) this.stale = null;
        this.apply(d);
        this.restore();
      }
    } catch (err) {
      if (seq !== this.seq) return;
      this.loadError = errText(err);
      this.alert("Could not load settings: " + errText(err));
    }
    this.emit();
  }

  stash(): ConfStash | null {
    if (!this.dirty()) return null;
    return confStash({
      revision: this.revision,
      tab: this.tab,
      base: this.base,
      draft: this.draft,
      bad: this.bad,
      renames: this.renames,
      newPool: this.newPool,
      renaming: this.renaming,
      renameText: this.renameText,
      stale: this.stale?.changed ?? null,
    });
  }

  private restore(): void {
    if (this.restored || !this.base) return;
    this.restored = true;
    const s = this.env.takeStash?.();
    if (!s) return;
    const clashes = s.revision === this.revision ? [] : editClashes(this.base, s.edits);
    this.draft = applyEdits(this.base, s.edits);
    this.bad = new Map(s.bad);
    this.renames = new Map(s.renames);
    this.newPool = s.newPool;
    this.renaming = s.renaming && isObj(getAt(this.draft, ["pools", s.renaming])) ? s.renaming : null;
    this.renameText = this.renaming === null ? "" : (s.renameText ?? "");
    this.tab = s.tab;
    this.said = s.secret
      ? "Your unsaved changes from before you signed in were not kept: some may hold a secret."
      : "Your unsaved changes from before you signed in are back." + (s.held ? " Edits to upstreams and the All keys (JSON) text were not kept." : "");
    if (clashes.length || s.stale) {
      this.staleKept = true;
      this.stale = { changed: [...new Set([...(s.stale ?? []), ...clashes.map(pathKey)])] };
      this.alert("The file changed on disk since you opened it. Your edits can't be saved over it.");
    }
    this.buildAll();
  }

  resetDraft(): void {
    this.staleKept = false;
    this.draft = copyJson(this.base);
    this.bad.clear();
    this.unmixed.clear();
    this.renames.clear();
    this.renaming = null;
    this.renameText = "";
    this.newPool = "";
    this.errors = this.data?.errors ?? [];
    this.rejected = false;
    this.saveError = "";
    this.buildAll();
  }

  discard(): void {
    if (this.busy) return;
    this.resetDraft();
    this.said = "Changes discarded.";
    this.emit();
    void this.refresh();
  }

  async save(): Promise<void> {
    if (this.bad.size) return this.goTo(this.bad.has("") ? "" : ([...this.bad.keys()][0] as string));
    if (!this.canSave() || !this.draft) return;
    const [over] = this.localProblems(this.fields());
    if (over) {
      this.said = "Not saved.";
      this.alert("Not saved. " + over.message);
      this.emit();
      return this.goTo(over.field);
    }
    if (this.newPool.trim()) {
      const pools = getAt(this.draft, ["pools"]);
      if (pools === undefined || isObj(pools)) {
        this.showSection("pools");
        this.newPoolMsg = "Add the pool or clear its name before you save.";
        this.focusKey("pools", "op:pools:name");
        this.emit();
        return;
      }
    }
    if (this.renameHeld() && this.renaming !== null) {
      const key = `op:${pathKey(["pools", this.renaming])}:rename`;
      this.showSection("pools");
      this.renameMsg = "Rename the pool or cancel before you save.";
      this.focusKey("pools", key);
      this.emit();
      return;
    }
    const sent = copyJson(this.draft);
    const renames = renameSent(this.base ?? undefined, sent, this.renames);
    const renamed = Object.keys(renames).length > 0;
    const flowChanged = !sameJson(getAt(this.base ?? undefined, ["flow"]), getAt(sent, ["flow"]));
    const revision = this.revision ?? "";
    this.seq++;
    this.busy = true;
    this.warnings = [];
    this.saveError = "";
    this.emit();
    let rejected: FieldError | null = null;
    try {
      const r = await this.env.save(renamed ? { revision, file: sent, renames } : { revision, file: sent });
      this.revision = r.revision;
      this.base = copyJson(sent);
      this.renames.clear();
      if (renamed) this.env.refreshModels();
      if (this.data) this.data = { ...this.data, revision: r.revision, file: copyJson(sent), values: null, errors: [] };
      this.errors = [];
      this.rejected = false;
      this.warnings = r.warnings ?? [];
      if (r.restart) this.restart = r.restart;
      this.said = !r.restart ? "Saved, but not applied." : r.restart.length ? `Saved. Waiting for a restart: ${r.restart.join(", ")}.` : "Saved and applied.";
      if (this.warnings.length) this.alert(this.warnings.join(" "));
      void this.refresh();
      void this.refreshPoolStates();
      if (flowChanged) this.env.flowChanged();
    } catch (err) {
      const status = errStatus(err);
      const fieldErrors = status === 422 ? fieldErrorsOf(errData(err)) : null;
      if (status === 409) {
        this.stale = { changed: [] };
        this.said = "Not saved. The file changed on disk.";
        this.alert("Not saved. The file changed on disk since you opened it.");
        void this.refresh();
      } else if (fieldErrors) {
        this.errors = fieldErrors;
        this.rejected = true;
        this.said = "Not saved.";
        rejected = fieldErrors[0] ?? null;
        this.alert("Not saved. " + errText(err));
      } else {
        this.saveError = status
          ? "The service refused the save: " + errText(err)
          : "No answer from the service, so the save may or may not have landed: " + errText(err);
        this.said = "Save not confirmed.";
        this.alert(this.saveError);
      }
    } finally {
      this.busy = false;
      this.emit();
    }
    if (rejected && this.isOpen) this.goTo(this.tab === "json" ? "" : rejected.field);
  }

  async refreshPoolStates(): Promise<void> {
    const seq = ++this.liveSeq;
    this.liveBusy = true;
    try {
      const d = await this.env.pools();
      if (seq !== this.liveSeq) return;
      this.live = Array.isArray(d.pools) ? (d.pools.filter(isObj) as LivePool[]) : [];
      this.liveAt = new Date().toTimeString().slice(0, 5);
      this.liveError = "";
    } catch (err) {
      if (seq !== this.liveSeq) return;
      this.liveError = "Could not read member states: " + errText(err);
    } finally {
      if (seq === this.liveSeq) {
        this.liveBusy = false;
        this.emit();
      }
    }
  }

  showSection(sec: Section): void {
    const left = this.tab;
    this.tab = sec;
    if (left !== sec) this.rebuild(left);
    this.scrollSeq++;
    this.rebuild(sec);
    this.emit();
    if (sec === "pools") void this.refreshPoolStates();
  }

  open(picker: ModelSlot | null, section?: Section | null): void {
    this.isOpen = true;
    this.confirming = false;
    if (!this.dirty()) {
      this.errors = this.data?.errors ?? [];
      this.rejected = false;
      this.warnings = [];
      this.said = "";
    }
    this.saveError = "";
    this.tab = section ?? (picker ? "launches" : "overview");
    this.buildAll();
    this.focusReq = picker ? null : { nav: true };
    this.showSection(this.tab);
    void this.refresh();
  }

  closed(): void {
    this.isOpen = false;
    this.confirming = false;
    this.focusReq = null;
    this.buildAll();
    this.emit();
  }

  dropAndClose(): boolean {
    if (this.busy) return false;
    this.resetDraft();
    this.stale = null;
    this.confirming = false;
    this.emit();
    return true;
  }

  askSaving(note = "Saving the ask model."): void {
    this.asking = true;
    this.askNote = note;
    if (this.isOpen) this.emit();
  }

  async askSaved(): Promise<void> {
    if (this.isOpen) await this.refresh();
    this.asking = false;
    if (this.isOpen) this.emit();
  }
}
