import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { applyPrefs, loadPrefs, PREF_KEYS, resolveDark, savePrefs, serverSkin, themeColor, withPatch, type PrefStorage } from "./prefs";

function memory(seed: Record<string, string> = {}): PrefStorage & { data: Record<string, string> } {
  const data = { ...seed };
  return { data, getItem: (k) => data[k] ?? null, setItem: (k, v) => void (data[k] = v), removeItem: (k) => void delete data[k] };
}

describe("prefs", () => {
  it("defaults to the dark Dispatch skin at comfortable density, icons without text labels", () => {
    expect(loadPrefs(memory())).toEqual({ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false });
  });

  it("reads the keys the live board writes", () => {
    const storage = memory({ [PREF_KEYS.theme]: "light", [PREF_KEYS.density]: "compact", [PREF_KEYS.skin]: "workspace", [PREF_KEYS.labels]: "on" });
    expect(loadPrefs(storage)).toEqual({ theme: "light", density: "compact", skin: "workspace", layout: "workspace", labels: true });
  });

  it("stores text labels on and off, and reads them back", () => {
    const storage = memory();
    savePrefs(storage, { labels: true });
    expect(storage.data).toEqual({ [PREF_KEYS.labels]: "on" });
    expect(loadPrefs(storage).labels).toBe(true);
    savePrefs(storage, { labels: false });
    expect(storage.data).toEqual({ [PREF_KEYS.labels]: "off" });
    expect(loadPrefs(storage).labels).toBe(false);
  });

  it("survives storage that throws", () => {
    const broken: PrefStorage = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
      removeItem: () => {
        throw new Error("denied");
      },
    };
    expect(loadPrefs(broken).theme).toBe("dark");
    expect(() => savePrefs(broken, loadPrefs(null))).not.toThrow();
    expect(() => savePrefs(broken, { layout: null })).not.toThrow();
  });

  it("follows the system only when asked to", () => {
    expect(resolveDark("system", false)).toBe(false);
    expect(resolveDark("system", true)).toBe(true);
    expect(resolveDark("dark", false)).toBe(true);
    expect(resolveDark("light", true)).toBe(false);
  });

  it("sets the theme, skin, density and labels attributes the tokens key on", () => {
    const root = document.createElement("html");
    applyPrefs(root, { theme: "light", density: "compact", skin: "workspace", layout: "workspace", labels: true }, true);
    expect(root.dataset).toMatchObject({ theme: "light", layout: "workspace", density: "compact", labels: "on" });
    applyPrefs(root, { theme: "system", density: "comfortable", skin: "dispatch", layout: null, labels: false }, true);
    expect(root.dataset.theme).toBe("dark");
    expect(root.dataset.layout).toBe("dispatch");
    expect(root.hasAttribute("data-density")).toBe(false);
    expect(root.hasAttribute("data-labels")).toBe(false);
  });

  it("takes the server's layout when none is stored, and writes only what changed", () => {
    const storage = memory();
    expect(loadPrefs(storage, "workspace").skin).toBe("workspace");
    expect(loadPrefs(memory({ [PREF_KEYS.skin]: "dispatch" }), "workspace").skin).toBe("dispatch");
    savePrefs(storage, { theme: "light" });
    expect(storage.data).toEqual({ [PREF_KEYS.theme]: "light" });
  });

  it("keeps a stored layout as this browser's pick, and clearing it drops the key", () => {
    const storage = memory({ [PREF_KEYS.skin]: "dispatch" });
    expect(loadPrefs(storage, "workspace")).toMatchObject({ skin: "dispatch", layout: "dispatch" });
    expect(loadPrefs(memory({ [PREF_KEYS.skin]: "bogus" }), "workspace")).toMatchObject({ skin: "workspace", layout: null });
    savePrefs(storage, { layout: "workspace" });
    expect(storage.data).toEqual({ [PREF_KEYS.skin]: "workspace" });
    savePrefs(storage, { layout: null });
    expect(storage.data).toEqual({});
    expect(loadPrefs(storage, "workspace")).toMatchObject({ skin: "workspace", layout: null });
  });

  it("derives the shown layout from the pick, falling back to the server's", () => {
    const start = loadPrefs(memory(), "workspace");
    const picked = withPatch(start, { layout: "dispatch" }, "workspace");
    expect(picked).toMatchObject({ skin: "dispatch", layout: "dispatch" });
    expect(withPatch(picked, { layout: null }, "workspace")).toMatchObject({ skin: "workspace", layout: null });
    expect(withPatch(picked, { density: "compact" }, "workspace")).toMatchObject({ skin: "dispatch", layout: "dispatch", density: "compact" });
  });

  it("reads the server's layout from the page", () => {
    const doc = document.implementation.createHTMLDocument();
    expect(serverSkin(doc)).toBe("dispatch");
    doc.head.innerHTML = '<meta name="inspan-layout" content="workspace">';
    expect(serverSkin(doc)).toBe("workspace");
    doc.head.innerHTML = '<meta name="inspan-layout" content="{{LAYOUT}}">';
    expect(serverSkin(doc)).toBe("dispatch");
  });

  it("sets the browser theme color for the theme and skin", () => {
    const doc = document.implementation.createHTMLDocument();
    doc.head.innerHTML = '<meta name="theme-color" content="#000000">';
    applyPrefs(doc.documentElement, { theme: "light", density: "comfortable", skin: "workspace", layout: "workspace", labels: false }, true);
    expect(doc.querySelector('meta[name="theme-color"]')?.getAttribute("content")).toBe("#ffffff");
    expect(themeColor(true, "dispatch")).toBe("#131c2b");
    expect(themeColor(false, "dispatch")).toBe("#182232");
    expect(themeColor(true, "workspace")).toBe("#0d1117");
  });
});

describe("the boot script", () => {
  const boot = readFileSync(`${process.cwd()}/src/theme/boot.js`, "utf8");
  const run = (stored: Record<string, string>, layout: string) => {
    localStorage.clear();
    for (const [k, v] of Object.entries(stored)) localStorage.setItem(k, v);
    const root = document.documentElement;
    for (const a of ["data-theme", "data-layout", "data-density", "data-labels"]) root.removeAttribute(a);
    document.head.innerHTML = `<meta name="theme-color" content="#000000"><meta name="inspan-layout" content="${layout}">`;
    new Function(boot)();
    const color = document.querySelector('meta[name="theme-color"]')?.getAttribute("content");
    return { theme: root.dataset.theme, layout: root.dataset.layout, density: root.dataset.density, labels: root.dataset.labels, color };
  };

  it("paints the stored prefs before the app loads, as loadPrefs and applyPrefs would", () => {
    expect(run({ [PREF_KEYS.theme]: "light", [PREF_KEYS.density]: "compact", [PREF_KEYS.skin]: "workspace", [PREF_KEYS.labels]: "on" }, "dispatch")).toMatchObject({
      theme: "light",
      layout: "workspace",
      density: "compact",
      labels: "on",
      color: "#ffffff",
    });
    expect(run({}, "workspace")).toMatchObject({ theme: "dark", layout: "workspace", color: "#0d1117" });
    const plain = run({}, "{{LAYOUT}}");
    expect(plain).toMatchObject({ theme: "dark", layout: "dispatch", color: "#131c2b" });
    expect(plain.density).toBeUndefined();
    expect(plain.labels).toBeUndefined();
    expect(run({ [PREF_KEYS.labels]: "off" }, "dispatch").labels).toBeUndefined();
  });
});
