import type { Problem } from "../schema";
import { isObject, modeDraft, setRole, signalFrom, type Mapped } from "./draft";

const HEX6 = /^#?([0-9a-f]{6})$/i;
const BASE16 = Array.from({ length: 16 }, (_, i) => `base0${i.toString(16).toUpperCase()}`);
const BASE24 = Array.from({ length: 8 }, (_, i) => `base1${i}`);

export function looksLikeBase16(raw: Record<string, unknown>): boolean {
  return "base00" in raw || (isObject(raw.palette) && "base00" in raw.palette);
}

export function mapBase16(raw: Record<string, unknown>): Mapped {
  const problems: Problem[] = [];
  const notes: string[] = [];
  const nested = isObject(raw.palette);
  const palette = nested ? (raw.palette as Record<string, unknown>) : raw;
  const prefix = nested ? "palette." : "";
  const base24 = raw.system === "base24" || BASE24.some((k) => k in palette);

  const slot: Record<string, string> = {};
  for (const key of [...BASE16, ...(base24 ? BASE24 : [])]) {
    const value = palette[key] ?? palette[key.toLowerCase()];
    const path = `${prefix}${key}`;
    if (value === undefined) {
      problems.push({ path, message: "is missing; a scheme sets every base color" });
      continue;
    }
    const m = typeof value === "string" ? HEX6.exec(value.trim()) : null;
    if (!m) {
      problems.push({ path, message: "must be a six-digit hex color" });
      continue;
    }
    slot[key] = `#${m[1]!.toLowerCase()}`;
  }
  if (problems.length > 0) return { ok: false, problems };

  const path = (key: string) => `${prefix}${key}`;
  const s = (key: string) => [slot[key]!, path(key)] as const;
  const primary = { ...modeDraft(), canvas: slot.base00!, accent: slot.base0D! };
  primary.origin.canvas = path("base00");
  setRole(primary, "text", slot.base05!, path("base05"), notes);
  signalFrom(primary, "active", [s("base0D")], notes);
  signalFrom(primary, "blocker", [s("base08")], notes);
  signalFrom(primary, "interrupt", [s("base0A"), s("base09")], notes);
  signalFrom(primary, "done", [s("base0B")], notes);
  signalFrom(primary, "paused", [s("base0E")], notes);

  const name = typeof raw.name === "string" ? raw.name : typeof raw.scheme === "string" ? raw.scheme : "";
  return { ok: true, draft: { format: "base16", kind: base24 ? "base24" : "base16", name, primary, notes } };
}
