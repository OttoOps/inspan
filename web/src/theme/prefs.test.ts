import { describe, expect, it } from "vitest";
import { applyPrefs, loadPrefs, PREF_KEYS, resolveDark, savePrefs, type PrefStorage } from "./prefs";

function memory(seed: Record<string, string> = {}): PrefStorage & { data: Record<string, string> } {
  const data = { ...seed };
  return { data, getItem: (k) => data[k] ?? null, setItem: (k, v) => void (data[k] = v) };
}

describe("prefs", () => {
  it("defaults to the dark Dispatch skin at comfortable density", () => {
    expect(loadPrefs(memory())).toEqual({ theme: "dark", density: "comfortable", skin: "dispatch" });
  });

  it("reads the keys the live board writes", () => {
    const storage = memory({ [PREF_KEYS.theme]: "light", [PREF_KEYS.density]: "compact", [PREF_KEYS.skin]: "workspace" });
    expect(loadPrefs(storage)).toEqual({ theme: "light", density: "compact", skin: "workspace" });
  });

  it("survives storage that throws", () => {
    const broken: PrefStorage = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
    };
    expect(loadPrefs(broken).theme).toBe("dark");
    expect(() => savePrefs(broken, loadPrefs(null))).not.toThrow();
  });

  it("follows the system only when asked to", () => {
    expect(resolveDark("system", false)).toBe(false);
    expect(resolveDark("system", true)).toBe(true);
    expect(resolveDark("dark", false)).toBe(true);
    expect(resolveDark("light", true)).toBe(false);
  });

  it("sets the theme, skin and density attributes the tokens key on", () => {
    const root = document.createElement("html");
    applyPrefs(root, { theme: "light", density: "compact", skin: "workspace" }, true);
    expect(root.dataset).toMatchObject({ theme: "light", layout: "workspace", density: "compact" });
    applyPrefs(root, { theme: "system", density: "comfortable", skin: "dispatch" }, true);
    expect(root.dataset.theme).toBe("dark");
    expect(root.dataset.layout).toBe("dispatch");
    expect(root.hasAttribute("data-density")).toBe(false);
  });
});
