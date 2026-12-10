import { parseColor, toHex } from "../color";
import type { Appearance } from "../generate";
import { isRole, type Role } from "../roles";
import type { Problem } from "../schema";
import { readColor, sourceColor } from "./colors";
import { isObject, modeDraft, setRole, veilOver, type Mapped, type ModeDraft } from "./draft";

export const T3_KEYS: ReadonlySet<string> = new Set([
  "version", "id", "name", "appearance", "canvas", "accent", "colors", "variants", "syntax", "css", "collection", "managed", "background",
]);

const T3_ONLY_KEYS = ["id", "syntax", "css", "collection", "managed", "background"];

const T3_ROLES: ReadonlySet<string> = new Set([
  "canvas", "chrome", "toolbar", "toolbarForeground", "toolbarBorder", "toolbarControl", "toolbarControlForeground", "toolbarControlHover",
  "surface", "surfaceRaised", "surfaceOverlay", "text", "textMuted", "border", "input", "focus", "accent", "accentForeground",
  "secondary", "secondaryForeground", "muted", "mutedForeground", "placeholder", "secondaryLabel", "iconMuted",
  "error", "errorForeground", "errorSurface", "warning", "warningForeground", "warningSurface", "update", "updateForeground", "updateSurface",
  "accentSurface", "accentSurfaceForeground", "messageSurface", "messageForeground", "messageAction", "messageActionForeground", "messageActionHover",
  "codeBackground", "codeForeground", "searchMatchBackground", "searchMatchForeground", "searchMatchActiveBackground", "searchMatchActiveForeground",
  "sidebar", "sidebarForeground", "sidebarMutedForeground", "sidebarControlSurface", "sidebarRowHover", "sidebarRowActive", "sidebarRowSelected", "sidebarBorder",
  "terminalBackground", "terminalForeground", "terminalCursor", "terminalSelection", "terminalScrollbar", "terminalScrollbarHover",
]);

const T3_DEFAULT_SEEDS: Record<Appearance, { canvas: string; accent: string }> = {
  light: { canvas: "oklch(0.982446 0.010114 325.653)", accent: "oklch(0.591646 0.217985 0.584)" },
  dark: { canvas: "oklch(0.22813 0.020366 307.469)", accent: "oklch(0.460685 0.185347 4.099)" },
};

const ROLE_MAP: ReadonlyArray<readonly [t3: string, board: Role]> = [
  ["toolbar", "header"],
  ["toolbarForeground", "header-text"],
  ["toolbarBorder", "header-border"],
  ["toolbarControlHover", "header-hover"],
  ["surface", "surface"],
  ["surfaceRaised", "surface-raised"],
  ["text", "text"],
  ["textMuted", "text-2"],
  ["mutedForeground", "text-3"],
  ["border", "border"],
  ["codeBackground", "code"],
  ["codeForeground", "code-text"],
  ["error", "blocker-fill"],
  ["errorForeground", "blocker-text"],
  ["errorSurface", "blocker-surface"],
  ["warning", "interrupt-fill"],
  ["warningForeground", "interrupt-text"],
  ["warningSurface", "interrupt-surface"],
  ["accentSurface", "active-surface"],
];

