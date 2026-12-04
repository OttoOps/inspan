import { describe, expect, it } from "vitest";
import { mdBlocks, TABLE_MAX_COLS, TABLE_MAX_ROWS } from "./markdown";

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
