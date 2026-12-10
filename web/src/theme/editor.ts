import { parseColor, toHex } from "./color";
import type { Appearance } from "./generate";
import { freeId } from "./import";
import type { ThemeEntry } from "./picker";
import { refusals, resolveTheme, type Refusal, type ResolvedTheme } from "./resolve";
import { FAMILIES, FAMILY_PARTS, ROLE_GROUPS, type Role } from "./roles";
import { NAME_MAX, THEME_VERSION, validateThemeFile, type Problem, type RoleColors, type ThemeFile, type ThemeVariant } from "./schema";

export type Seed = "canvas" | "accent";

export interface EditTarget {
  id: string | null;
  version: string | null;
  baseName: string;
  file: ThemeFile;
  seeded: boolean;
}

export const otherMode = (mode: Appearance): Appearance => (mode === "light" ? "dark" : "light");

function cut(name: string, max: number): string {
  return [...name].slice(0, max).join("").trimEnd();
}

export function copyName(name: string): string {
  const tail = " copy";
  return `${cut(name, NAME_MAX - tail.length)}${tail}`;
}

export function seedFile(name: string, theme: ResolvedTheme, mode: Appearance): ThemeFile {
  const second = otherMode(mode);
  const accent = theme[mode]["active-fill"];
  const otherAccent = theme[second]["active-fill"];
  const variant: ThemeVariant = { canvas: theme[second].canvas, ...(otherAccent !== accent ? { accent: otherAccent } : {}) };
  return { version: THEME_VERSION, name, appearance: mode, canvas: theme[mode].canvas, accent, variants: { [second]: variant } };
}

export function editTarget(entry: ThemeEntry, mode: Appearance): EditTarget {
  if (entry.group === "library" && entry.id && entry.file) {
    return { id: entry.id, version: entry.version ?? null, baseName: entry.name, file: entry.file, seeded: false };
  }
  const name = copyName(entry.baseName);
  const file: ThemeFile = entry.file
    ? { ...structuredClone(entry.file), name, source: { kind: "custom" } }
    : { ...seedFile(name, entry.theme, mode), source: { kind: "custom" } };
  return { id: null, version: null, baseName: entry.baseName, file, seeded: !entry.file };
}

export interface ModeValues {
  canvas?: string;
  accent?: string;
  colors: RoleColors;
}

export function modeValues(file: ThemeFile, mode: Appearance): ModeValues {
  if (mode === file.appearance) return { canvas: file.canvas, accent: file.accent, colors: file.colors ?? {} };
  const v = file.variants?.[mode];
  return { ...(v?.canvas ? { canvas: v.canvas } : {}), ...(v?.accent ? { accent: v.accent } : {}), colors: v?.colors ?? {} };
}

function withVariant(file: ThemeFile, mode: Appearance, change: (v: ThemeVariant) => ThemeVariant): ThemeFile {
  const next = change({ ...(file.variants?.[mode] ?? {}) });
  const variants = { ...(file.variants ?? {}) };
  const empty = !next.canvas && !next.accent && Object.keys(next.colors ?? {}).length === 0;
  if (empty) delete variants[mode];
  else variants[mode] = next;
  const { variants: _, ...rest } = file;
  return Object.keys(variants).length > 0 ? { ...rest, variants } : rest;
}

export function setSeed(file: ThemeFile, mode: Appearance, seed: Seed, value: string | null): ThemeFile {
  if (mode === file.appearance) return value === null ? file : { ...file, [seed]: value };
  return withVariant(file, mode, (v) => {
    const { [seed]: _, ...rest } = v;
    return value === null ? rest : { ...rest, [seed]: value };
  });
}

function setColor(colors: RoleColors | undefined, role: Role, value: string | null): RoleColors | undefined {
  const next: RoleColors = { ...(colors ?? {}) };
  if (value === null) delete next[role];
  else next[role] = value;
  return Object.keys(next).length > 0 ? next : undefined;
}

export function setOverride(file: ThemeFile, mode: Appearance, role: Role, value: string | null): ThemeFile {
  if (mode === file.appearance) {
    const colors = setColor(file.colors, role, value);
    const { colors: _, ...rest } = file;
    return colors ? { ...rest, colors } : rest;
  }
  return withVariant(file, mode, (v) => {
    const colors = setColor(v.colors, role, value);
    const { colors: _, ...rest } = v;
    return colors ? { ...rest, colors } : rest;
  });
}

export function rename(file: ThemeFile, name: string): ThemeFile {
  return { ...file, name };
}

export const OVERRIDE_GROUPS: readonly { label: string; roles: readonly Role[] }[] = [
  { label: "Ground", roles: ROLE_GROUPS.ground },
  { label: "Command bar", roles: ROLE_GROUPS.commandBar },
  { label: "Lines", roles: ROLE_GROUPS.lines },
  { label: "Ink", roles: ROLE_GROUPS.ink },
  { label: "Primary action", roles: ROLE_GROUPS.primaryAction },
  { label: "Chart series", roles: ROLE_GROUPS.chartSeries },
  { label: "Effects", roles: ROLE_GROUPS.effects },
  { label: "Brand", roles: ROLE_GROUPS.brand },
  ...FAMILIES.map((f) => ({ label: `${f[0]!.toUpperCase()}${f.slice(1)} signal`, roles: [...FAMILY_PARTS.map((p) => `${f}-${p}` as Role), ...(f === "blocker" ? (["blocker-mark"] as Role[]) : [])] })),
];

export interface DraftCheck {
  problems: Problem[];
  refusals: Refusal[];
  file: ThemeFile | null;
  theme: ResolvedTheme | null;
}

const PLACEHOLDER_NAME = "Draft";

export function checkDraft(file: ThemeFile): DraftCheck {
  const parsed = validateThemeFile(file);
  if (!parsed.ok) {
    const colors = parsed.problems.every((p) => p.path === "name") ? validateThemeFile({ ...file, name: PLACEHOLDER_NAME }) : null;
    const theme = colors?.ok ? resolveTheme(colors.value) : null;
    return { problems: parsed.problems, refusals: theme ? refusals(theme) : [], file: null, theme };
  }
  const theme = resolveTheme(parsed.value);
  return { problems: [], refusals: refusals(theme), file: parsed.value, theme };
}

export function fieldPath(file: ThemeFile, mode: Appearance, field: Seed | Role, kind: "seed" | "role"): string {
  const name = kind === "seed" ? field : `colors.${field}`;
  return mode === file.appearance ? name : `variants.${mode}.${name}`;
}

export function swatch(value: string): string {
  const c = parseColor(value);
  return c ? toHex({ ...c, a: 1 }) : "#000000";
}

export function newThemeId(name: string, builtinIds: readonly string[], taken: readonly string[]): string {
  return freeId(name, builtinIds, taken, "custom-theme");
}

export function exportText(file: ThemeFile): string {
  return `${JSON.stringify(file, null, 2)}\n`;
}

export function downloadFile(name: string, text: string, doc: Document = document): void {
  const url = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  const link = doc.createElement("a");
  link.href = url;
  link.download = name;
  link.hidden = true;
  doc.body.append(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
