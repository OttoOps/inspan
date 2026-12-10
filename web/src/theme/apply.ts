import type { ResolvedTheme } from "./resolve";
import { cssVar, DERIVED, ROLES, type ResolvedPalette } from "./roles";

export const THEME_PROPERTIES: readonly string[] = [...ROLES, ...DERIVED].map(cssVar);

export function themeProperties(palette: ResolvedPalette): [string, string][] {
  return [...ROLES, ...DERIVED].map((slot) => [cssVar(slot), palette[slot]]);
}

export function applyTheme(root: HTMLElement, theme: ResolvedTheme, dark: boolean): void {
  const palette = theme[dark ? "dark" : "light"];
  for (const [name, value] of themeProperties(palette)) root.style.setProperty(name, value);
  root.style.setProperty("color-scheme", dark ? "dark" : "light");
  root.ownerDocument.querySelector('meta[name="theme-color"]')?.setAttribute("content", palette.header);
}

export function syncThemeColor(root: HTMLElement): void {
  const header = root.ownerDocument.defaultView?.getComputedStyle(root).getPropertyValue(cssVar("header")).trim();
  if (header) root.ownerDocument.querySelector('meta[name="theme-color"]')?.setAttribute("content", header);
}

export function clearTheme(root: HTMLElement): void {
  for (const name of THEME_PROPERTIES) root.style.removeProperty(name);
  root.style.removeProperty("color-scheme");
  syncThemeColor(root);
}

export function themeCss(light: ResolvedPalette, dark: ResolvedPalette): string {
  return ([["dark", dark], ["light", light]] as const)
    .map(([mode, palette]) => `html:root[data-layout][data-theme="${mode}"] {\n${themeProperties(palette).map(([name, value]) => `  ${name}: ${value};\n`).join("")}}\n`)
    .join("");
}
