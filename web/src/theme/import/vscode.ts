import { parseColor } from "../color";
import type { Role } from "../roles";
import type { Problem } from "../schema";
import { readColor } from "./colors";
import { FALLBACK_ACCENT, isObject, modeDraft, setRole, signalFrom, type Mapped } from "./draft";

const CANVAS_KEYS = ["editor.background", "editorPane.background"];
const ACCENT_KEYS = ["focusBorder", "button.background", "textLink.foreground", "activityBarBadge.background", "progressBar.background", "badge.background"];

const ROLE_KEYS: ReadonlyArray<readonly [Role, readonly string[]]> = [
  ["text", ["editor.foreground", "foreground"]],
  ["text-2", ["descriptionForeground", "disabledForeground"]],
  ["surface", ["editorWidget.background", "dropdown.background", "menu.background", "quickInput.background"]],
  ["surface-raised", ["editorWidget.background", "dropdown.background", "menu.background", "quickInput.background"]],
  ["border", ["panel.border", "editorGroup.border", "contrastBorder"]],
  ["code", ["textCodeBlock.background"]],
  ["active-surface", ["list.activeSelectionBackground", "list.hoverBackground"]],
];

const SIGNAL_KEYS = {
  blocker: ["editorError.foreground", "errorForeground", "terminal.ansiRed"],
  interrupt: ["editorWarning.foreground", "list.warningForeground", "terminal.ansiYellow"],
  done: ["terminal.ansiGreen", "gitDecoration.addedResourceForeground"],
} as const;

export function looksLikeVscode(raw: Record<string, unknown>): boolean {
  return Array.isArray(raw.tokenColors) || (isObject(raw.colors) && Object.keys(raw.colors).some((k) => k.includes(".")));
}

const at = (key: string) => `colors["${key}"]`;

export function mapVscode(raw: Record<string, unknown>): Mapped {
  const problems: Problem[] = [];
  const notes: string[] = [];
  if (!isObject(raw.colors)) {
    return { ok: false, problems: [{ path: "colors", message: "is missing; a VS Code theme needs colors with editor.background" }] };
  }
  const colors = raw.colors;
  const present = (key: string) => Object.hasOwn(colors, key) && colors[key] !== null;

  const canvasKey = CANVAS_KEYS.find(present);
  if (!canvasKey) return { ok: false, problems: [{ path: at("editor.background"), message: "is missing; the board needs a background" }] };
  const canvas = readColor(colors[canvasKey], at(canvasKey), problems, null);
  if (!canvas) return { ok: false, problems };
  const ground = parseColor(canvas);
  const read = (key: string) => readColor(colors[key], at(key), problems, ground);

  const primary = { ...modeDraft(), canvas, accent: FALLBACK_ACCENT };
  primary.origin.canvas = at(canvasKey);
  const accentKey = ACCENT_KEYS.find(present);
  if (accentKey) primary.accent = read(accentKey) ?? FALLBACK_ACCENT;
  else notes.push("no accent key; the board's blue seeds the accent");

  for (const [role, keys] of ROLE_KEYS) {
    const key = keys.find(present);
    if (!key) continue;
    const hex = read(key);
    if (hex) setRole(primary, role, hex, at(key), notes);
  }
  for (const [family, keys] of Object.entries(SIGNAL_KEYS) as [keyof typeof SIGNAL_KEYS, readonly string[]][]) {
    const found = keys.filter(present).flatMap((key) => {
      const hex = read(key);
      return hex ? [[hex, at(key)] as const] : [];
    });
    signalFrom(primary, family, found, notes);
  }
  if (raw.include !== undefined) notes.push("include is not followed; only this file's colors are read");
  if (problems.length > 0) return { ok: false, problems };

  return {
    ok: true,
    draft: { format: "vscode", kind: "vscode", name: typeof raw.name === "string" ? raw.name : "", primary, notes },
  };
}
