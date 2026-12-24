import type { ActiveTheme } from "../api/generated/ActiveTheme";
import type { ThemeChoice, ThemeVersions } from "../api/themes";
import type { StoredTheme } from "../api/generated/StoredTheme";
import type { ThemeProposal } from "../api/generated/ThemeProposal";
import type { ThemePick } from "../api/generated/ThemePick";
import { plain } from "../panes/markdown";
import { BUILTIN_IDS, BUILTIN_THEMES, skinTheme } from "./builtins";
import { packOf, releaseKey } from "./pack";
import { SKIN_WORD, type Skin } from "./prefs";
import { resolveTheme, type ResolvedTheme } from "./resolve";
import type { ThemeFile } from "./schema";

export type EntryGroup = "default" | "builtin" | "library";

export interface ThemeEntry {
  key: string;
  id: string | null;
  name: string;
  detail: string;
  group: EntryGroup;
  theme: ResolvedTheme;
  baseName: string;
  file?: ThemeFile;
  version?: string;
  proposal?: ThemeProposal;
  pack?: PackRef;
}

export interface PackRef {
  key: string;
  label: string;
  extension: string;
  version: string;
  palette: string;
}

export interface PackGroup {
  key: string;
  label: string;
  extension: string;
  version: string;
  variants: ThemeEntry[];
}

export type Listed = ThemeEntry | PackGroup;

export const isPack = (item: Listed): item is PackGroup => "variants" in item;

export const DEFAULT_KEY = "default";

export function entryKey(id: string | null): string {
  return id === null ? DEFAULT_KEY : `theme:${id}`;
}

function libraryEntry(stored: StoredTheme): ThemeEntry | null {
  try {
    const file = stored.file as ThemeFile;
    const draft = stored.proposal ? { detail: "Draft", proposal: stored.proposal } : { detail: "" };
    const found = packOf(file);
    const pack = found
      ? {
          pack: {
            ...found,
            key: releaseKey(found),
            label: plain(file.source?.label ?? "") || found.extension,
          },
        }
      : {};
    return {
      key: entryKey(stored.id),
      id: stored.id,
      name: stored.name,
      group: "library",
      theme: resolveTheme(file),
      baseName: stored.name,
      file,
      version: stored.version,
      ...draft,
      ...pack,
    };
  } catch {
    return null;
  }
}

export function themeEntries(skin: Skin, library: readonly StoredTheme[]): ThemeEntry[] {
  const base = skinTheme(skin);
  return [
    {
      key: DEFAULT_KEY,
      id: null,
      name: "Default",
      detail: SKIN_WORD[skin],
      group: "default",
      theme: base.theme,
      baseName: base.name,
      ...(base.file ? { file: base.file } : {}),
    },
    ...BUILTIN_THEMES.map((t) => ({
      key: entryKey(t.id),
      id: t.id,
      name: t.name,
      detail: "",
      group: "builtin" as const,
      theme: t.theme,
      baseName: t.name,
      ...(t.file ? { file: t.file } : {}),
    })),
    ...library.map(libraryEntry).filter((e): e is ThemeEntry => e !== null),
  ];
}

export function filterEntries(entries: readonly ThemeEntry[], query: string): ThemeEntry[] {
  const q = query.trim().toLowerCase();
  if (!q) return [...entries];
  return entries.filter((e) => e.name.toLowerCase().includes(q) || (e.detail !== "" && e.detail.toLowerCase().includes(q)) || !!e.pack?.label.toLowerCase().includes(q));
}

export function groupPacks(entries: readonly ThemeEntry[]): Listed[] {
  const out: Listed[] = [];
  const groups = new Map<string, PackGroup>();
  for (const entry of entries) {
    const pack = entry.group === "library" ? entry.pack : undefined;
    if (!pack) {
      out.push(entry);
      continue;
    }
    const known = groups.get(pack.key);
    if (known) {
      known.variants.push(entry);
      continue;
    }
    const group: PackGroup = {
      key: pack.key,
      label: pack.label,
      extension: pack.extension,
      version: pack.version,
      variants: [entry],
    };
    groups.set(pack.key, group);
    out.push(group);
  }
  return out;
}

export function packIndex(entries: readonly ThemeEntry[]): Map<string, PackGroup> {
  return new Map(
    groupPacks(entries)
      .filter(isPack)
      .flatMap((g) => g.variants.map((v) => [v.key, g] as const)),
  );
}

export function shortNames(names: readonly string[]): string[] {
  if (names.length < 2) return [...names];
  const words = names.map((n) => n.split(/\s+/));
  let common = 0;
  while (words.every((w) => w.length > common + 1 && w[common] === words[0]![common])) common++;
  return words.map((w) => w.slice(common).join(" "));
}

export function currentKey(active: ActiveTheme, dark: boolean): string {
  const id = active[dark ? "dark" : "light"];
  return id ? entryKey(id) : DEFAULT_KEY;
}

