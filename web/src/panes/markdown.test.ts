import { describe, expect, it } from "vitest";
import { actionText, askCovered, mdBlocks, mdPlain, optWhy, TABLE_MAX_COLS, TABLE_MAX_ROWS } from "./markdown";

describe("mdBlocks inline work", () => {
  it("parses long hostile lines in linear time", () => {
    const n = 80_000;
    const lines = ["[".repeat(n), "**a ".repeat(n / 4), "`".repeat(n), "x http://a ".repeat(n / 10), "[a](".repeat(n / 4)];
    const t0 = performance.now();
    const blocks = mdBlocks(lines.join("\n\n"));
    expect(performance.now() - t0).toBeLessThan(1500);
    expect(blocks).toHaveLength(lines.length);
  });

  it("parses long runs of whitespace in linear time", () => {
    const sp = " ".repeat(80_000);
    const t0 = performance.now();
    for (const src of ["| h |\n" + sp + "x", "| h |\n|-" + sp + "x", "# a" + sp + "#x", "x" + sp + "x", sp + "x", "- a\n" + sp + "x"]) mdBlocks(src);
    expect(performance.now() - t0).toBeLessThan(1500);
  });

  it("trims a URL's trailing parentheses and long action lines in linear time", () => {
    const t0 = performance.now();
    mdBlocks("https://example.com/" + ")".repeat(80_000));
    const act = 'reply "a" ' + "“".repeat(80_000);
    expect(optWhy(act, ["a", "b"])).toEqual([null, null]);
    expect(askCovered(act, ["a", "b"])).toBe(false);
    expect(actionText("**ACTION NEEDED:** " + act)).toBeNull();
    expect(performance.now() - t0).toBeLessThan(1500);
  });

  it("reads a bare URL scheme as text around it", () => {
    expect(mdBlocks("The URL scheme is https://\nUse https:// then the host").map((b) => (b.t === "p" ? b.lines.map(mdPlain) : null))).toEqual([
      ["The URL scheme is https://", "Use https:// then the host"],
    ]);
  });

  it("keeps a balanced closing parenthesis in a bare URL", () => {
    const [b] = mdBlocks("see https://en.wikipedia.org/wiki/Foo_(bar)).");
    const link = b && b.t === "p" ? b.lines[0]?.find((n) => n.t === "a") : undefined;
    expect(link && link.t === "a" ? link.href : null).toBe("https://en.wikipedia.org/wiki/Foo_(bar)");
  });

  it("still reads headings with closing hashes and aligned separators", () => {
    expect(mdBlocks("## Open (2) ##")).toEqual([{ t: "h", level: 2, lines: [[{ t: "text", s: "Open (2)" }]] }]);
    const table = mdBlocks("| a | b |\n|:--| --:|\n| 1 | 2 |")[0];
    expect(table && table.t === "table" ? table.align : null).toEqual(["left", "right"]);
  });
});

describe("mdBlocks on a cut answer", () => {
  const tail = (src: string, cut = true) => {
    const b = mdBlocks(src, cut)[0];
    return b?.t === "p" ? b.lines.at(-1) : undefined;
  };

  it("keeps a link the server cut short as text", () => {
    expect(tail("See https://github.com/acme/widgets/pull/8...")).toEqual([{ t: "text", s: "See ..." }]);
    expect(tail("See [the PR](https://github.com/acme/widgets/pu...")).toEqual([{ t: "text", s: "See the PR..." }]);
    expect(tail("See [https://github.com/acme/widgets/pull/81 here](https://github.com/acme/widgets/pu...")).toEqual([
      { t: "text", s: "See https://github.com/acme/widgets/pull/81 here..." },
    ]);
  });

  it("keeps a cut link in the last table cell as text", () => {
    const b = mdBlocks("| PR | link |\n| --- | --- |\n| one | https://github.com/acme/widgets/pull/8...", true)[0];
    expect(b?.t === "table" ? b.rows.at(-1)?.at(-1) : undefined).toEqual([{ t: "text", s: "..." }]);
  });

  it("links a whole URL and leaves an uncut answer alone", () => {
    expect(tail("Done. https://example.test/a and more...")?.[1]).toMatchObject({ t: "a", href: "https://example.test/a" });
    expect(tail("See https://github.com/acme/widgets/pull/8...", false)?.[1]).toMatchObject({ t: "a", href: "https://github.com/acme/widgets/pull/8" });
    expect(tail("[a](https://x.test/a) and [b](https://x.test/b)")?.filter((n) => n.t === "a")).toHaveLength(2);
  });
});

describe("mdBlocks tables", () => {
  it("leaves a table wider than the column cap as text", () => {
    const head = Array.from({ length: TABLE_MAX_COLS + 1 }, (_, i) => `c${i}`).join(" | ");
    const sep = Array.from({ length: TABLE_MAX_COLS + 1 }, () => "-").join(" | ");
    expect(mdBlocks([head, sep, "x"].join("\n")).map((b) => b.t)).not.toContain("table");
  });

  it("ends a table at a list item and keeps extra cells in the last column", () => {
    const blocks = mdBlocks("| a |\n| - |\n| 1 | 2 |\n- Do not run `deploy | sh` before taking a backup");
    expect(blocks.map((b) => b.t)).toEqual(["table", "ul"]);
    const table = blocks[0];
    expect(table && table.t === "table" ? table.rows.map((r) => r.map(mdPlain)) : null).toEqual([["1 | 2"]]);
  });

  it("stops a table at the row cap and keeps the rest as text", () => {
    const rows = Array.from({ length: TABLE_MAX_ROWS + 5 }, (_, i) => `| ${i} |`);
    const blocks = mdBlocks(["| n |", "| - |", ...rows].join("\n"));
    const table = blocks.find((b) => b.t === "table");
    expect(table && table.t === "table" ? table.rows.length : 0).toBe(TABLE_MAX_ROWS);
    expect(blocks[blocks.length - 1]?.t).toBe("p");
  });
});
