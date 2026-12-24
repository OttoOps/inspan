import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ApiError } from "../../api/errors";
import type { OpenVsxInstall } from "../../api/generated/OpenVsxInstall";
import type { StoredTheme } from "../../api/generated/StoredTheme";
import type { ThemeFile } from "../schema";
import { parseJsonc } from "./jsonc";
import { installSources, keepBoth, nextName, openVsxError, prepare, preparePalettes, rename, replaceInto, savedPalette, tooBig } from "./flow";

const TIMEOUT = 20_000;
const fixture = (name: string) => readFileSync(join(__dirname, "fixtures", name), "utf8");
const DRACULA = fixture("dracula.vscode.jsonc");

const stored = (id: string, name: string): StoredTheme => ({
  id,
  name,
  updatedAt: "2026-12-01T00:00:00Z",
  version: `${id}-v1`,
  file: { version: 1, name, appearance: "dark", canvas: "#101820", accent: "#4ea1e8" },
});

function ready(r: ReturnType<typeof prepare>) {
  if (!r.ok) throw new Error(JSON.stringify(r.problems));
  return r.candidate;
}

describe("prepare", () => {
  it(
    "maps a file into a candidate with both modes resolved and no clash",
    () => {
      const c = ready(prepare({ text: DRACULA, from: "dracula.json" }, []));
      expect(c).toMatchObject({ id: "dracula", format: "vscode", clash: null, file: { name: "Dracula" } });
      expect(c.theme.dark.canvas).toBe("#282a36");
      expect(c.theme.light.canvas).toMatch(/^#/);
    },
    TIMEOUT,
  );

  it("flags a theme with the same name in the library, whatever the case", () => {
    const mine = stored("dracula", "DRACULA");
    const c = ready(prepare({ text: DRACULA, from: "dracula.json" }, [mine]));
    expect(c.clash).toBe(mine);
    expect(c.id).toBe("dracula-2");
  });

  it("takes a free id when only the id is taken", () => {
    const c = ready(prepare({ text: DRACULA, from: "dracula.json" }, [stored("dracula", "Something else")]));
    expect(c.clash).toBeNull();
    expect(c.id).toBe("dracula-2");
  });

  it("refuses text that is no theme, naming the field", () => {
    const r = prepare({ text: '{"colors": {"editor.background": "not a color"}}', from: "x.json" }, []);
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.problems[0]?.path).toContain("editor.background");
  });
});

describe("rename, keep both and replace", () => {
  const mine = [stored("dracula", "Dracula"), stored("dracula-2", "Dracula 2")];

  it("names the next free copy", () => {
    expect(nextName("Dracula", mine)).toBe("Dracula 3");
    expect(nextName("x".repeat(48), [])).toBe(`${"x".repeat(46)} 2`);
    const emoji = "😀".repeat(24);
    const next = nextName(emoji, []);
    expect(next).toBe(`${"😀".repeat(23)} 2`);
    expect(next.length).toBeLessThanOrEqual(48);
  });

  it("keeps both under a new name and id", () => {
    const c = ready(keepBoth(ready(prepare({ text: DRACULA, from: "f" }, mine)), mine));
    expect(c).toMatchObject({ clash: null, file: { name: "Dracula 3" } });
    expect(mine.map((t) => t.id)).not.toContain(c.id);
  });

  it("replaces the clashing theme under its id", () => {
    const c = ready(replaceInto(ready(prepare({ text: DRACULA, from: "f" }, mine))));
    expect(c).toMatchObject({ id: "dracula", clash: null, file: { name: "Dracula" } });
  });

  it("drops the clash when the user renames it away", () => {
    const c = ready(rename(ready(prepare({ text: DRACULA, from: "f" }, mine)), "Count Dracula", mine));
    expect(c).toMatchObject({ clash: null, id: "count-dracula", file: { name: "Count Dracula" } });
  });
});

