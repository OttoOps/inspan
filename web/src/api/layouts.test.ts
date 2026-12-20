import { describe, expect, it } from "vitest";
import { boardLayouts, fakeFetch, headersOf } from "../test/fixtures";
import { CSRF_HEADER } from "./csrf";
import { createHttpClient } from "./http";
import { BUCKETS, BUILTIN_PRESETS, bucketFor, createLayoutClient, LAYOUT_VERSION, resolveLayout } from "./layouts";

function client(reply: Parameters<typeof fakeFetch>[0], maxBytes?: number) {
  const f = fakeFetch(reply);
  const layouts = createLayoutClient(createHttpClient({ csrf: "tok", loopback: true, fetch: f.fetch }), maxBytes);
  return { layouts, calls: f.calls };
}

describe("layout client", () => {
  it("lists layouts", async () => {
    const { layouts, calls } = client(() => ({ status: 200, body: boardLayouts() }));
    const got = await layouts.list();
    expect(calls[0]?.url).toBe("/api/board/layouts");
    expect(got.presets.map((p) => p.id)).toEqual([...BUILTIN_PRESETS]);
  });

  it("saves a bucket with the layout version and unwraps the reply", async () => {
    const saved = { bucket: "desktop", active: "split-triage", defaultPreset: "glance", layout: { grid: 1 }, updatedAt: "2026-12-01T10:00:00Z" };
    const { layouts, calls } = client(() => ({ status: 201, body: { bucket: saved } }));
    await expect(layouts.saveBucket("desktop", { preset: "split-triage", layout: { grid: 1 } })).resolves.toEqual(saved);
    expect(calls[0]?.url).toBe("/api/board/layouts/desktop");
    expect(calls[0]?.init.method).toBe("PUT");
    expect(headersOf(calls[0])[CSRF_HEADER]).toBe("tok");
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ version: LAYOUT_VERSION, preset: "split-triage", layout: { grid: 1 } });
  });

  it("leaves the layout out of a bucket save that only switches preset", async () => {
    const { layouts, calls } = client(() => ({
      status: 200,
      body: { bucket: { bucket: "phone", active: "stacked-dispatch", defaultPreset: "stacked-dispatch", layout: null, updatedAt: null } },
    }));
    await layouts.saveBucket("phone", { preset: "stacked-dispatch" });
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ version: 1, preset: "stacked-dispatch" });
  });

  it("saves a named preset and unwraps the reply", async () => {
    const preset = { id: "mine", name: "Mine", builtin: false, bucket: null, layout: { a: 1 }, updatedAt: "2026-12-01T10:00:00Z" };
    const { layouts, calls } = client(() => ({ status: 201, body: { preset } }));
    await expect(layouts.savePreset("mine", { name: "Mine", layout: { a: 1 } })).resolves.toEqual(preset);
    expect(JSON.parse(String(calls[0]?.init.body))).toEqual({ version: 1, name: "Mine", bucket: null, layout: { a: 1 } });
  });

  it("deletes a custom preset", async () => {
    const { layouts, calls } = client(() => ({ status: 200, body: { deleted: "mine" } }));
    await expect(layouts.remove("mine")).resolves.toEqual({ deleted: "mine" });
    expect(calls[0]?.init.method).toBe("DELETE");
    expect(headersOf(calls[0])[CSRF_HEADER]).toBe("tok");
  });

  it("refuses to change or delete a built-in preset without a request", async () => {
    const { layouts, calls } = client(() => ({ status: 200, body: {} }));
    await expect(layouts.savePreset("split-triage", { name: "x", layout: {} })).rejects.toMatchObject({ status: 403 });
    await expect(layouts.remove("stacked-dispatch")).rejects.toMatchObject({ status: 403 });
    expect(calls).toHaveLength(0);
  });

  it("refuses a preset id that names a bucket", async () => {
    const { layouts, calls } = client(() => ({ status: 200, body: {} }));
    await expect(layouts.savePreset("desktop", { name: "x", layout: {} })).rejects.toMatchObject({ status: 400 });
    expect(calls).toHaveLength(0);
  });

  it("refuses a layout over the size cap before sending it", async () => {
    const { layouts, calls } = client(() => ({ status: 200, body: {} }), 32);
    const big = { text: "x".repeat(64) };
    await expect(layouts.saveBucket("desktop", { preset: "stacked-dispatch", layout: big })).rejects.toMatchObject({ kind: "too-large" });
    expect(calls).toHaveLength(0);
  });

  it("surfaces the server's refusal", async () => {
    const { layouts } = client(() => ({ status: 409, body: { error: "a preset named Mine already exists" } }));
    await expect(layouts.savePreset("mine2", { name: "Mine", layout: {} })).rejects.toMatchObject({
      kind: "http",
      status: 409,
      message: "a preset named Mine already exists",
    });
  });
});

describe("bucketFor", () => {
  it.each([
    [390, "phone"],
    [720, "phone"],
    [721, "tablet"],
    [1120, "tablet"],
    [1440, "desktop"],
    [2199, "desktop"],
    [2560, "ultrawide"],
  ] as const)("puts %i px in %s", (width, bucket) => {
    expect(bucketFor(width)).toBe(bucket);
  });
});

describe("resolveLayout", () => {
  it("uses the bucket's own saved document over its preset", () => {
    const layouts = boardLayouts({
      buckets: [{ bucket: "desktop", active: "split-triage", defaultPreset: "glance", layout: { own: true }, updatedAt: null }],
    });
    expect(resolveLayout(layouts, "desktop")).toMatchObject({ presetId: "split-triage", layout: { own: true } });
  });

  it("falls back to Stacked Dispatch when a saved bucket's preset is gone", () => {
    const layouts = boardLayouts({ buckets: [{ bucket: "tablet", active: "deleted", defaultPreset: "glance", layout: null, updatedAt: "2026-12-03T10:00:00Z" }] });
    expect(resolveLayout(layouts, "tablet")).toMatchObject({ presetId: "stacked-dispatch", layout: null });
  });

  it("opens a bucket the reply leaves out in its default: Stacked Dispatch on a phone, Glance wider", () => {
    const layouts = boardLayouts({ buckets: [] });
    expect(BUCKETS.map((b) => resolveLayout(layouts, b).presetId)).toEqual(["stacked-dispatch", "glance", "glance", "glance"]);
    expect(resolveLayout(layouts, "desktop")).toMatchObject({ preset: { id: "glance", builtin: true }, layout: null });
  });

  it("keeps an explicit Stacked Dispatch pick on a desktop bucket", () => {
    const layouts = boardLayouts({ buckets: [{ bucket: "desktop", active: "stacked-dispatch", defaultPreset: "glance", layout: null, updatedAt: "2026-12-03T10:00:00Z" }] });
    expect(resolveLayout(layouts, "desktop")).toMatchObject({ presetId: "stacked-dispatch", layout: null });
  });

  it("uses a custom preset's document when the bucket has none", () => {
    const layouts = boardLayouts({
      buckets: [{ bucket: "phone", active: "mine", defaultPreset: "stacked-dispatch", layout: null, updatedAt: null }],
      presets: [
        ...boardLayouts().presets,
        { id: "mine", name: "Mine", builtin: false, bucket: "phone", layout: { mine: 1 }, updatedAt: null },
      ],
    });
    expect(resolveLayout(layouts, "phone")).toMatchObject({ presetId: "mine", layout: { mine: 1 } });
  });
});
