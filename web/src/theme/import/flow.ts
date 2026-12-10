import { isApiError } from "../../api/errors";
import type { OpenVsxInstall } from "../../api/generated/OpenVsxInstall";
import type { StoredTheme } from "../../api/generated/StoredTheme";
import { BUILTIN_IDS } from "../builtins";
import { resolveTheme, type ResolvedTheme } from "../resolve";
import { NAME_MAX, type Problem, type ThemeFile } from "../schema";
import { importTheme, IMPORT_MAX_BYTES, type ImportFormat } from "./index";

export interface ImportSource {
  text: string;
  from: string;
  name?: string;
  format?: ImportFormat;
}

export interface Candidate {
  source: ImportSource;
  id: string;
  file: ThemeFile;
  theme: ResolvedTheme;
  format: ImportFormat;
  notes: string[];
  clash: StoredTheme | null;
}

export type Prepared = { ok: true; candidate: Candidate } | { ok: false; format: ImportFormat | null; problems: Problem[] };

export const FORMAT_WORD: Record<ImportFormat, string> = {
  vscode: "VS Code theme",
  base16: "base16 or base24 scheme",
  "t3-code": "T3 Code theme",
  board: "board theme",
};

const fold = (s: string) => s.trim().toLowerCase();

export function clashOf(library: readonly StoredTheme[], name: string): StoredTheme | null {
  return library.find((t) => fold(t.name) === fold(name)) ?? null;
}

function run(source: ImportSource, extra: { id?: string; name?: string; takenIds: readonly string[] }) {
  const name = extra.name ?? source.name;
  return importTheme(source.text, {
    builtinIds: BUILTIN_IDS,
    takenIds: extra.takenIds,
    ...(name !== undefined ? { name } : {}),
    ...(extra.id !== undefined ? { id: extra.id } : {}),
    ...(source.format ? { format: source.format } : {}),
  });
}

export function prepare(source: ImportSource, library: readonly StoredTheme[], batch: readonly string[] = []): Prepared {
  const r = run(source, { takenIds: [...batch, ...library.map((t) => t.id)] });
  if (!r.ok) return r;
  const { id, file, format, notes } = r.value;
  return { ok: true, candidate: { source, id, file, theme: resolveTheme(file), format, notes, clash: clashOf(library, file.name) } };
}

export function rename(candidate: Candidate, name: string, library: readonly StoredTheme[]): Prepared {
  return prepare({ ...candidate.source, name }, library);
}

export function nextName(name: string, library: readonly StoredTheme[]): string {
  const taken = new Set(library.map((t) => fold(t.name)));
  const base = name.trim();
  for (let n = 2; ; n++) {
    const tail = ` ${n}`;
    let head = "";
    for (const ch of base) {
      if (head.length + ch.length + tail.length > NAME_MAX) break;
      head += ch;
    }
    const next = `${head.trimEnd()}${tail}`;
    if (!taken.has(fold(next))) return next;
  }
}

export function keepBoth(candidate: Candidate, library: readonly StoredTheme[]): Prepared {
  return rename(candidate, nextName(candidate.file.name, library), library);
}

export function replaceInto(candidate: Candidate): Prepared {
  const target = candidate.clash;
  if (!target) return { ok: true, candidate };
  const r = run(candidate.source, { id: target.id, name: candidate.file.name, takenIds: [] });
  if (!r.ok) return r;
  const { id, file, format, notes } = r.value;
  return { ok: true, candidate: { ...candidate, id, file, theme: resolveTheme(file), format, notes, clash: null } };
}

export interface Palette {
  label: string;
  source: ImportSource;
  prepared: Prepared;
}

export function installSources(installed: OpenVsxInstall): ImportSource[] {
  const from = `${installed.displayName} on Open VSX`;
  return installed.themes.map((t) => ({
    text: JSON.stringify(t.theme),
    from,
    format: "vscode" as const,
    ...(t.label.trim() ? { name: t.label } : t.theme.name ? { name: t.theme.name } : {}),
  }));
}

export function preparePalettes(installed: OpenVsxInstall, library: readonly StoredTheme[]): Palette[] {
  return installSources(installed).map((source, i) => ({ label: source.name ?? installed.themes[i]?.label ?? installed.displayName, source, prepared: prepare(source, library) }));
}

export function tooBig(size: number): Problem | null {
  return size > IMPORT_MAX_BYTES ? { path: "", message: `the file is larger than ${IMPORT_MAX_BYTES / 1024} KiB` } : null;
}

export function problemLine(p: Problem): string {
  return p.path ? `${p.path}: ${p.message}` : p.message;
}

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function openVsxError(e: unknown, verb: "search" | "install"): string {
  const what = verb === "search" ? "Could not search Open VSX" : "Could not install the extension";
  if (!isApiError(e)) return `${what}: ${errorText(e)}`;
  if (e.kind === "network") return `${what}: the board did not answer. Check the connection and try again.`;
  if (e.kind === "csrf" || e.kind === "auth") return `${what}: the board refused the request. Reload the page and try again.`;
  switch (e.status) {
    case 400:
      return `${what}: ${e.message}`;
    case 404:
      return `${what}: Open VSX has no such extension or version. ${e.message}`;
    case 422:
      return `Refused: ${e.message}`;
    case 502:
      return `${what}: Open VSX sent an answer the board cannot use. ${e.message}`;
    case 504:
      return `${what}: Open VSX took too long to answer. Try again.`;
    default:
      return `${what}: ${e.message}`;
  }
}
