import { describe, expect, it } from "vitest";
import cuts from "../api/fixtures/markdown-cuts.json";
import { CORPUS } from "../test/corpus";
import { type Inline, mdLine, plain } from "./markdown";
import { safeUrl } from "./needs";

const RAW = [/\]\(/, /\[\[/, /\*\*/, /`/, /(?<!\w)__(?!\w)/];
const words = (s: string) => s.replace(/https?:\/\//g, "").replace(/[^\p{L}\p{N}]+/gu, "");
const links = (line: Inline[]): string[] => line.flatMap((n) => (n.t === "a" ? [n.href, ...links(n.kids)] : "kids" in n ? links(n.kids) : []));

describe.each(CORPUS)("a server cut of $name", ({ name, source, links: whole }) => {
  const outs = (cuts as Record<string, (number | string)[]>)[name] ?? [];
  const all = outs.map((o) => (typeof o === "number" ? `${source.slice(0, o)}...` : o));

  it("covers every length and stays within it", () => {
    expect(all).toHaveLength([...source].length - 1);
    all.forEach((text, i) => expect([...text].length, text).toBeLessThanOrEqual(i + 4));
  });

  it("reads as the start of the text, with no broken link or stray mark", () => {
    const shown = plain(source);
    for (const text of new Set(all)) {
      const got = plain(text);
      expect(words(shown).startsWith(words(got)), `${text} reads ${got}`).toBe(true);
      for (const mark of RAW) if (!mark.test(shown)) expect(got, text).not.toMatch(mark);
      for (const href of links(mdLine(text)).filter(safeUrl)) expect(whole, text).toContain(href);
    }
  });
});
