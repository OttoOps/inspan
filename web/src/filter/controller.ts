import { cardInstance } from "../api/board";
import { isApiError } from "../api/errors";
import type { BoardContext } from "../api/generated/BoardContext";
import type { BoardState } from "../api/generated/BoardState";
import type { ContextBody } from "../api/generated/ContextBody";
import type { ContextDeleted } from "../api/generated/ContextDeleted";
import type { ContextSaved } from "../api/generated/ContextSaved";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { filterOf, newContextId, readActive, sortContexts, specKey, specOf, writeActive, type CtxStorage } from "./contexts";
import { NO_FILTER, placeHit, type FacetKey, type Filter, type Place } from "./match";

export const QUERY_DELAY_MS = 150;

export interface ContextApi {
  putContext(id: string, body: ContextBody): Promise<ContextSaved>;
  deleteContext(id: string): Promise<ContextDeleted>;
}

export interface Note {
  readonly seq: number;
  readonly text: string;
}

export interface FilterSnapshot {
  readonly filter: Filter;
  readonly draft: string;
  readonly contexts: readonly BoardContext[];
  readonly activeId: string;
  readonly active: BoardContext | null;
  readonly busy: boolean;
  readonly base: ReadonlySet<string> | null;
  readonly note: Note | null;
}

export interface FilterControllerOptions {
  api: ContextApi | null;
  storage: CtxStorage | null;
  delayMs?: number;
}

export const cardSeen = (c: PlacedCard) => `${c.id}@${cardInstance(c)}`;
const seenOf = (board: BoardState | null) => (board ? new Set(board.cards.map(cardSeen)) : null);
const revOf = (x: { rev?: unknown } | null | undefined) => (x && typeof x.rev === "number" ? x.rev : 0);

function messageOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export function editedOf(s: FilterSnapshot): boolean {
  return !!s.active && specKey(specOf(s.filter)) !== specKey(s.active.spec);
}

export class FilterController {
  private snap: FilterSnapshot;
  private readonly listeners = new Set<() => void>();
  private timer: ReturnType<typeof setTimeout> | null = null;
  private board: BoardState | null = null;
  private readonly local = new Map<string, { c: BoardContext | null; rev: number }>();
  private applied: string | null = null;
  private picks = 0;
  private saving = false;
  private seq = 0;
  private readonly delay: number;

  constructor(private readonly opts: FilterControllerOptions) {
    this.delay = opts.delayMs ?? QUERY_DELAY_MS;
    this.snap = { filter: NO_FILTER, draft: "", contexts: [], activeId: readActive(opts.storage), active: null, busy: false, base: null, note: null };
  }

  getSnapshot = (): FilterSnapshot => this.snap;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  dispose(): void {
    this.stopTimer();
  }

  private set(patch: Partial<FilterSnapshot>): void {
    const next = { ...this.snap, ...patch };
    const active = next.activeId ? (next.contexts.find((c) => c.id === next.activeId) ?? null) : null;
    this.snap = { ...next, active };
    for (const l of [...this.listeners]) l();
  }

  private stopTimer(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
  }

  private setFilter(filter: Filter, base: ReadonlySet<string> | null = seenOf(this.board)): void {
    this.stopTimer();
    this.set({ filter, draft: filter.q, base });
  }

  announce(text: string): void {
    this.set({ note: { seq: ++this.seq, text } });
  }

  type(text: string): void {
    this.set({ draft: text });
    this.stopTimer();
    this.timer = setTimeout(() => {
      this.timer = null;
      this.flush();
    }, this.delay);
  }

  flush(): void {
    this.stopTimer();
    if (this.snap.draft === this.snap.filter.q) return;
    this.setFilter({ ...this.snap.filter, q: this.snap.draft });
  }

  clearSearch(): boolean {
    this.stopTimer();
    if (!this.snap.draft && !this.snap.filter.q) return false;
    this.setFilter({ ...this.snap.filter, q: "" });
    return true;
  }

  toggle(key: FacetKey, value: string, on: boolean, place: Place | null = null): void {
    const set = new Set(this.snap.filter[key]);
    if (on) set.add(value);
    else {
      set.delete(value);
      if (place) for (const x of [...set]) if (placeHit(place, x)) set.delete(x);
    }
    this.setFilter({ ...this.snap.filter, q: this.snap.draft, [key]: set });
  }

  clearFacet(key: FacetKey): void {
    if (!this.snap.filter[key].size) return;
    this.setFilter({ ...this.snap.filter, q: this.snap.draft, [key]: new Set<string>() });
  }

  private remember(id: string): void {
    this.picks++;
    writeActive(this.opts.storage, id);
    this.set({ activeId: id });
  }

