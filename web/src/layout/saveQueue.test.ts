import { describe, expect, it, vi } from "vitest";
import type { BucketLayout } from "../api/generated/BucketLayout";
import { defaultPresetFor, type Bucket, type BucketSave, type LayoutClient } from "../api/layouts";
import { SaveQueue } from "./saveQueue";

function deferredClient() {
  const calls: { bucket: string; save: BucketSave; finish: (ok: boolean) => void }[] = [];
  const client: LayoutClient = {
    list: vi.fn(),
    savePreset: vi.fn(),
    remove: vi.fn(),
    saveBucket: vi.fn(
      (bucket: Bucket, save: BucketSave) =>
        new Promise<BucketLayout>((resolve, reject) => {
          calls.push({ bucket, save, finish: (ok) => (ok ? resolve({ bucket, active: save.preset, defaultPreset: defaultPresetFor(bucket), layout: null, updatedAt: null }) : reject(new Error("down"))) });
        }),
    ),
  };
  return { client, calls };
}

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("SaveQueue", () => {
  it("sends one write per bucket at a time and only the newest of those waiting", async () => {
    const { client, calls } = deferredClient();
    const queue = new SaveQueue(client);
    const first = queue.save("desktop", { preset: "classic-3-column", layout: null });
    const second = queue.save("desktop", { preset: "split-triage", layout: null });
    const third = queue.save("desktop", { preset: "stacked-dispatch", layout: null });
    await tick();
    expect(calls.map((c) => c.save.preset)).toEqual(["classic-3-column"]);
    expect(queue.pending("desktop")).toBe(true);
    calls[0]?.finish(true);
    await expect(first).resolves.toEqual({ ok: true });
    await tick();
    expect(calls.map((c) => c.save.preset)).toEqual(["classic-3-column", "stacked-dispatch"]);
    calls[1]?.finish(true);
    await expect(second).resolves.toEqual({ ok: true });
    await expect(third).resolves.toEqual({ ok: true });
    expect(queue.pending("desktop")).toBe(false);
  });

  it("keeps buckets apart and reports a failed write", async () => {
    const { client, calls } = deferredClient();
    const queue = new SaveQueue(client);
    const desktop = queue.save("desktop", { preset: "split-triage", layout: null });
    const tablet = queue.save("tablet", { preset: "split-triage", layout: null });
    await tick();
    expect(calls.map((c) => c.bucket)).toEqual(["desktop", "tablet"]);
    calls[0]?.finish(false);
    calls[1]?.finish(true);
    expect(await desktop).toMatchObject({ ok: false });
    expect(await tablet).toEqual({ ok: true });
    expect(queue.pending("desktop")).toBe(false);
  });

  it("marks a bucket unread after a successful write until the caller confirms it", async () => {
    const { client, calls } = deferredClient();
    const queue = new SaveQueue(client);
    expect(queue.unread("desktop")).toBe(false);
    const first = queue.save("desktop", { preset: "split-triage", layout: null });
    await tick();
    queue.confirm("desktop");
    calls[0]?.finish(true);
    await first;
    expect(queue.unread("desktop")).toBe(true);
    queue.confirm("desktop");
    expect(queue.unread("desktop")).toBe(false);
  });
});
