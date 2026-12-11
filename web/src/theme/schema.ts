import { isColor, parseColor } from "./color";
import { isDarkCanvas, type Appearance } from "./generate";
import { OPAQUE_ROLES } from "./gate";
import { isRole, type Role } from "./roles";

export const THEME_VERSION = 1;
export const ID_PATTERN = /^[a-z0-9][a-z0-9-]{0,47}$/;
export const NAME_MAX = 48;
export const LABEL_MAX = 120;
const ILL_FORMED = "has a broken character (an unpaired surrogate)";
const LONE_SURROGATE = /\p{Cs}/u;
export const MODE_IDS = ["system", "light", "dark", "t3-code"] as const;
export const SOURCE_KINDS = ["custom", "board", "vscode", "openvsx", "base16", "base24", "t3-code", "ai"] as const;
export type SourceKind = (typeof SOURCE_KINDS)[number];
export const PACK_KIND = "openvsx";

export type RoleColors = Partial<Record<Role, string>>;

export interface ThemeVariant {
  canvas?: string;
  accent?: string;
  colors?: RoleColors;
}

export interface ThemePack {
  extension: string;
  version: string;
  palette: string;
}

export interface ThemeSource {
  kind: SourceKind;
  label?: string;
  pack?: ThemePack;
}

export interface ThemeFile {
  version: typeof THEME_VERSION;
  name: string;
  appearance: Appearance;
  canvas: string;
  accent: string;
  colors?: RoleColors;
  variants?: Partial<Record<Appearance, ThemeVariant>>;
  source?: ThemeSource;
}

export interface Problem {
  path: string;
  message: string;
}

const TOP_KEYS = new Set(["version", "name", "appearance", "canvas", "accent", "colors", "variants", "source"]);
const VARIANT_KEYS = new Set(["canvas", "accent", "colors"]);
const SOURCE_KEYS = new Set(["kind", "label", "pack"]);
const PACK_KEYS = new Set(["extension", "version", "palette"]);
const NAMESPACE = /^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/;
const EXTENSION_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/;
const VERSION = /^[0-9][A-Za-z0-9.+-]{0,63}$/;

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

export function validateThemeId(id: unknown, builtinIds: readonly string[]): Problem | null {
  if (typeof id !== "string" || !ID_PATTERN.test(id)) {
    return { path: "id", message: "id must match [a-z0-9][a-z0-9-]{0,47}" };
  }
  if ((MODE_IDS as readonly string[]).includes(id) || builtinIds.includes(id)) {
    return { path: "id", message: `id "${id}" is reserved` };
  }
  return null;
}

function unknownKeys(value: Record<string, unknown>, allowed: ReadonlySet<string>, path: string, problems: Problem[]): void {
  for (const key of Object.keys(value)) {
    if (!allowed.has(key)) problems.push({ path: path ? `${path}.${key}` : key, message: "is not a theme field; a theme sets colors only" });
  }
}

function colorField(value: unknown, path: string, problems: Problem[], opaque = false): string | undefined {
  if (!isColor(value)) {
    problems.push({ path, message: "must be a hex or rgb() color" });
    return undefined;
  }
  if (opaque && (parseColor(value)?.a ?? 0) < 1) {
    problems.push({ path, message: "must be opaque" });
    return undefined;
  }
  return value;
}

function colorsField(value: unknown, path: string, problems: Problem[]): RoleColors | undefined {
  if (value === undefined) return undefined;
  if (!isObject(value)) {
    problems.push({ path, message: "must be an object of role colors" });
    return undefined;
  }
  const out: RoleColors = {};
  for (const [role, color] of Object.entries(value)) {
    if (!isRole(role)) {
      problems.push({ path: `${path}.${role}`, message: "is not a theme role" });
      continue;
    }
    const checked = colorField(color, `${path}.${role}`, problems, (OPAQUE_ROLES as readonly string[]).includes(role));
    if (checked) out[role] = checked;
  }
  return out;
}

function variantField(value: unknown, path: string, problems: Problem[]): ThemeVariant | undefined {
  if (!isObject(value)) {
    problems.push({ path, message: "must be an object" });
    return undefined;
  }
  unknownKeys(value, VARIANT_KEYS, path, problems);
  const out: ThemeVariant = {};
  if (value.canvas !== undefined) out.canvas = colorField(value.canvas, `${path}.canvas`, problems, true);
  if (value.accent !== undefined) out.accent = colorField(value.accent, `${path}.accent`, problems);
  const colors = colorsField(value.colors, `${path}.colors`, problems);
  if (colors) out.colors = colors;
  return out;
}

export function isExtensionId(id: unknown): id is string {
  if (typeof id !== "string") return false;
  const dot = id.indexOf(".");
  if (dot < 0) return false;
  const name = id.slice(dot + 1);
  return NAMESPACE.test(id.slice(0, dot)) && EXTENSION_NAME.test(name) && !name.includes("..");
}

export function isExtensionVersion(version: unknown): version is string {
  return typeof version === "string" && VERSION.test(version) && !version.includes("..");
}

