import { isApiError } from "../api/errors";
import type { ActiveTheme } from "../api/generated/ActiveTheme";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemePicked } from "../api/generated/ThemePicked";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { ThemeStale } from "../api/generated/ThemeStale";
import { staleBoard, type ThemeChoice, type ThemeClient, type ThemeGuard, type ThemeVersions } from "../api/themes";
import { BUILTIN_IDS } from "./builtins";
import type { EditTarget } from "./editor";
import { swapSheet, type ThemePainter } from "./paint";
import { choiceFor, MODES, modeOf, ownVersion, pickWord, targetMode, undoFor, versionsOf, type PickTarget, type ThemeEntry } from "./picker";
import { serverTheme } from "./prefs";
import { checkTheme, resolveTheme } from "./resolve";
import type { ThemeFile } from "./schema";

export interface LibraryState {
  themes: readonly StoredTheme[] | null;
  active: ActiveTheme;
  loadError: string;
  loaded: number;
}

export interface Undo {
  choice: ThemeChoice | null;
  isCurrent?: (board?: ActiveTheme) => boolean;
  versions?: ThemeVersions;
  restore?: { id: string; file: ThemeFile; guard: ThemeGuard };
}

export interface Notice {
  text: string;
  undo: Undo | null;
  fail: boolean;
}

export interface Settled {
  saved: ThemePicked;
  paintError: string | null;
  isCurrent: (board?: ActiveTheme) => boolean;
}

export interface Applied extends Notice {
  ok: boolean;
}

export const READ_GIVE_UP_MS = 10_000;
export const RETRY_FIRST_MS = 1_000;
export const RETRY_MAX_MS = 30_000;

const CLOSED = "the theme library closed";

export const retryDelay = (failures: number) => Math.min(RETRY_FIRST_MS * 2 ** Math.min(failures - 1, 15), RETRY_MAX_MS);

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function upsert(themes: readonly StoredTheme[] | null, theme: StoredTheme): StoredTheme[] {
  return [...(themes ?? []).filter((t) => t.id !== theme.id), theme];
}

export function restorable(id: string, file: unknown): boolean {
  return checkTheme(id, file, BUILTIN_IDS).ok;
}

export class ThemeLibrary {
  private state: LibraryState;
  private readonly subs = new Set<() => void>();
  private loads = 0;
  private loading: Promise<readonly StoredTheme[] | null> | null = null;
  private reading: Promise<void> | null = null;
  private readAgain = false;
  private writes = 0;
  private picks = 0;
  private observed: ActiveTheme;
  private readonly changes = { light: 0, dark: 0 };
  private queue: Promise<unknown> = Promise.resolve();
  private inflight = 0;
  private wantRepaint = false;
  private repainting: Promise<void> | null = null;
  private repaintAgain = false;
  private failures = 0;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private stopRead: AbortController | null = null;
  private closed = false;
  private sent = 0;
  private shown = 0;
  private failed = 0;
  private pickSeq = 0;
  private picking = 0;
  private readonly marks = new WeakMap<object, number>();
  readonly writer: ThemeClient;

  constructor(
    readonly client: ThemeClient,
    private readonly doc: Document = document,
  ) {
    this.state = { themes: null, active: serverTheme(doc), loadError: "", loaded: 0 };
    this.observed = this.state.active;
    this.writer = {
      list: (options) => client.list(options),
      pick: (choice, versions) => client.pick(choice, versions),
      save: (id, file, guard) => this.marked(() => client.save(id, file, guard)),
      remove: (id, guard, only) => this.marked(() => client.remove(id, guard, only)),
      describe: (body) => client.describe(body),
    };
  }

  private mark(): number {
    return this.picking > 0 ? -1 : this.pickSeq;
  }

  private async marked<T extends object>(work: () => Promise<T>): Promise<T> {
    const since = this.mark();
    const got = await work();
    this.marks.set(got, since);
    return got;
  }

  subscribe = (fn: () => void): (() => void) => {
    this.subs.add(fn);
    return () => void this.subs.delete(fn);
  };

  snapshot = (): LibraryState => this.state;

  get pickCount(): number {
    return this.picks;
  }

  get reads(): number {
    return this.loads;
  }

  private observe(active: ActiveTheme): void {
    for (const mode of MODES) if (active[mode] !== this.observed[mode]) this.changes[mode]++;
    this.observed = active;
  }