const isOklch = (v: unknown) => typeof v === "string" && /^\s*oklch\(/i.test(v);

export function looksLikeT3(raw: Record<string, unknown>): boolean {
  if (!Object.keys(raw).every((k) => T3_KEYS.has(k))) return false;
  if (T3_ONLY_KEYS.some((k) => k in raw) || raw.version === undefined || isOklch(raw.canvas) || isOklch(raw.accent)) return true;
  if (isObject(raw.colors) && (raw.canvas === undefined || raw.accent === undefined)) return true;
  const variants = isObject(raw.variants) ? Object.values(raw.variants).filter(isObject) : [];
  if (variants.some((v) => Object.keys(v).some((k) => k !== "canvas" && k !== "accent" && k !== "colors" && T3_ROLES.has(k)))) return true;
  const maps = [raw.colors, ...variants].filter(isObject);
  return maps.some((map) => Object.entries(map).some(([k, v]) => (T3_ROLES.has(k) && !isRole(k)) || isOklch(v)));
}

const CSS_COLOR = /^(?:[a-z]+|[a-z-]+\([^()]{1,60}\))$/i;

const READ_KEYS: ReadonlySet<string> = new Set(["canvas", "accent", "focus", "chrome", ...ROLE_MAP.map(([key]) => key)]);

function checkMap(map: Record<string, unknown>, prefix: string, problems: Problem[]): void {
  for (const [key, value] of Object.entries(map)) {
    const path = `${prefix}${key}`;
    if (!T3_ROLES.has(key)) problems.push({ path, message: "is not a T3 Code theme role" });
    else if (typeof value !== "string" || !(sourceColor(value) || CSS_COLOR.test(value.trim()))) problems.push({ path, message: "must be a color" });
    else if (READ_KEYS.has(key) && !sourceColor(value)) problems.push({ path, message: "must be a hex, rgb(), hsl() or oklch() color" });
  }
}

function readMode(colors: Record<string, unknown>, prefix: string, problems: Problem[], notes: string[], ground: string): ModeDraft {
  const mode = modeDraft();
  const has = (k: string) => Object.hasOwn(colors, k) && colors[k] !== undefined;
  const under = parseColor(ground);
  for (const [key, role] of ROLE_MAP) {
    const source = has(key) ? key : key === "toolbar" && has("chrome") ? "chrome" : null;
    if (!source) continue;
    const path = `${prefix}${source}`;
    const layered = role === "header-hover" ? sourceColor(colors[source]) : null;
    const hex = layered && layered.a < 1 ? toHex(layered) : readColor(colors[source], path, problems, under);
    if (hex) setRole(mode, role, hex, path, notes);
  }
  if (mode.colors.header && !mode.colors["header-hover"]) {
    mode.colors["header-hover"] = veilOver(mode.colors.header);
    mode.origin["header-hover"] = mode.origin.header;
  }
  return mode;
}

function seed(
  keys: ReadonlyArray<readonly [value: unknown, path: string]>,
  fallback: string,
  problems: Problem[],
  ground: ReturnType<typeof parseColor>,
): { hex?: string; path?: string } {
  const found = keys.find(([value]) => value !== undefined);
  if (!found) return { hex: readColor(fallback, "", problems, ground) };
  return { hex: readColor(found[0], found[1], problems, ground), path: found[1] };
}

export function mapT3(raw: Record<string, unknown>): Mapped {
  const problems: Problem[] = [];
  const notes: string[] = [];
  for (const key of Object.keys(raw)) if (!T3_KEYS.has(key)) problems.push({ path: key, message: "is not a T3 Code theme field" });
  if (raw.version !== undefined && raw.version !== 1) problems.push({ path: "version", message: "must be 1" });
  const declared = raw.appearance;
  if (declared !== "light" && declared !== "dark") problems.push({ path: "appearance", message: 'must be "light" or "dark"' });
  const seeded = raw.canvas !== undefined && raw.accent !== undefined;
  if (raw.colors !== undefined && !isObject(raw.colors)) problems.push({ path: "colors", message: "must be an object of role colors" });
  else if (isObject(raw.colors)) checkMap(raw.colors, "colors.", problems);
  if (!seeded && !(isObject(raw.colors) && Object.keys(raw.colors).length > 0)) {
    problems.push({ path: "colors", message: "needs at least one color role, or both canvas and accent" });
  }
  if (problems.length > 0 || (declared !== "light" && declared !== "dark")) return { ok: false, problems };
  const colors = (isObject(raw.colors) ? raw.colors : {}) as Record<string, unknown>;
  const defaults = T3_DEFAULT_SEEDS[declared];

  const canvas = seed([[colors.canvas, "colors.canvas"], ...(seeded ? [[raw.canvas, "canvas"] as const] : [])], defaults.canvas, problems, null);
  if (!canvas.hex) return { ok: false, problems };
  const ground = parseColor(canvas.hex);
  const accent = seed(
    [[colors.accent, "colors.accent"], [colors.focus, "colors.focus"], ...(seeded ? [[raw.accent, "accent"] as const] : [])],
    defaults.accent,
    problems,
    ground,
  );
  const top = readMode(colors, "colors.", problems, notes, canvas.hex);
  const primary = { ...top, canvas: canvas.hex, accent: accent.hex ?? defaults.accent };
  if (canvas.path) primary.origin.canvas = canvas.path;
  if (!canvas.path) notes.push(`no canvas; T3 Code's default ${declared} canvas seeds the theme`);

  let second: ModeDraft | undefined;
  if (raw.variants !== undefined) {
    if (!isObject(raw.variants)) return { ok: false, problems: [{ path: "variants", message: "must be an object" }] };
    for (const [key, block] of Object.entries(raw.variants)) {
      if (key !== "light" && key !== "dark") {
        problems.push({ path: `variants.${key}`, message: 'must be named "light" or "dark"' });
        continue;
      }
      if (key === declared) {
        problems.push({ path: `variants.${key}`, message: "repeats the theme's own appearance" });
        continue;
      }
      if (!isObject(block)) {
        problems.push({ path: `variants.${key}`, message: "must be an object of role colors" });
        continue;
      }
      const prefix = `variants.${key}.`;
      checkMap(block, prefix, problems);
      const vCanvas = seed([[block.canvas, `${prefix}canvas`]], T3_DEFAULT_SEEDS[key].canvas, problems, null);
      if (!vCanvas.hex) continue;
      const vAccent = seed([[block.accent, `${prefix}accent`], [block.focus, `${prefix}focus`]], T3_DEFAULT_SEEDS[key].accent, problems, parseColor(vCanvas.hex));
      second = readMode(block, prefix, problems, notes, vCanvas.hex);
      second.canvas = vCanvas.hex;
      if (vCanvas.path) second.origin.canvas = vCanvas.path;
      if (vAccent.hex) second.accent = vAccent.hex;
    }
  }
  if (problems.length > 0) return { ok: false, problems };
  for (const key of ["css", "background", "syntax"]) if (raw[key] !== undefined) notes.push(`${key} is dropped; a board theme sets colors only`);

  return {
    ok: true,
    draft: { format: "t3-code", kind: "t3-code", name: typeof raw.name === "string" ? raw.name : "", primary, ...(second ? { second } : {}), notes },
  };
}
