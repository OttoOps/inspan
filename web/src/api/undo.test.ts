import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { UndoQueue } from "./undo";

describe("UndoQueue", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const queue = (secs = 5) => new UndoQueue({ windowMs: () => secs * 1000 });

  it("sends after the window closes", async () => {
    const q = queue();
    const run = vi.fn(async () => undefined);
    const done = q.schedule({ key: "c1", label: "reply", run });
    await vi.advanceTimersByTimeAsync(4999);
    expect(run).not.toHaveBeenCalled();
    expect(q.has("c1")).toBe(true);
    await vi.advanceTimersByTimeAsync(1);
    await expect(done).resolves.toEqual({ status: "sent" });
    expect(run).toHaveBeenCalledTimes(1);
    expect(q.entries()).toEqual([]);
  });

  it("sends nothing when cancelled inside the window", async () => {
    const q = queue();
    const run = vi.fn(async () => undefined);
    const done = q.schedule({ key: "c1", label: "reply", run });
    await vi.advanceTimersByTimeAsync(2000);
    expect(q.cancel("c1")).toBe(true);
    await vi.advanceTimersByTimeAsync(10000);
    await expect(done).resolves.toEqual({ status: "cancelled" });
    expect(run).not.toHaveBeenCalled();
  });

  it("drops a waiting job with a reason and frees its key", async () => {
    const q = queue();
    const run = vi.fn(async () => undefined);
    const done = q.schedule({ key: "c1", label: "reply", run });
    expect(q.drop("c1", "c1 was replaced")).toBe(true);
    await expect(done).resolves.toEqual({ status: "skipped", reason: "c1 was replaced" });
    expect(q.has("c1")).toBe(false);
    await vi.advanceTimersByTimeAsync(10000);
    expect(run).not.toHaveBeenCalled();
  });

  it("refuses a second job for a key that is already waiting", () => {
    const q = queue();
    expect(q.schedule({ key: "c1", label: "a", run: async () => undefined })).not.toBeNull();
    expect(q.schedule({ key: "c1", label: "b", run: async () => undefined })).toBeNull();
  });

  it("skips the send when the guard names a reason", async () => {
    const q = queue();
    const run = vi.fn(async () => undefined);
    const done = q.schedule({ key: "c1", label: "reply", run, guard: () => "already resolved" });
    await vi.advanceTimersByTimeAsync(5000);
    await expect(done).resolves.toEqual({ status: "skipped", reason: "already resolved" });
    expect(run).not.toHaveBeenCalled();
  });

  it("reports a failed send and frees the key", async () => {
    const q = queue();
    const error = new Error("boom");
    const done = q.schedule({ key: "c1", label: "reply", run: async () => Promise.reject(error) });
    await vi.advanceTimersByTimeAsync(5000);
    await expect(done).resolves.toEqual({ status: "failed", error });
    expect(q.has("c1")).toBe(false);
  });

  it("cannot cancel a job once it is sending", async () => {
    const q = queue();
    let release = () => {};
    const done = q.schedule({ key: "c1", label: "reply", run: () => new Promise<void>((r) => (release = r)) });
    await vi.advanceTimersByTimeAsync(5000);
    expect(q.entries()[0]?.sending).toBe(true);
    expect(q.cancel("c1")).toBe(false);
    release();
    await expect(done).resolves.toEqual({ status: "sent" });
  });

  it("notifies listeners when a job starts, sends and ends", async () => {
    const q = queue(1);
    const listener = vi.fn();
    q.subscribe(listener);
    q.schedule({ key: "c1", label: "reply", run: async () => undefined });
    expect(listener).toHaveBeenCalledTimes(1);
    expect(q.remainingMs("c1")).toBe(1000);
    await vi.advanceTimersByTimeAsync(300);
    expect(q.remainingMs("c1")).toBe(700);
    await vi.advanceTimersByTimeAsync(700);
    expect(listener).toHaveBeenCalledTimes(3);
    expect(q.entries()).toEqual([]);
  });

  it("clear cancels every waiting job", async () => {
    const q = queue();
    const a = q.schedule({ key: "a", label: "a", run: async () => undefined });
    const b = q.schedule({ key: "b", label: "b", run: async () => undefined });
    q.clear();
    await expect(a).resolves.toEqual({ status: "cancelled" });
    await expect(b).resolves.toEqual({ status: "cancelled" });
  });

  it("reads the window when each job is scheduled", () => {
    let secs = 5;
    const q = new UndoQueue({ windowMs: () => secs * 1000 });
    q.schedule({ key: "a", label: "a", run: async () => undefined });
    secs = 3;
    q.schedule({ key: "b", label: "b", run: async () => undefined });
    expect(q.entries().map((e) => e.ms)).toEqual([5000, 3000]);
  });
});