function packField(value: unknown, kind: unknown, problems: Problem[]): ThemePack | undefined {
  if (!isObject(value)) {
    problems.push({ path: "source.pack", message: "must be an object" });
    return undefined;
  }
  if (typeof kind === "string" && (SOURCE_KINDS as readonly string[]).includes(kind) && kind !== PACK_KIND) {
    problems.push({ path: "source.pack", message: `belongs only to a source of kind ${PACK_KIND}` });
  }
  unknownKeys(value, PACK_KEYS, "source.pack", problems);
  const { extension, version, palette } = value;
  if (!isExtensionId(extension)) problems.push({ path: "source.pack.extension", message: "must be an Open VSX extension id, namespace.name" });
  if (!isExtensionVersion(version)) problems.push({ path: "source.pack.version", message: "must be an Open VSX extension version" });
  const fits = typeof palette === "string" && palette.length >= 1 && palette.length <= LABEL_MAX;
  if (!fits) problems.push({ path: "source.pack.palette", message: `must be 1 to ${LABEL_MAX} characters` });
  else if (LONE_SURROGATE.test(palette)) problems.push({ path: "source.pack.palette", message: ILL_FORMED });
  if (!isExtensionId(extension) || !isExtensionVersion(version) || !fits) return undefined;
  return { extension, version, palette };
}

export type Validated<T> = { ok: true; value: T } | { ok: false; problems: Problem[] };

export function validateThemeFile(raw: unknown): Validated<ThemeFile> {
  const problems: Problem[] = [];
  if (!isObject(raw)) return { ok: false, problems: [{ path: "", message: "a theme must be a JSON object" }] };
  unknownKeys(raw, TOP_KEYS, "", problems);
  if (raw.version !== THEME_VERSION) problems.push({ path: "version", message: `must be ${THEME_VERSION}` });
  const name = typeof raw.name === "string" ? raw.name.trim() : "";
  if (name.length < 1 || name.length > NAME_MAX) problems.push({ path: "name", message: `must be 1 to ${NAME_MAX} characters` });
  else if (LONE_SURROGATE.test(name)) problems.push({ path: "name", message: ILL_FORMED });
  const appearance = raw.appearance;
  if (appearance !== "light" && appearance !== "dark") problems.push({ path: "appearance", message: 'must be "light" or "dark"' });
  const canvas = colorField(raw.canvas, "canvas", problems, true);
  const accent = colorField(raw.accent, "accent", problems);
  const colors = colorsField(raw.colors, "colors", problems);

  let variants: ThemeFile["variants"];
  if (raw.variants !== undefined) {
    if (!isObject(raw.variants)) problems.push({ path: "variants", message: "must be an object" });
    else {
      unknownKeys(raw.variants, new Set(["light", "dark"]), "variants", problems);
      variants = {};
      for (const mode of ["light", "dark"] as const) {
        const v = raw.variants[mode];
        if (v === undefined) continue;
        if (mode === appearance) {
          problems.push({ path: `variants.${mode}`, message: `repeats the theme's own appearance; put ${mode} colors at the top level` });
          continue;
        }
        const checked = variantField(v, `variants.${mode}`, problems);
        if (checked) variants[mode] = checked;
      }
    }
  }

  let source: ThemeSource | undefined;
  if (raw.source !== undefined) {
    if (!isObject(raw.source)) problems.push({ path: "source", message: "must be an object" });
    else {
      unknownKeys(raw.source, SOURCE_KEYS, "source", problems);
      const kind = raw.source.kind;
      if (typeof kind !== "string" || !(SOURCE_KINDS as readonly string[]).includes(kind)) {
        problems.push({ path: "source.kind", message: `must be one of ${SOURCE_KINDS.join(", ")}` });
      }
      const label = raw.source.label;
      if (label !== undefined && (typeof label !== "string" || label.length < 1 || label.length > LABEL_MAX)) {
        problems.push({ path: "source.label", message: `must be 1 to ${LABEL_MAX} characters` });
      } else if (typeof label === "string" && LONE_SURROGATE.test(label)) {
        problems.push({ path: "source.label", message: ILL_FORMED });
      }
      const pack = raw.source.pack === undefined ? undefined : packField(raw.source.pack, kind, problems);
      source = { kind: kind as SourceKind, ...(typeof label === "string" ? { label } : {}), ...(pack ? { pack } : {}) };
    }
  }

  const reads = (c: string): Appearance => (isDarkCanvas(parseColor(c)!) ? "dark" : "light");
  if (canvas && (appearance === "light" || appearance === "dark") && reads(canvas) !== appearance) {
    problems.push({ path: "canvas", message: `reads as ${reads(canvas)}, but appearance is ${appearance}` });
  }
  for (const mode of ["light", "dark"] as const) {
    const c = variants?.[mode]?.canvas;
    if (c && reads(c) !== mode) problems.push({ path: `variants.${mode}.canvas`, message: `reads as ${reads(c)}, but this is the ${mode} variant` });
  }

  if (problems.length > 0 || !canvas || !accent || (appearance !== "light" && appearance !== "dark")) {
    return { ok: false, problems };
  }
  return {
    ok: true,
    value: {
      version: THEME_VERSION,
      name,
      appearance,
      canvas,
      accent,
      ...(colors ? { colors } : {}),
      ...(variants ? { variants } : {}),
      ...(source ? { source } : {}),
    },
  };
}