  pick(id: string, quiet = false): void {
    const c = id ? (this.snap.contexts.find((x) => x.id === id) ?? null) : null;
    this.remember(c ? c.id : "");
    this.applied = c ? specKey(c.spec) : null;
    this.setFilter(c ? filterOf(c.spec) : NO_FILTER);
    if (!quiet) this.announce(c ? `Context ${c.name}.` : "All. Every filter cleared.");
  }

  private merge(board: BoardState | null): BoardContext[] {
    let list: BoardContext[] = board && Array.isArray(board.contexts) ? board.contexts : [];
    for (const [id, w] of this.local) {
      if (revOf(board) >= w.rev) {
        this.local.delete(id);
        continue;
      }
      list = list.filter((c) => c.id !== id);
      if (w.c) list = [...list, w.c];
    }
    return sortContexts(list);
  }

  attach(board: BoardState | null): void {
    const prior = this.board;
    this.board = board;
    if (!board) return;
    const contexts = this.merge(board);
    const base = this.snap.base ?? seenOf(board);
    const id = this.snap.activeId;
    if (!id || this.saving) return this.set({ contexts, base });
    const c = contexts.find((x) => x.id === id);
    if (!c) {
      this.set({ contexts, base });
      this.remember("");
      this.applied = null;
      this.setFilter(NO_FILTER, seenOf(prior ?? board));
      if (prior) this.announce("The active context is gone. Showing All.");
      return;
    }
    const key = specKey(c.spec);
    if (key === this.applied) return this.set({ contexts, base });
    this.applied = key;
    this.set({ contexts });
    this.setFilter(filterOf(c.spec), seenOf(prior ?? board));
  }

  private keep(id: string, c: BoardContext | null, rev: number): void {
    const w = this.local.get(id);
    if (revOf(this.board) < rev && !(w && w.rev >= rev)) this.local.set(id, { c, rev });
    this.set({ contexts: this.merge(this.board) });
  }

  private async persist(work: (api: ContextApi) => Promise<void>): Promise<string | null> {
    const api = this.opts.api;
    if (!api) return "Contexts cannot be saved here.";
    this.saving = true;
    this.set({ busy: true });
    try {
      await work(api);
      return null;
    } catch (e) {
      return messageOf(e);
    } finally {
      this.saving = false;
      this.set({ busy: false });
      this.attach(this.board);
    }
  }

  async saveNew(name: string): Promise<string | null> {
    const n = name.trim();
    if (!n) return "Name the context first.";
    if (this.snap.busy) return null;
    this.flush();
    const picks = this.picks;
    const spec = specOf(this.snap.filter);
    return this.persist(async (api) => {
      const r = await api.putContext(newContextId(), { name: n, spec });
      this.keep(r.context.id, r.context, revOf(r));
      if (picks === this.picks) {
        this.remember(r.context.id);
        this.applied = specKey(r.context.spec);
      }
      this.announce(`Saved context ${r.context.name}.`);
    });
  }

  async rename(name: string): Promise<string | null> {
    const c = this.snap.active;
    if (!c || this.snap.busy) return null;
    const n = name.trim();
    if (!n) return "Name the context first.";
    return this.persist(async (api) => {
      const r = await api.putContext(c.id, { name: n });
      this.keep(r.context.id, r.context, revOf(r));
      this.announce(`Renamed the context to ${r.context.name}.`);
    });
  }

  async saveTo(): Promise<string | null> {
    const c = this.snap.active;
    if (!c || this.snap.busy) return null;
    this.flush();
    const picks = this.picks;
    const spec = specOf(this.snap.filter);
    return this.persist(async (api) => {
      const r = await api.putContext(c.id, { spec });
      this.keep(r.context.id, r.context, revOf(r));
      if (picks === this.picks) this.applied = specKey(r.context.spec);
      this.announce(`Saved the filter to ${r.context.name}.`);
    });
  }

  async remove(): Promise<string | null> {
    const c = this.snap.active;
    const api = this.opts.api;
    if (!c || !api || this.snap.busy) return null;
    this.set({ busy: true });
    try {
      let rev: number;
      try {
        rev = revOf(await api.deleteContext(c.id));
      } catch (e) {
        if (!isApiError(e) || e.status !== 404) throw e;
        this.local.delete(c.id);
        rev = revOf(this.board) + 1;
      }
      this.keep(c.id, null, rev);
      if (this.snap.activeId === c.id) {
        this.pick("", true);
        this.announce(`Deleted context ${c.name}. Showing All.`);
      } else this.announce(`Deleted context ${c.name}.`);
      return null;
    } catch (e) {
      return messageOf(e);
    } finally {
      this.set({ busy: false });
    }
  }
}
