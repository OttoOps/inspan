import { describe, expect, it } from "vitest";
import { toHex } from "../color";
import { sourceColor } from "./colors";
import { parseJsonc } from "./jsonc";
import { parseFlatYaml } from "./yaml";

describe("JSONC", () => {
  it("drops comments and trailing commas outside strings only", () => {
    const text = `{
      // line comment
      "a": "x // not a comment", /* block */
      "b": ["/* kept */", "\\"quoted\\",",],
      "c": { "d": 1, },
    }`;
    expect(parseJsonc(text)).toEqual({ ok: true, value: { a: "x // not a comment", b: ["/* kept */", '"quoted",'], c: { d: 1 } } });
  });

  it("refuses anything else JSON refuses", () => {
    expect(parseJsonc("{ a: 1 }").ok).toBe(false);
    expect(parseJsonc("{,}").ok).toBe(false);
    expect(parseJsonc("[,]").ok).toBe(false);
    expect(parseJsonc("[1,,]").ok).toBe(false);
    expect(parseJsonc("{ \"a\": 1 } /*").ok).toBe(false);
  });

  it("ends a line comment at a bare carriage return", () => {
    expect(parseJsonc('// note\r{ "a": 1 }')).toEqual({ ok: true, value: { a: 1 } });
  });
});

describe("flat YAML", () => {
  it("stops at a document end marker", () => {
    expect(parseFlatYaml("---\na: 1\n...\n")).toEqual({ ok: true, value: { a: "1" } });
    expect(parseFlatYaml("# provenance\n---\na: 1\n")).toEqual({ ok: true, value: { a: "1" } });
    expect(parseFlatYaml("a: 1\n---\nb: 2\n")).toEqual({ ok: false, message: "line 2 starts a second document" });
    expect(parseFlatYaml("a: 1\n... nonsense\n")).toEqual({ ok: false, message: "line 2 has text after a document marker" });
    expect(parseFlatYaml("a: 1\n...\n---\nb: 2\n")).toEqual({ ok: false, message: "line 3 follows the end of the document" });
    expect(parseFlatYaml("---#note\na: 1\n")).toEqual({ ok: false, message: "line 1 is not a \"key: value\" line" });
    expect(parseFlatYaml("--- # note\na: 1\n")).toEqual({ ok: true, value: { a: "1" } });
    expect(parseFlatYaml("---author: x\n")).toEqual({ ok: true, value: { "---author": "x" } });
  });

  it("decodes double-quoted escapes and refuses unknown ones", () => {
    expect(parseFlatYaml('scheme: "Caf\\u00e9 \\x41\\U0001F600 \\"q\\" \\\\ \\t"\n')).toEqual({ ok: true, value: { scheme: "Café A\u{1F600} \"q\" \\ \t" } });
    expect(parseFlatYaml('scheme: "Night\\q"\n')).toEqual({ ok: false, message: "line 1 has an unknown escape \\q" });
    expect(parseFlatYaml('scheme: "bad \\u00g9"\n')).toEqual({ ok: false, message: "line 1 has a bad \\u escape" });
    expect(parseFlatYaml('scheme: "half \\ud800"\n')).toEqual({ ok: false, message: "line 1 has a bad \\u escape" });
  });

  it("refuses siblings at different indents", () => {
    expect(parseFlatYaml("palette:\n  base00: a\n    base01: b\n")).toEqual({ ok: false, message: "line 3 is indented unlike the lines above it" });
  });

  it("reads top-level scalars and one nested map, with quotes and comments", () => {
    const text = '---\nscheme: "Name # with hash"\nauthor: \'It\'\'s me\' # trailing\nslug: plain value # comment\npalette:\n  base00: "#1e1e2e" # base\n  base01: 181825\ndescription: |\n  free text: ignored\n';
    expect(parseFlatYaml(text)).toEqual({
      ok: true,
      value: { scheme: "Name # with hash", author: "It's me", slug: "plain value", palette: { base00: "#1e1e2e", base01: "181825" } },
    });
  });

  it("names the line it cannot read", () => {
    expect(parseFlatYaml("a: 1\n\tb: 2")).toEqual({ ok: false, message: "line 2 indents with a tab" });
    expect(parseFlatYaml("a: 1\n- b")).toEqual({ ok: false, message: 'line 2 is not a "key: value" line' });
    expect(parseFlatYaml('a: "open')).toEqual({ ok: false, message: "line 1 has a quoted value that does not close" });
    expect(parseFlatYaml("  a: 1")).toEqual({ ok: false, message: "line 1 is indented under nothing" });
  });

  it("does not write through __proto__", () => {
    const r = parseFlatYaml("__proto__: x\npalette:\n  __proto__: y\n");
    expect(r.ok).toBe(true);
    expect(({} as Record<string, unknown>).x).toBeUndefined();
  });
});

describe("source colors", () => {
  it("reads hex, rgb() and oklch()", () => {
    expect(toHex(sourceColor("#FFF")!)).toBe("#ffffff");
    expect(toHex(sourceColor("rgb(255 0 0)")!)).toBe("#ff0000");
    expect(toHex(sourceColor("oklch(0.627955 0.257683 29.234)")!)).toBe("#ff0000");
    expect(toHex(sourceColor("oklch(62.7955% 0.257683 29.234deg / 50%)")!)).toBe("#ff000080");
    expect(toHex(sourceColor("hsl(0 100% 50%)")!)).toBe("#ff0000");
    expect(toHex(sourceColor("hsla(120, 100%, 25%, 0.5)")!)).toBe("#00800080");
  });

  it("refuses names, functions, URLs and oversized values", () => {
    for (const v of ["red", "var(--x)", "url(x)", "oklch(2 0 0)", "hsl(0 100%)", `#${"0".repeat(70)}`, 12, null]) {
      expect(sourceColor(v), String(v)).toBeNull();
    }
  });
});