  private set(patch: Partial<LibraryState>): void {
    if (patch.active) this.observe(patch.active);
    this.state = { ...this.state, ...patch };
    for (const fn of this.subs) fn();
  }

  keep(theme: StoredTheme): void {
    this.set({ themes: upsert(this.state.themes, theme) });
  }

  drop(id: string): void {
    if (this.state.themes) this.set({ themes: this.state.themes.filter((t) => t.id !== id) });
  }

  setActive(active: ActiveTheme): void {
    this.set({ active });
  }

  private latest(ticket: number): boolean {
    if (ticket < this.shown) return false;
    this.shown = ticket;
    return true;
  }

  touch(): void {
    this.writes += 1;
  }

  async track<T>(work: () => Promise<T>): Promise<T> {
    this.writes += 1;
    this.inflight += 1;
    try {
      return await work();
    } finally {
      this.inflight -= 1;
      if (this.inflight === 0 && this.wantRepaint && this.retry === undefined) void this.repaint();
    }
  }

  load(): Promise<readonly StoredTheme[] | null> {
    const n = ++this.loads;
    const asOf = this.writes;
    const during = this.inflight > 0;
    const ticket = ++this.sent;
    const run = this.client.list().then(
      (got) => {
        if (n !== this.loads) return got.themes;
        if (during || this.inflight > 0 || asOf !== this.writes) {
          this.set({ themes: this.state.themes ?? got.themes, loadError: "" });
          void this.repaint();
          return got.themes;
        }
        if (!this.latest(ticket)) {
          this.set({ themes: this.state.themes ?? got.themes, loadError: "" });
          return got.themes;
        }
        this.set({ themes: got.themes, active: got.active, loadError: "", loaded: n });
        swapSheet(this.doc, got.rev, got.active).catch(() => undefined);
        return got.themes;
      },
      (e: unknown) => {
        if (n !== this.loads || ticket < this.shown) return null;
        this.failed = ticket;
        this.set({ loadError: errorText(e) });
        return null;
      },
    );
    this.loading = run;
    void run.finally(() => {
      if (this.loading === run) this.loading = null;
    });
    return run;
  }

  refresh = (): void => {
    if (this.reading) {
      this.readAgain = true;
      return;
    }
    const run = (): Promise<void> => {
      const read = this.load();
      const n = this.loads;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const gaveUp = new Promise<void>((done) => {
        timer = setTimeout(() => {
          if (this.loads === n) this.loads += 1;
          done();
        }, READ_GIVE_UP_MS);
      });
      return Promise.race([read.finally(() => clearTimeout(timer)), gaveUp]).then(() => {
        if (!this.readAgain) {
          this.reading = null;
          return;
        }
        this.readAgain = false;
        return run();
      });
    };
    this.reading = run();
  };

  ensure(): void {
    if (this.state.themes === null && !this.state.loadError && !this.loading) void this.load();
  }

  close(): void {
    this.closed = true;
    clearTimeout(this.retry);
    this.retry = undefined;
    this.stopRead?.abort(CLOSED);
  }

  open(): void {
    if (!this.closed) return;
    this.closed = false;
    if (this.wantRepaint) void this.repaint();
  }

  private retryLater(): void {
    this.wantRepaint = true;
    this.failures += 1;
    if (this.closed || this.retry !== undefined) return;
    this.retry = setTimeout(() => {
      this.retry = undefined;
      void this.repaint();
    }, retryDelay(this.failures));
  }

  repaint(): Promise<void> {
    this.wantRepaint = true;
    if (this.closed || this.inflight > 0) return Promise.resolve();
    if (this.repainting) {
      this.repaintAgain = true;
      return this.repainting;
    }
    clearTimeout(this.retry);
    this.retry = undefined;
    const run = this.reread().finally(() => {
      this.repainting = null;
      if (!this.repaintAgain) return;
      this.repaintAgain = false;
      void this.repaint();
    });
    this.repainting = run;
    return run;
  }

