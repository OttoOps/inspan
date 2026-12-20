import { describe, expect, it } from "vitest";
import { boardLayouts } from "../test/fixtures";
import { CACHE_PREFIX, defaultSource, presetIdFor, readCache, readChoice, readKept, readLayout, serverSource, stableKey, unfold, writeCache, writeChoice, writeKept } from "./document";

const IDS = ["needs", "initiatives", "issues", "prs"];

function doc(overrides: Record<string, unknown> = {}) {
  return {
    grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: ["needs"], id: "1" }, size: 100 }], size: 100 }, width: 100, height: 100, orientation: "VERTICAL" },
    panels: { needs: { id: "needs", contentComponent: "needs", title: "Needs you" } },
    inspan: { schema: 1, hidden: ["prs"] },
    ...overrides,
  };
}

function memory(): { getItem(k: string): string | null; setItem(k: string, v: string): void; removeItem(k: string): void; data: Map<string, string> } {
  const data = new Map<string, string>();
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
}

describe("layout documents", () => {
  it("reads a saved document of this schema and drops unknown hidden ids", () => {
    const read = readLayout(doc({ inspan: { schema: 1, hidden: ["prs", "ghost", 4] } }), IDS);
    expect(read?.inspan.hidden).toEqual(["prs"]);
  });

  it("keeps the revision a document was saved at, and reads one saved before revisions as having none", () => {
    expect(readLayout(doc({ inspan: { schema: 1, rev: 2, hidden: ["prs"] } }), IDS)?.inspan.rev).toBe(2);
    expect(readLayout(doc(), IDS)?.inspan).toEqual({ schema: 1, hidden: ["prs"] });
    expect(readLayout(doc({ inspan: { schema: 1, rev: "2", hidden: [] } }), IDS)?.inspan.rev).toBeUndefined();
  });

  it.each([
    ["an older schema", doc({ inspan: { schema: 0, hidden: [] } })],
    ["no schema marker", doc({ inspan: undefined })],
    ["an unknown pane", doc({ panels: { ghost: { id: "ghost", contentComponent: "ghost" } } })],
    ["a renamed component", doc({ panels: { needs: { id: "needs", contentComponent: "prs" } } })],
    ["a panel whose id is not its key", doc({ panels: { needs: { id: "ghost", contentComponent: "needs" } } })],
    ["an active view outside its group", doc({ grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: ["needs"], activeView: "prs" } }] } } })],
    ["no panels", doc({ panels: {} })],
    ["a leaf root", doc({ grid: { root: { type: "leaf", data: {} } } })],
    ["an empty grid", doc({ grid: { root: { type: "branch", data: [] } }, inspan: { schema: 1, hidden: ["needs", "initiatives", "issues", "prs"] } })],
    ["a panel the grid does not place", doc({ panels: { needs: { id: "needs", contentComponent: "needs" }, prs: { id: "prs", contentComponent: "prs" } } })],
    ["a grid view with no panel", doc({ grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: ["needs", "prs"] } }] } } })],
    ["not an object", "stacked"],
    ["null", null],
  ])("refuses %s", (_name, value) => {
    expect(readLayout(value, IDS)).toBeNull();
  });

  it("lists a hidden pane only when the grid does not place it", () => {
    expect(readLayout(doc({ inspan: { schema: 1, hidden: ["needs", "prs"] } }), IDS)?.inspan.hidden).toEqual(["prs"]);
  });

  it("saves a folded pane at its expanded size, taken from the nearest siblings first as an expand takes it", () => {
    const leaf = (views: string[], size: number) => ({ type: "leaf", data: { views }, size });
    const root = {
      type: "branch",
      data: [leaf(["needs"], 50), leaf(["initiatives"], 168), { type: "branch", data: [leaf(["issues"], 700), leaf(["prs"], 500)], size: 482 }],
    };
    unfold(root, [{ id: "needs", size: 300, row: false }]);
    expect(root.data.map((n) => n.size)).toEqual([300, 168, 232]);

    const row = {
      type: "branch",
      data: [leaf(["needs"], 600), { type: "branch", data: [leaf(["issues"], 700), leaf(["prs"], 500)], size: 50 }],
    };
    unfold(row, [
      { id: "issues", size: 400, row: true },
      { id: "prs", size: 400, row: true },
    ]);
    expect(row.data.map((n) => n.size)).toEqual([250, 400]);

    const nested = {
      type: "branch",
      data: [leaf(["needs"], 600), { type: "branch", data: [leaf(["issues"], 50), leaf(["prs"], 1150)], size: 50 }],
    };
    unfold(nested, [
      { id: "issues", size: 400, row: true },
      { id: "issues", size: 754, row: false },
      { id: "prs", size: 400, row: true },
    ]);
    expect(nested.data.map((n) => n.size)).toEqual([250, 400]);
    expect((nested.data[1] as { data: { size: number }[] }).data.map((n) => n.size)).toEqual([754, 446]);

    const tall = {
      type: "branch",
      data: [leaf(["needs"], 530), leaf(["initiatives"], 580), { type: "branch", data: [leaf(["issues"], 700), leaf(["prs"], 500)], size: 42 }],
    };
    const least = () => 96;
    unfold(tall, [
      { id: "issues", size: 300, row: true },
      { id: "prs", size: 300, row: true },
    ], least);
    expect(tall.data.map((n) => n.size)).toEqual([530, 322, 300]);

    const squeezed = {
      type: "branch",
      data: [leaf(["needs"], 530), leaf(["initiatives"], 200), { type: "branch", data: [leaf(["issues"], 700), leaf(["prs"], 500)], size: 42 }],
    };
    unfold(squeezed, [{ id: "issues", size: 300, row: true }], least);
    expect(squeezed.data.map((n) => n.size)).toEqual([376, 96, 300]);

    const short = {
      type: "branch",
      data: [leaf(["needs"], 216), leaf(["initiatives"], 265), { type: "branch", data: [leaf(["issues"], 700), leaf(["prs"], 500)], size: 42 }],
    };
    unfold(short, [{ id: "issues", size: 812, row: true }], least);
    expect(short.data.map((n) => n.size)).toEqual([96, 96, 331]);
  });

  it("compares documents regardless of key order", () => {
    expect(stableKey({ a: 1, b: { c: [1, { e: 2, d: 3 }] } })).toBe(stableKey({ b: { c: [1, { d: 3, e: 2 }] }, a: 1 }));
    expect(stableKey({ a: 1 })).not.toBe(stableKey({ a: 2 }));
  });

  it("resolves the server's layout for a bucket, and nothing from a malformed reply", () => {
    const layouts = boardLayouts({ buckets: [{ bucket: "desktop", active: "split-triage", defaultPreset: "glance", layout: null, updatedAt: null }] });
    expect(serverSource(layouts, "desktop")).toEqual({ preset: "split-triage", layout: null });
    expect(serverSource(layouts, "tablet")).toEqual({ preset: "glance", layout: null });
    expect(serverSource(layouts, "phone")).toEqual({ preset: "stacked-dispatch", layout: null });
    expect(serverSource({}, "desktop")).toBeNull();
    expect(serverSource(null, "desktop")).toBeNull();
  });

  it("opens an unset bucket in Glance wider than a phone, and a phone in Stacked Dispatch", () => {
    expect(defaultSource("phone")).toEqual({ preset: "stacked-dispatch", layout: null });
    for (const bucket of ["tablet", "desktop", "ultrawide"] as const) expect(defaultSource(bucket)).toEqual({ preset: "glance", layout: null });
  });

  it("keeps a saved Stacked Dispatch pick and its arrangement on a desktop bucket", () => {
    const own = { own: true };
    const layouts = boardLayouts({
      buckets: [
        { bucket: "desktop", active: "stacked-dispatch", defaultPreset: "glance", layout: null, updatedAt: "2026-12-03T10:00:00Z" },
        { bucket: "ultrawide", active: "stacked-dispatch", defaultPreset: "glance", layout: own, updatedAt: "2026-12-03T10:00:00Z" },
      ],
    });
    expect(serverSource(layouts, "desktop")).toEqual({ preset: "stacked-dispatch", layout: null });
    expect(serverSource(layouts, "ultrawide")).toEqual({ preset: "stacked-dispatch", layout: own });
  });

  it("caches a bucket's layout and reads it back", () => {
    const storage = memory();
    writeCache(storage, "desktop", { preset: "focus", layout: { a: 1 } });
    expect(storage.data.has(`${CACHE_PREFIX}desktop`)).toBe(true);
    expect(readCache(storage, "desktop")).toEqual({ preset: "focus", layout: { a: 1 } });
    expect(readCache(storage, "tablet")).toBeNull();
  });

  it("reads older return presets and keeps phone tab choices independent", () => {
    const storage = memory();
    storage.setItem(`${CACHE_PREFIX}choice.desktop`, "classic-3-column");
    expect(readChoice(storage, "desktop")).toBe("classic-3-column");
    expect(writeChoice(storage, "phone", "glance")).toBe(true);
    expect(writeChoice(storage, "desktop", "split-triage")).toBe(true);
    expect(readChoice(storage, "desktop")).toBe("split-triage");
    expect(readChoice(storage, "phone")).toBe("glance");
    expect(readChoice(storage, "tablet")).toBeNull();
  });

  it("uses a return preset chosen without storage until the next saved choice, even after Back", () => {
    const storage = memory();
    const initial: unknown = window.history.state;
    try {
      writeChoice(storage, "desktop", "split-triage");
      writeChoice(null, "desktop", "classic-3-column");
      const earlier: unknown = window.history.state;
      expect(readChoice(storage, "desktop")).toBe("classic-3-column");
      writeChoice(storage, "desktop", "split-triage");
      expect(readChoice(null, "desktop")).toBe("split-triage");
      window.history.replaceState(earlier, "");
      expect(readChoice(storage, "desktop")).toBe("split-triage");
    } finally {
      window.history.replaceState(initial, "");
    }
  });

  it("works without storage, with storage that throws, and with junk in it", () => {
    const throwing = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
      removeItem: () => {
        throw new Error("denied");
      },
    };
    expect(() => writeCache(throwing, "desktop", { preset: "x", layout: null })).not.toThrow();
    expect(readCache(throwing, "desktop")).toBeNull();
    expect(readCache(null, "desktop")).toBeNull();
    const junk = memory();
    junk.setItem(`${CACHE_PREFIX}desktop`, "{not json");
    expect(readCache(junk, "desktop")).toBeNull();
    junk.setItem(`${CACHE_PREFIX}desktop`, JSON.stringify({ layout: null }));
    expect(readCache(junk, "desktop")).toBeNull();
  });

  it("keeps a preset's changes in storage, in memory without it, and forgets them even when storage refuses", () => {
    const layout = doc();
    const data = new Map<string, string>();
    const storage = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v), removeItem: (k: string) => void data.delete(k) };
    const spare = new Map<string, string>();
    writeKept(storage, spare, "desktop", "stacked-dispatch", null, layout);
    expect(readKept(storage, spare, "desktop", "stacked-dispatch", null)).toEqual(layout);
    expect(readKept(storage, spare, "desktop", "stacked-dispatch", { other: true })).toBeNull();
    writeKept(null, spare, "tablet", "glance", null, layout);
    expect(readKept(null, spare, "tablet", "glance", null)).toEqual(layout);
    const stuck = { ...storage, removeItem: () => { throw new Error("denied"); } };
    writeKept(stuck, spare, "desktop", "stacked-dispatch", null, null);
    expect(readKept(stuck, spare, "desktop", "stacked-dispatch", null)).toBeNull();
    expect(readKept(stuck, new Map(), "desktop", "stacked-dispatch", null)).toBeNull();
    writeKept(stuck, spare, "desktop", "stacked-dispatch", null, layout);
    expect(readKept(stuck, spare, "desktop", "stacked-dispatch", null)).toEqual(layout);
    const full = { ...storage, setItem: () => { throw new Error("full"); } };
    writeKept(full, spare, "desktop", "stacked-dispatch", null, { ...layout, other: 1 });
    expect(readKept(full, spare, "desktop", "stacked-dispatch", null)).toEqual({ ...layout, other: 1 });
    expect(readKept(full, new Map(), "desktop", "stacked-dispatch", null)).toEqual(layout);
    const locked = { getItem: storage.getItem, setItem: () => { throw new Error("locked"); }, removeItem: () => { throw new Error("locked"); } };
    writeKept(locked, spare, "desktop", "stacked-dispatch", null, null);
    expect(readKept(locked, spare, "desktop", "stacked-dispatch", null)).toBeNull();
    expect(readKept(locked, new Map(), "desktop", "stacked-dispatch", null)).toEqual(layout);
  });

  it("turns a preset name into a fresh id the server accepts", () => {
    const fixed = () => "abcde";
    expect(presetIdFor("Morning Triage!", new Set(), fixed)).toBe("morning-triage-abcde");
    expect(presetIdFor("Desktop", new Set(), fixed)).toBe("preset-desktop-abcde");
    expect(presetIdFor("Split Triage", new Set(), fixed)).toBe("preset-split-triage-abcde");
    expect(presetIdFor("☕", new Set(), fixed)).toBe("preset-abcde");
    const suffixes = ["taken", "fresh"];
    expect(presetIdFor("Focus", new Set(["focus-taken"]), () => suffixes.shift() ?? "")).toBe("focus-fresh");
    expect(presetIdFor("x".repeat(100), new Set()).length).toBeLessThanOrEqual(64);
    expect(presetIdFor("y".repeat(100), new Set()).length).toBeLessThanOrEqual(64);
    expect(presetIdFor("Focus", new Set())).toMatch(/^focus-[a-z0-9]{5}$/);
  });
});
