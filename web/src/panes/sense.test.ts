import { describe, expect, it } from "vitest";
import { newIssue } from "../test/fixtures";
import { newGroups } from "./newIssues";
import { readSense } from "./sense";

describe("model judgments", () => {
  it("keeps only the allowed answers and names that are words from the title", () => {
    const s = readSense({
      provider: "unridden",
      reports: { a: "broken", b: "urgent", c: 3 },
      asks: { q: "approve", r: "delete" },
      names: { "Adopt the media storage plan": "media storage", "Sync the ledger": "Accounting", "Empty name": " " },
    });
    expect(s).toEqual({ by: "Sidepull", reports: { a: "broken" }, asks: { q: "approve" }, names: { "Adopt the media storage plan": "media storage" } });
    expect(readSense({ provider: "typesafe" })?.by).toBe("Jev");
  });

  it("has nothing to say without judgments", () => {
    for (const raw of [undefined, null, "x", 4]) expect(readSense(raw)).toBeNull();
    expect(readSense({ reports: [], asks: null, names: "x" })).toMatchObject({ reports: {}, asks: {}, names: {} });
  });

  it("sorts reports by kind and shows the ones nobody has judged", () => {
    const list = ["n1", "n2", "n3"].map((id, i) => newIssue(id, "acme/widgets", i + 1, { at: `2026-12-0${i + 1}T10:00:00Z` }));
    expect(newGroups(list, "kind", { n1: "upkeep", n3: "broken" }).map((g) => [g.name, g.rows.map((r) => r.id)])).toEqual([
      ["Broken", ["n3"]],
      ["Upkeep", ["n1"]],
      ["Not sorted yet", ["n2"]],
    ]);
  });
});