  private async reread(): Promise<void> {
    this.wantRepaint = false;
    const seen = this.writes;
    const ticket = ++this.sent;
    const stop = new AbortController();
    this.stopRead = stop;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const gaveUp = new Promise<null>((done) => {
      stop.signal.addEventListener("abort", () => done(null));
      timer = setTimeout(() => stop.abort(), READ_GIVE_UP_MS);
    });
    let fresh;
    try {
      fresh = await Promise.race([this.client.list({ signal: stop.signal }), gaveUp]);
    } catch {
      fresh = null;
    } finally {
      clearTimeout(timer);
      if (this.stopRead === stop) this.stopRead = null;
    }
    if (!fresh || stop.signal.aborted) {
      if (stop.signal.reason === CLOSED) {
        this.wantRepaint = true;
        if (!this.closed) this.repaintAgain = true;
      } else if (!this.repaintAgain) this.retryLater();
      return;
    }
    this.failures = 0;
    if (this.writes !== seen || this.inflight > 0 || this.repaintAgain) {
      this.repaintAgain = true;
      return;
    }
    if (!this.latest(ticket)) return;
    this.set({ themes: fresh.themes, active: fresh.active, ...(ticket > this.failed ? { loadError: "" } : {}) });
    swapSheet(this.doc, fresh.rev, fresh.active).catch(() => false);
  }

  private landed(): void {
    this.writes += 1;
    void this.repaint();
  }

  pick(choice: ThemeChoice, painter: ThemePainter, versions?: ThemeVersions): Promise<Settled> {
    const n = ++this.picks;
    return this.track(async () => {
      const turn = this.queue.then(() => this.client.pick(choice, versions, () => this.landed()));
      this.queue = turn.catch(() => undefined);
      this.pickSeq += 1;
      this.picking += 1;
      const saved = await turn
        .catch((e: unknown) => {
          if (isApiError(e) && e.kind === "network") this.wantRepaint = true;
          const board = staleBoard(e);
          if (board) this.showBoard(board, n);
          throw e;
        })
        .finally(() => {
          this.pickSeq += 1;
          this.picking -= 1;
        });
      this.observe(saved.active);
      const at = { ...this.changes };
      const modes = MODES.filter((mode) => "theme" in choice || mode in choice);
      const isCurrent = (board?: ActiveTheme) => modes.every((mode) =>
        this.changes[mode] === at[mode] && (!board || board[mode] === saved.active[mode]),
      );
      if (n !== this.picks) {
        painter.release();
        this.wantRepaint = true;
        return { saved, paintError: null, isCurrent };
      }
      this.setActive(saved.active);
      try {
        await painter.commit(saved.rev, saved.active);
        return { saved, paintError: null, isCurrent };
      } catch (e) {
        return { saved, paintError: errorText(e), isCurrent };
      }
    });
  }

  private showBoard(board: ThemeStale, n: number): void {
    if (n !== this.picks || this.inflight > 1) {
      this.wantRepaint = true;
      return;
    }
    this.setActive(board.active);
    swapSheet(this.doc, board.rev, board.active).catch(() => this.repaint());
  }

  restore(id: string, file: unknown, guard: ThemeGuard): Promise<ThemeSaved> {
    return this.track(async () => {
      const saved = await this.marked(() => this.client.save(id, file, guard));
      if (this.marks.get(saved) === this.mark() && !this.picking) this.observe(saved.active);
      this.keep(saved.theme);
      return saved;
    });
  }

  async paint(saved: { active: ActiveTheme; rev: string | null }, painter: ThemePainter): Promise<string | null> {
    const since = this.marks.get(saved);
    if (since !== undefined && since !== this.mark()) {
      painter.release();
      void this.repaint();
      return null;
    }
    this.setActive(saved.active);
    try {
      await painter.commit(saved.rev, saved.active);
      return null;
    } catch (e) {
      return errorText(e);
    }
  }

  async apply(entry: ThemeEntry, target: PickTarget, painter: ThemePainter, dark: boolean, current: string, stay = false): Promise<Applied> {
    if (!stay) painter.hold(targetMode(target, dark) === modeOf(dark) && entry.key !== current ? entry.theme : null, dark);
    const word = pickWord(target);
    try {
      const { saved, paintError, isCurrent } = await this.pick(choiceFor(entry.id, target), painter, versionsOf(entry));
      const undo = { ...undoFor(saved.previous, target, saved.previousVersions), isCurrent };
      if (paintError) return { text: `${word} ${entry.name} is saved, but ${paintError}. Reload the page to see it.`, undo, fail: true, ok: true };
      return { text: `${word}: ${entry.name}.`, undo, fail: false, ok: true };
    } catch (e) {
      if (!stay) painter.release();
      return { text: `Could not switch the theme: ${errorText(e)}`, undo: null, fail: true, ok: false };
    }
  }

