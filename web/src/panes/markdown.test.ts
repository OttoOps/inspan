import { describe, expect, it } from "vitest";
import { mdBlocks, TABLE_MAX_COLS, TABLE_MAX_ROWS } from "./markdown";

describe("mdBlocks inline work", () => {
  it("parses long hostile lines in linear time", () => {
    const n = 80_000;
    const lines = ["[".repeat(n), "**a ".repeat(n / 4), "`".repeat(n), "x http://a ".repeat(n / 10), "[a](".repeat(n / 4)];
    const t0 = performance.now();
    const blocks = mdBlocks(lines.join("\n\n"));
    expect(performance.now() - t0).toBeLessThan(1500);
    expect(blocks).toHaveLength(lines.length);
  });
});

describe("mdBlocks tables", () => {
  it("leaves a table wider than the column cap as text", () => {
    const head = Array.from({ length: TABLE_MAX_COLS + 1 }, (_, i) => `c${i}`).join(" | ");
    const sep = Array.from({ length: TABLE_MAX_COLS + 1 }, () => "-").join(" | ");
    expect(mdBlocks([head, sep, "x"].join("\n")).map((b) => b.t)).not.toContain("table");
  });

  it("stops a table at the row cap and keeps the rest as text", () => {
    const rows = Array.from({ length: TABLE_MAX_ROWS + 5 }, (_, i) => `| ${i} |`);
    const blocks = mdBlocks(["| n |", "| - |", ...rows].join("\n"));
    const table = blocks.find((b) => b.t === "table");
    expect(table && table.t === "table" ? table.rows.length : 0).toBe(TABLE_MAX_ROWS);
    expect(blocks[blocks.length - 1]?.t).toBe("p");
  });
});