export type Mode = "light" | "dark";
export type PickTarget = "both" | Mode;

export const MODES: readonly Mode[] = ["light", "dark"];

export function modeOf(dark: boolean): Mode {
  return dark ? "dark" : "light";
}

export function targetMode(target: PickTarget, dark: boolean): Mode {
  return target === "both" ? modeOf(dark) : target;
}

export function currentModes(active: ActiveTheme, key: string): Mode[] {
  return MODES.filter((mode) => currentKey(active, mode === "dark") === key);
}

export function heldVariant(active: ActiveTheme, group: PackGroup, mode: Mode): ThemeEntry | null {
  const key = currentKey(active, mode === "dark");
  return group.variants.find((v) => v.key === key) ?? null;
}

export function packModes(active: ActiveTheme, group: PackGroup): Mode[] {
  return MODES.filter((mode) => heldVariant(active, group, mode) !== null);
}

export function switchTarget(active: ActiveTheme, group: PackGroup, target: PickTarget): PickTarget {
  if (target !== "both") return target;
  const held = packModes(active, group);
  return held.length === 1 ? held[0]! : "both";
}

export function shownVariant(active: ActiveTheme, group: PackGroup, mode: Mode, chosen?: string | null): ThemeEntry {
  return group.variants.find((v) => v.key === chosen) ?? heldVariant(active, group, mode) ?? MODES.map((m) => heldVariant(active, group, m)).find((v) => v !== null) ?? group.variants[0]!;
}

export function entryModes(entry: ThemeEntry): Mode[] {
  if (!entry.file) return [...MODES];
  const sets = (m: Mode) => {
    const v = entry.file?.variants?.[m];
    return !!v && (!!v.canvas || !!v.accent || Object.keys(v.colors ?? {}).length > 0);
  };
  const own = new Set<Mode>([entry.file.appearance, ...MODES.filter(sets)]);
  return MODES.filter((m) => own.has(m));
}

export function isApplied(active: ActiveTheme, key: string, target: PickTarget): boolean {
  const modes = currentModes(active, key);
  return target === "both" ? modes.length === MODES.length : modes.includes(target);
}

export function choiceFor(id: string | null, target: PickTarget): ThemeChoice {
  if (target === "both") return { theme: id };
  return target === "light" ? { light: id } : { dark: id };
}

export function pickWord(target: PickTarget): string {
  return target === "both" ? "Theme" : target === "light" ? "Light theme" : "Dark theme";
}

export function undoChoice(previous: ThemePick | null, target: PickTarget): ThemeChoice {
  if (target === "light") return { light: previous?.light ?? null };
  if (target === "dark") return { dark: previous?.dark ?? null };
  return previous ? { light: previous.light, dark: previous.dark } : { theme: null };
}

export function ownVersion(versions: ThemeVersions | undefined, id: string): string | undefined {
  const version = versions && Object.hasOwn(versions, id) ? versions[id] : undefined;
  return typeof version === "string" ? version : undefined;
}

export function undoFor(previous: ThemePick | null, target: PickTarget, versions: ThemeVersions | undefined): { choice: ThemeChoice; versions?: ThemeVersions } {
  const kept: Record<string, string> = {};
  const choice = Object.fromEntries(
    Object.entries(undoChoice(previous, target)).map(([mode, id]) => {
      if (typeof id !== "string" || BUILTIN_IDS.includes(id)) return [mode, id];
      const version = ownVersion(versions, id);
      if (version === undefined) return [mode, null];
      kept[id] = version;
      return [mode, id];
    }),
  ) as ThemeChoice;
  return Object.keys(kept).length > 0 ? { choice, versions: kept } : { choice };
}

export function moveHighlight(keys: readonly string[], from: string | null, step: number): string | null {
  if (keys.length === 0) return null;
  const at = from === null ? -1 : keys.indexOf(from);
  if (at < 0) return step > 0 ? keys[0]! : keys[keys.length - 1]!;
  return keys[Math.max(0, Math.min(keys.length - 1, at + step))]!;
}

export function versionsOf(entry: ThemeEntry): ThemeVersions | undefined {
  return entry.group === "library" && entry.id && entry.version ? { [entry.id]: entry.version } : undefined;
}

const newest = (a: ThemeEntry, b: ThemeEntry) => (b.proposal?.at ?? "").localeCompare(a.proposal?.at ?? "") || (b.version ?? "").localeCompare(a.version ?? "");

export function draftsOf(entries: readonly ThemeEntry[]): ThemeEntry[] {
  return entries.filter((e) => e.group === "library" && e.proposal).sort(newest);
}

export function draftSince(entries: readonly ThemeEntry[], at: string): ThemeEntry | null {
  return draftsOf(entries).find((e) => (e.proposal?.at ?? "") > at) ?? null;
}
