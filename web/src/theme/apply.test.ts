import { afterEach, describe, expect, it } from "vitest";
import { applyTheme, clearTheme, THEME_PROPERTIES } from "./apply";
import { builtinTheme } from "./builtins";

describe("applying a theme", () => {
  afterEach(() => {
    clearTheme(document.documentElement);
    document.head.innerHTML = "";
  });

  it("sets every role on the root through the CSSOM, for the mode in use", () => {
    const meta = document.createElement("meta");
    meta.name = "theme-color";
    document.head.append(meta);
    const harbor = builtinTheme("harbor")!.theme;
    const root = document.documentElement;
    applyTheme(root, harbor, true);
    for (const name of THEME_PROPERTIES) expect(root.style.getPropertyValue(name), name).not.toBe("");
    expect(root.style.getPropertyValue("--theme-canvas")).toBe(harbor.dark.canvas);
    expect(root.style.getPropertyValue("--theme-header-veil")).toBe(harbor.dark["header-veil"]);
    expect(meta.content).toBe(harbor.dark.header);
    expect(root.getAttribute("style")).not.toContain("url(");

    expect(root.style.getPropertyValue("color-scheme")).toBe("dark");

    applyTheme(root, harbor, false);
    expect(root.style.getPropertyValue("--theme-canvas")).toBe(harbor.light.canvas);
    expect(root.style.getPropertyValue("color-scheme")).toBe("light");
  });

  it("clears back to the stylesheet's values, theme-color included", () => {
    const meta = document.createElement("meta");
    meta.name = "theme-color";
    document.head.append(meta);
    const sheet = document.createElement("style");
    sheet.textContent = ":root { --theme-header: #131c2b; }";
    document.head.append(sheet);
    const root = document.documentElement;
    applyTheme(root, builtinTheme("linen")!.theme, true);
    expect(meta.content).not.toBe("#131c2b");
    clearTheme(root);
    for (const name of THEME_PROPERTIES) expect(root.style.getPropertyValue(name), name).toBe("");
    expect(root.style.getPropertyValue("color-scheme")).toBe("");
    expect(meta.content).toBe("#131c2b");
  });
});
