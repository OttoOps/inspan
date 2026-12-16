export const DEFAULT_UNDO_SECS = 3;

export type UndoOutcome =
  | { status: "sent"; value?: unknown }
  | { status: "cancelled" }
  | { status: "skipped"; reason: string }
  | { status: "failed"; error: unknown };

export interface UndoEntry {
  readonly key: string;
  readonly label: string;
  readonly ms: number;
  readonly until: number;
  readonly sending: boolean;
}

export interface UndoJob {
  key: string;
  label: string;
  run: () => Promise<unknown>;
  guard?: () => string | null;
}

interface Slot {
  entry: UndoEntry;
  job: UndoJob;
  timer: ReturnType<typeof setTimeout>;
  settle: (outcome: UndoOutcome) => void;
}

export interface UndoQueueOptions {
  windowMs: () => number;
  now?: () => number;
}

export class UndoQueue {
  private readonly slots = new Map<string, Slot>();
  private readonly listeners = new Set<() => void>();
  private snapshot: readonly UndoEntry[] = [];
  private readonly windowMs: () => number;
  private readonly now: () => number;

  constructor(options: UndoQueueOptions) {
    this.windowMs = options.windowMs;
    this.now = options.now ?? (() => performance.now());
  }

  has(key: string): boolean {
    return this.slots.has(key);
  }

  entries(): readonly UndoEntry[] {
    return this.snapshot;
  }

  remainingMs(key: string): number {
    const slot = this.slots.get(key);
    return slot ? Math.max(0, slot.entry.until - this.now()) : 0;
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  schedule(job: UndoJob): Promise<UndoOutcome> | null {
    if (this.slots.has(job.key)) return null;
    const ms = Math.max(0, this.windowMs());
    return new Promise<UndoOutcome>((settle) => {
      const entry: UndoEntry = { key: job.key, label: job.label, ms, until: this.now() + ms, sending: false };
      const timer = setTimeout(() => void this.fire(job.key), ms);
      this.slots.set(job.key, { entry, job, timer, settle });
      this.changed();
    });
  }

  cancel(key: string): boolean {
    const slot = this.slots.get(key);
    if (!slot || slot.entry.sending) return false;
    clearTimeout(slot.timer);
    this.finish(key, { status: "cancelled" });
    return true;
  }

  drop(key: string, reason: string): boolean {
    const slot = this.slots.get(key);
    if (!slot || slot.entry.sending) return false;
    clearTimeout(slot.timer);
    this.finish(key, { status: "skipped", reason });
    return true;
  }

  clear(): void {
    for (const [key, slot] of [...this.slots]) {
      if (slot.entry.sending) continue;
      clearTimeout(slot.timer);
      this.finish(key, { status: "cancelled" });
    }
  }

  private async fire(key: string): Promise<void> {
    const slot = this.slots.get(key);
    if (!slot || slot.entry.sending) return;
    const reason = slot.job.guard?.() ?? null;
    if (reason !== null) {
      this.finish(key, { status: "skipped", reason });
      return;
    }
    slot.entry = { ...slot.entry, sending: true };
    this.changed();
    try {
      const value = await slot.job.run();
      this.finish(key, { status: "sent", value });
    } catch (error) {
      this.finish(key, { status: "failed", error });
    }
  }

  private finish(key: string, outcome: UndoOutcome): void {
    const slot = this.slots.get(key);
    if (!slot) return;
    this.slots.delete(key);
    slot.settle(outcome);
    this.changed();
  }

  private changed(): void {
    this.snapshot = [...this.slots.values()].map((s) => s.entry);
    for (const listener of [...this.listeners]) listener();
  }
}
