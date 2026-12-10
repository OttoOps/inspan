import { parseColor } from "../color";
import { isDarkCanvas, type Appearance } from "../generate";
import { checkTheme } from "../resolve";
import { ID_PATTERN, LABEL_MAX, MODE_IDS, NAME_MAX, validateThemeFile, validateThemeId, type Problem, type ThemeFile, type ThemeVariant } from "../schema";
import { looksLikeBase16, mapBase16 } from "./base16";
import { isObject, otherMode, type Draft, type ImportFormat, type Mapped, type Origin } from "./draft";
import { fit } from "./fit";
import { parseJsonc } from "./jsonc";
import { looksLikeT3, mapT3 } from "./t3";
import { looksLikeVscode, mapVscode } from "./vscode";
import { parseFlatYaml } from "./yaml";

export type { ImportFormat } from "./draft";

export const IMPORT_MAX_BYTES = 256 * 1024;
const FALLBACK_NAME = "Imported theme";

export interface ImportOptions {
  format?: ImportFormat;
  id?: string;
  name?: string;
  builtinIds: readonly string[];
  takenIds?: readonly string[];
}

export interface ThemeImport {
  id: string;
  file: ThemeFile;
  format: ImportFormat;
  notes: string[];
}

export type ImportResult = { ok: true; value: ThemeImport } | { ok: false; format: ImportFormat | null; problems: Problem[] };

const refuse = (format: ImportFormat | null, problems: Problem[]): ImportResult => ({ ok: false, format, problems });

const flatten = (raw: string): string => raw.replace(/[\p{Cc}\p{Cf}\p{Cs}]/gu, "").replace(/\s+/g, " ").trim();

function cut(text: string, max: number): string {
  let out = "";
  for (const ch of text) {
    if (out.length + ch.length > max) break;
    out += ch;
  }
  return out.trimEnd();
}

function cleanName(raw: string, notes: string[]): string {
  const flat = flatten(raw);
  if (flat.length === 0) return FALLBACK_NAME;
  if (flat.length <= NAME_MAX) return flat;
  notes.push(`the name is cut to ${NAME_MAX} characters`);
  return cut(flat, NAME_MAX);
}

function slug(name: string): string {
  const base = name
    .normalize("NFKD")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48)
    .replace(/-+$/, "");
  return base.length > 0 ? base : "imported-theme";
}

function freeId(name: string, builtinIds: readonly string[], taken: readonly string[]): string {
  const used = new Set([...MODE_IDS, ...builtinIds, ...taken]);
  const base = slug(name);
  if (!used.has(base)) return base;
  for (let n = 2; ; n++) {
    const tail = `-${n}`;
    const id = `${base.slice(0, 48 - tail.length).replace(/-+$/, "")}${tail}`;
    if (!used.has(id) && ID_PATTERN.test(id)) return id;
  }
}

const BOARD_KEYS: ReadonlySet<string> = new Set(["version", "name", "appearance", "canvas", "accent", "colors", "variants", "source"]);

function detect(raw: unknown): ImportFormat | null {
  if (!isObject(raw)) return null;
  if (looksLikeVscode(raw)) return "vscode";
  if (looksLikeBase16(raw)) return "base16";
  if (raw.source !== undefined || validateThemeFile(raw).ok) return "board";
  if (looksLikeT3(raw)) return "t3-code";
  if (Object.keys(raw).every((k) => BOARD_KEYS.has(k))) return "board";
  return null;
}

function readText(text: string, format: ImportFormat | undefined): { ok: true; raw: unknown } | { ok: false; problems: Problem[] } {
  const lead = text.replace(/^﻿/, "").trimStart();
  const json = lead.startsWith("{") || lead.startsWith("[") || lead.startsWith("//") || lead.startsWith("/*");
  if (json || (format !== undefined && format !== "base16")) {
    const parsed = parseJsonc(text.replace(/^﻿/, ""));
    return parsed.ok ? { ok: true, raw: parsed.value } : { ok: false, problems: [{ path: "", message: `the file ${parsed.message}` }] };
  }
  const parsed = parseFlatYaml(text);
  return parsed.ok ? { ok: true, raw: parsed.value } : { ok: false, problems: [{ path: "", message: `the scheme's ${parsed.message}` }] };
}

