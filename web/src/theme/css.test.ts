import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";
import { themeProperties } from "./apply";
import { BUILTIN_IDS, builtinTheme } from "./builtins";
import { contrast, fromOklch, parseColor, toOklch } from "./color";
import { CONTRAST_PAIRS, contrastMisses } from "./gate";
import { cssVar, DERIVED, ROLES } from "./roles";

const SRC = join(__dirname, "..");
const read = (path: string) => readFileSync(join(SRC, path), "utf8");

function block(css: string, selector: string): Map<string, string> {
  const start = css.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`no block ${selector}`);
  const body = css.slice(start + selector.length + 2, css.indexOf("}", start));
  return new Map(
    body
      .split(";")
      .map((d) => d.trim())
      .filter((d) => d.startsWith("--theme-"))
      .map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()] as [string, string]),
  );
}

function cssFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return cssFiles(path);
    return name.endsWith(".css") ? [path] : [];
  });
}

describe("theme stylesheet", () => {
  const tokens = read("theme/tokens.css");

  it("holds today's exact dispatch values, the default look before any theme applies", () => {
    const d = builtinTheme("dispatch")!.theme;
    expect(block(tokens, ':root, :root[data-theme="dark"]')).toEqual(new Map(themeProperties(d.dark)));
    expect(block(tokens, ':root[data-theme="light"]')).toEqual(new Map(themeProperties(d.light)));
  });

  it("holds the workspace values under the workspace skin", () => {
    const d = builtinTheme("dispatch")!.theme;
    const w = builtinTheme("workspace")!.theme;
    for (const [mode, selector] of [
      ["dark", ':root[data-layout="workspace"]:not([data-theme="light"])'],
      ["light", ':root[data-layout="workspace"][data-theme="light"]'],
    ] as const) {
      const merged = new Map([...themeProperties(d[mode]), ...block(tokens, selector)]);
      expect(merged, mode).toEqual(new Map(themeProperties(w[mode])));
    }
  });

  it("defines today's variable names in one file from the roles", () => {
    const aliases = read("theme/aliases.css");
    for (const slot of [...ROLES, ...DERIVED]) expect(aliases, slot).toContain(`var(${cssVar(slot)})`);
    for (const file of cssFiles(SRC)) {
      const name = relative(SRC, file);
      if (name === "theme/tokens.css" || name === "theme/aliases.css") continue;
      expect(readFileSync(file, "utf8"), name).not.toContain("--theme-");
    }
  });

  it("brightens the light theme's marks and keeps each at 3:1 on every ground", () => {
    const lifts = [...read("theme/aliases.css").matchAll(/--(\w+)-mark: oklch\(from var\(--[\w-]+\) max\(l, min\(l \+ min\(c \* ([\d.]+), ([\d.]+)\), ([\d.]+)\)\) calc\(c \* ([\d.]+)\) h\);/g)];
    const slots = { need: "interrupt-text", fail: "blocker-text", done: "done-text", run: "active-text", pause: "paused-text" } as const;
    expect(lifts.map((m) => m[1])).toEqual(Object.keys(slots));
    for (const id of BUILTIN_IDS) {
      const roles = builtinTheme(id)!.theme.light;
      for (const [, name, gain, most, top, chroma] of lifts) {
        const c = toOklch(parseColor(roles[slots[name as keyof typeof slots]])!);
        const l = Math.max(c.l, Math.min(c.l + Math.min(c.c * +gain!, +most!), +top!));
        const mark = fromOklch({ ...c, l, c: c.c * +chroma! });
        for (const bg of ["canvas", "surface", "surface-raised"] as const) {
          expect(contrast(mark, parseColor(roles[bg])!), `${id} ${name} on ${bg}`).toBeGreaterThanOrEqual(3);
        }
      }
    }
  });

  it("paints the issues watch chip with a pair the gate checks, over an opaque surface", () => {
    const rule = read("panes/issues.css").match(/^\.ix-watch \{([^}]*)\}/m)?.[1] ?? "";
    expect(rule).toContain("color: var(--blue-text)");
    expect(rule).toContain("background: linear-gradient(var(--blue-bg), var(--blue-bg)), var(--surface)");
    const aliases = read("theme/aliases.css");
    for (const [alias, slot] of [["--blue-text", "active-text"], ["--blue-bg", "active-surface"], ["--surface", "surface"]] as const) {
      expect(aliases).toContain(`${alias}: var(${cssVar(slot)});`);
    }
    const pair = CONTRAST_PAIRS.find((p) => p.fg === "active-text" && p.bg === "active-surface");
    expect(pair?.under).toContain("surface");
    const misses = BUILTIN_IDS.flatMap((id) =>
      (["dark", "light"] as const).flatMap((mode) =>
        contrastMisses(builtinTheme(id)!.theme[mode])
          .filter((m) => m.pair === "active-text on active-surface")
          .map((m) => `${id} ${mode} ${m.ratio}`),
      ),
    );
    expect(misses).toEqual([]);
  });

  it("keeps literal colors out of component styles, except the scrims behind dialogs", () => {
    const scrims = new Set(["rgb(6 9 14 / 0.55)", "rgb(6 9 14 / 0.5)", "rgb(15 23 42 / 0.28)", "rgb(0 0 0 / 0.5)"]);
    const found: string[] = [];
    for (const file of cssFiles(SRC)) {
      const name = relative(SRC, file);
      if (name === "theme/tokens.css") continue;
      for (const m of readFileSync(file, "utf8").matchAll(/#[0-9a-fA-F]{3,8}\b|rgba?\([^)]*\)|\b(?:white|black)\b(?![-\w])/g)) {
        if (!scrims.has(m[0])) found.push(`${name}: ${m[0]}`);
      }
    }
    expect(found).toEqual([]);
  });
});