  async discard(id: string, guard: ThemeGuard | undefined): Promise<void> {
    await this.track(() => this.client.remove(id, guard, { draft: true }));
    this.drop(id);
  }

  async saved(saved: ThemeSaved, edited: EditTarget, pick: PickTarget, painter: ThemePainter, dark: boolean): Promise<Applied> {
    this.keep(saved.theme);
    const before = edited.id && restorable(edited.id, edited.file) ? { id: edited.id, file: edited.file, guard: { version: saved.theme.version } } : undefined;
    const lost = edited.id && !before ? " The earlier version no longer passes the board's checks, so Undo cannot bring it back." : "";
    const name = saved.theme.name;
    painter.hold(targetMode(pick, dark) === modeOf(dark) ? resolveTheme(saved.theme.file as ThemeFile) : null, dark);
    const word = pickWord(pick);
    try {
      const { saved: picked, paintError, isCurrent } = await this.pick(choiceFor(saved.theme.id, pick), painter, { [saved.theme.id]: saved.theme.version });
      const undo = { ...undoFor(picked.previous, pick, picked.previousVersions), isCurrent, ...(before ? { restore: before } : {}) };
      if (paintError) return { text: `${word} ${name} is saved, but ${paintError}. Reload the page to see it.${lost}`, undo, fail: true, ok: true };
      return { text: `${word}: ${name}, saved to your themes.${lost}`, undo, fail: false, ok: true };
    } catch (e) {
      painter.release();
      void this.repaint();
      return { text: `${name} is saved, but could not switch to it: ${errorText(e)}.${lost}`, undo: before ? { choice: null, restore: before } : null, fail: true, ok: false };
    }
  }

  async deleted(deleted: ThemeDeleted, file: ThemeFile, painter: ThemePainter | null): Promise<Notice> {
    this.drop(deleted.deleted);
    const paintError = painter ? await this.paint(deleted, painter) : (void this.repaint(), null);
    const undo = restorable(deleted.deleted, file) ? { choice: null, restore: { id: deleted.deleted, file, guard: { create: true as const } } } : null;
    const lost = undo ? "" : " It no longer passes the board's checks, so it cannot be restored.";
    if (paintError) return { text: `Deleted ${file.name}, but ${paintError}. Reload the page to see the board's theme.${lost}`, undo, fail: true };
    return { text: `Deleted ${file.name}.${lost}`, undo, fail: false };
  }

  restoreChoice(choice: ThemeChoice, painter: ThemePainter, versions?: ThemeVersions): Promise<Settled> {
    if (this.picking) return Promise.reject(new Error("A theme change is in progress. Try again when it finishes."));
    return this.pick(choice, painter, versions);
  }

  async undo(action: Undo, painter: ThemePainter, dark: boolean): Promise<Notice> {
    painter.hold(null, dark);
    let restored: ThemeSaved | null = null;
    let versions = action.versions;
    try {
      if (action.restore) restored = await this.restore(action.restore.id, action.restore.file, action.restore.guard);
      const back = restored;
      if (back && ownVersion(versions, back.theme.id) !== undefined) versions = { ...versions, [back.theme.id]: back.theme.version };
      const choice = action.isCurrent?.(back?.active) === false ? null : action.choice;
      if (!choice && !back) {
        painter.release();
        return { text: "Kept the newer theme selection.", undo: null, fail: false };
      }
      const paintError = choice ? (await this.restoreChoice(choice, painter, versions)).paintError : back ? await this.paint(back, painter) : null;
      if (paintError) return { text: `The previous theme is saved, but ${paintError}. Reload the page to see it.`, undo: null, fail: true };
      return { text: choice || !action.isCurrent ? "Restored the previous theme." : "Restored the previous file. Kept the newer theme selection.", undo: null, fail: false };
    } catch (e) {
      painter.release();
      const again = restored ? { choice: action.choice, isCurrent: action.isCurrent, ...(versions ? { versions } : {}) } : action;
      return { text: `Could not restore the previous theme: ${errorText(e)}`, undo: again, fail: true };
    }
  }
}