function map(format: ImportFormat, raw: Record<string, unknown>): Mapped {
  if (format === "vscode") return mapVscode(raw);
  if (format === "base16") return mapBase16(raw);
  return mapT3(raw);
}

function build(draft: Draft, name: string): { file: ThemeFile; origins: Record<Appearance, Origin> } {
  const { primary, second } = draft;
  const appearance: Appearance = isDarkCanvas(parseColor(primary.canvas)!) ? "dark" : "light";
  const other = otherMode(appearance);
  const variant: ThemeVariant | undefined = second && {
    ...(second.canvas ? { canvas: second.canvas } : {}),
    ...(second.accent && second.accent !== primary.accent ? { accent: second.accent } : {}),
    ...(Object.keys(second.colors).length > 0 ? { colors: second.colors } : {}),
  };
  const file: ThemeFile = {
    version: 1,
    name,
    appearance,
    canvas: primary.canvas,
    accent: primary.accent,
    ...(Object.keys(primary.colors).length > 0 ? { colors: primary.colors } : {}),
    ...(variant && Object.keys(variant).length > 0 ? { variants: { [other]: variant } } : {}),
    source: { kind: draft.kind, ...(flatten(draft.name) ? { label: cut(flatten(draft.name), LABEL_MAX) } : {}) },
  };
  return { file, origins: { [appearance]: primary.origin, [other]: second?.origin ?? {} } as Record<Appearance, Origin> };
}

export function importTheme(text: string, options: ImportOptions): ImportResult {
  if (typeof text !== "string" || text.trim() === "") return refuse(null, [{ path: "", message: "the file is empty" }]);
  if (new TextEncoder().encode(text).length > IMPORT_MAX_BYTES) {
    return refuse(null, [{ path: "", message: `the file is larger than ${IMPORT_MAX_BYTES / 1024} KiB` }]);
  }
  const read = readText(text, options.format);
  if (!read.ok) return refuse(options.format ?? null, read.problems);
  const format = options.format ?? detect(read.raw);
  if (!format || !isObject(read.raw)) {
    return refuse(format, [{ path: "", message: "is not a VS Code theme, a base16 or base24 scheme, a T3 Code theme or a board theme" }]);
  }
  const raw = read.raw;
  if (options.id !== undefined) {
    const bad = validateThemeId(options.id, options.builtinIds);
    if (bad) return refuse(format, [bad]);
    if (options.takenIds?.includes(options.id)) return refuse(format, [{ path: "id", message: `id "${options.id}" is taken by a theme in the library` }]);
  }
  const notes: string[] = [];

  let file: ThemeFile;
  if (format === "board") {
    const parsed = validateThemeFile(options.name === undefined ? raw : { ...raw, name: options.name });
    if (!parsed.ok) return refuse(format, parsed.problems);
    const broken = ([["name", parsed.value.name], ["source.label", parsed.value.source?.label ?? ""]] as const).find(([, v]) => /\p{Cs}/u.test(v));
    if (broken) return refuse(format, [{ path: broken[0], message: "has a broken character (an unpaired surrogate)" }]);
    file = parsed.value;
  } else {
    const mapped = map(format, raw);
    if (!mapped.ok) return refuse(format, mapped.problems);
    notes.push(...mapped.draft.notes);
    const built = build(mapped.draft, cleanName(options.name ?? mapped.draft.name, notes));
    const checked = validateThemeFile(built.file);
    if (!checked.ok) {
      const { origins } = built;
      return refuse(format, checked.problems.map((p) => ({ ...p, path: p.path === "canvas" ? origins[built.file.appearance].canvas ?? p.path : p.path })));
    }
    const fitted = fit(checked.value, built.origins);
    if (!fitted.ok) return refuse(format, fitted.problems);
    for (const path of fitted.moved) notes.push(`${path} is moved in lightness to pass the board's contrast rules`);
    file = fitted.file;
  }

  const id = options.id ?? freeId(file.name, options.builtinIds, options.takenIds ?? []);
  const check = checkTheme(id, file, options.builtinIds);
  if (!check.ok) {
    return refuse(format, [...check.problems, ...check.refusals.map((r) => ({ path: r.role, message: r.message }))]);
  }
  return { ok: true, value: { id, file: check.file, format, notes } };
}