describe("Open VSX palettes", () => {
  const vscode = (text: string) => {
    const parsed = parseJsonc(text);
    if (!parsed.ok) throw new Error(parsed.message);
    return parsed.value as OpenVsxInstall["themes"][number]["theme"];
  };
  const install = (themes: OpenVsxInstall["themes"]): OpenVsxInstall => ({
    namespace: "acme",
    name: "night",
    version: "1.0.0",
    displayName: "Acme Night",
    license: "MIT",
    icon: null,
    themes,
  });

  it("maps each palette with its label as the name, without saving or reserving", () => {
    const theme = vscode(DRACULA);
    const out = preparePalettes(
      install([
        { label: "Night", uiTheme: "vs-dark", theme },
        { label: "Broken", uiTheme: "vs", theme: { colors: {} } },
      ]),
      [stored("night", "night")],
    );
    expect(out.map((p) => p.label)).toEqual(["Night", "Broken"]);
    const [a, b] = out.map((p) => p.prepared);
    expect(a?.ok && a.candidate.source.from).toBe("Acme Night on Open VSX");
    expect(a?.ok && a.candidate.clash?.id).toBe("night");
    expect(b?.ok).toBe(false);
  });

  it("stamps every palette with the extension, its version and the palette's own label", () => {
    const theme = vscode(DRACULA);
    const sources = installSources(
      install([
        { label: "Mocha", uiTheme: "vs-dark", theme },
        { label: "Mocha", uiTheme: "vs-dark", theme },
        { label: "  ", uiTheme: "vs-dark", theme: { ...theme, name: "Frappé\u200b" } },
        { label: "", uiTheme: "vs-dark", theme: { colors: theme.colors } },
        { label: "x".repeat(128), uiTheme: "vs-dark", theme },
      ]),
    );
    const packs = sources.map((s) => s.origin?.pack?.palette);
    expect(packs).toEqual(["Mocha", "Mocha 2", "Frappé", "Palette 4", "x".repeat(120)]);
    expect(sources.map((s) => s.name)).toEqual(packs);
    expect(sources[0]?.origin).toEqual({ kind: "openvsx", label: "Acme Night", pack: { extension: "acme.night", version: "1.0.0", palette: "Mocha" } });
    const out = preparePalettes(install([{ label: "Mocha", uiTheme: "vs-dark", theme }]), []);
    const file = out[0]?.prepared.ok ? out[0].prepared.candidate.file : null;
    expect(file?.source).toEqual({ kind: "openvsx", label: "Acme Night", pack: { extension: "acme.night", version: "1.0.0", palette: "Mocha" } });
    const kept = out[0]?.prepared.ok ? keepBoth(out[0].prepared.candidate, [stored("mocha", "Mocha")]) : null;
    expect(kept?.ok && kept.candidate.file.source?.pack?.palette).toBe("Mocha");
  });

  it("reads Markdown in an extension's names as plain text and keeps its pack identity", () => {
    const shown = { ...install(["**Mocha**", "Mocha"].map((label) => ({ label, uiTheme: "vs-dark", theme: vscode(DRACULA) }))), displayName: "[Acme](https://acme.example) `Night`" };
    const sources = installSources(shown);
    expect(sources.map((s) => s.from)).toEqual(["Acme Night on Open VSX", "Acme Night on Open VSX"]);
    expect(sources.map((s) => s.origin?.pack?.palette)).toEqual(["**Mocha**", "Mocha"]);
    expect(sources[0]?.origin?.label).toBe("Acme Night");
    expect(preparePalettes(shown, []).map((p) => p.label)).toEqual(["Mocha", "Mocha 2"]);
    const [long] = installSources(install([{ label: `[Mocha](https://acme.example/${"a".repeat(110)})`, uiTheme: "vs-dark", theme: vscode(DRACULA) }]));
    expect(long?.name).toBe("Mocha");
    const [empty] = installSources({ ...install([{ label: "[](javascript:alert(1))", uiTheme: "vs-dark", theme: { colors: vscode(DRACULA).colors } }]), displayName: "[](javascript:alert(1))" });
    expect(empty).toMatchObject({ name: "Palette 1", from: "acme.night on Open VSX" });
  });

  it("bounds the pack label when the extension has no display name", () => {
    const long = { ...install([{ label: "Mocha", uiTheme: "vs-dark", theme: vscode(DRACULA) }]), displayName: "\u00ad\u200b", name: "n".repeat(128) };
    const [source] = installSources(long);
    expect(source?.origin?.label).toBe(`acme.${"n".repeat(115)}`);
    const out = preparePalettes(long, []);
    expect(out[0]?.prepared.ok).toBe(true);
  });

  it("finds a saved palette by its pack identity from the same version, not by its name", () => {
    const pack = { extension: "acme.night", version: "1.0.0", palette: "Mocha" };
    const mine = (id: string, source: ThemeFile["source"]): StoredTheme => ({ ...stored(id, "Renamed"), file: { ...stored(id, "Renamed").file, ...(source ? { source } : {}) } });
    const library = [stored("mocha", "Mocha"), mine("old", { kind: "vscode", label: "Mocha" }), mine("renamed", { kind: "openvsx", pack: { ...pack, extension: "Acme.Night" } })];
    const from = (p: typeof pack) => ({ origin: { kind: "openvsx" as const, pack: p } });
    expect(savedPalette(library, from(pack))?.id).toBe("renamed");
    expect(savedPalette(library, from({ ...pack, palette: "Latte" }))).toBeNull();
    expect(savedPalette(library, from({ ...pack, version: "1.1.0" }))).toBeNull();
    expect(savedPalette(library.slice(0, 2), from(pack))).toBeNull();
    expect(savedPalette(library, {})).toBeNull();
  });
});

describe("messages", () => {
  it("refuses an oversized file before reading it", () => {
    expect(tooBig(256 * 1024)).toBeNull();
    expect(tooBig(256 * 1024 + 1)?.message).toBe("the file is larger than 256 KiB");
  });

  it("words each Open VSX refusal by its kind", () => {
    expect(openVsxError(new ApiError("http", "license GPL-3.0 is not allowed", 422), "install")).toBe("Refused: license GPL-3.0 is not allowed");
    expect(openVsxError(new ApiError("http", "slow", 504), "search")).toBe("Could not search Open VSX: Open VSX took too long to answer. Try again.");
    expect(openVsxError(new ApiError("http", "gone", 404), "install")).toContain("no such extension or version");
    expect(openVsxError(new ApiError("http", "bad zip", 502), "install")).toContain("an answer the board cannot use. bad zip");
    expect(openVsxError(new ApiError("network", "fetch failed"), "search")).toContain("the board did not answer");
  });
});
