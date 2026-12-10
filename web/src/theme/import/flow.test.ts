import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { ApiError } from "../../api/errors";
import type { OpenVsxInstall } from "../../api/generated/OpenVsxInstall";
import type { StoredTheme } from "../../api/generated/StoredTheme";
import { parseJsonc } from "./jsonc";
import { keepBoth, nextName, openVsxError, prepare, preparePalettes, rename, replaceInto, tooBig } from "./flow";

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
