import type { ActiveTheme } from "../api/generated/ActiveTheme";
import { applyTheme, clearTheme, syncThemeColor } from "./apply";
import type { ResolvedTheme } from "./resolve";

export const THEME_LINK = "inspan-theme";

export function themeHref(rev: string): string {
  return `/api/board/theme.css?rev=${encodeURIComponent(rev)}`;
}

function label(link: HTMLLinkElement, active: ActiveTheme): void {
  for (const mode of ["light", "dark"] as const) {
    const id = active[mode];
    if (id) link.dataset[mode] = id;
    else delete link.dataset[mode];
  }
}

const generations = new WeakMap<Document, number>();
const previews = new WeakMap<Document, Map<object, { theme: ResolvedTheme; dark: boolean }>>();

function previewsOf(doc: Document): Map<object, { theme: ResolvedTheme; dark: boolean }> {
  let shown = previews.get(doc);
  if (!shown) {
    shown = new Map();
    previews.set(doc, shown);
  }
  return shown;
}

function nextGeneration(doc: Document): number {
  const n = (generations.get(doc) ?? 0) + 1;
  generations.set(doc, n);
  return n;
}

function keepOnly(doc: Document, keep: HTMLLinkElement | null): void {
  for (const link of doc.querySelectorAll<HTMLLinkElement>(`link#${THEME_LINK}[rel="stylesheet"]`)) if (link !== keep) link.remove();
  syncThemeColor(doc.documentElement);
}

export async function swapSheet(doc: Document, rev: string | null, active: ActiveTheme): Promise<boolean> {
  const gen = nextGeneration(doc);
  const old = doc.querySelector<HTMLLinkElement>(`link#${THEME_LINK}[rel="stylesheet"]`);
  if (!rev) {
    keepOnly(doc, null);
    return true;
  }
  const href = themeHref(rev);
  if (old && old.getAttribute("href") === href) {
    label(old, active);
    keepOnly(doc, old);
    return true;
  }
  const link = doc.createElement("link");
  link.rel = "stylesheet";
  link.href = href;
  label(link, active);
  try {
    await new Promise<void>((resolve, reject) => {
      link.addEventListener("load", () => resolve(), { once: true });
      link.addEventListener("error", () => reject(new Error("the theme stylesheet did not load")), { once: true });
      if (old) old.after(link);
      else doc.head.append(link);
    });
  } catch (e) {
    link.remove();
    if (gen === generations.get(doc)) throw e;
    return false;
  }
  if (gen !== generations.get(doc)) {
    link.remove();
    return false;
  }
  link.id = THEME_LINK;
  keepOnly(doc, link);
  return true;
}

export function paintedRev(doc: Document): string | null {
  const href = doc.querySelector<HTMLLinkElement>(`link#${THEME_LINK}[rel="stylesheet"]`)?.getAttribute("href");
  if (!href) return null;
  return new URL(href, "http://board.invalid").searchParams.get("rev");
}

export interface ThemePainter {
  preview(theme: ResolvedTheme, dark: boolean): void;
  restore(): void;
  hold(theme: ResolvedTheme | null, dark: boolean): void;
  release(): void;
  commit(rev: string | null, active: ActiveTheme): Promise<void>;
}

export function createPainter(doc: Document = document): ThemePainter {
  const root = doc.documentElement;
  const me = {};
  const others = previewsOf(doc);
  let previewing = false;
  let held = 0;
  let pending: { theme: ResolvedTheme; dark: boolean } | null = null;
  const settle = () => {
    if (previewing) return;
    const other = [...others.values()].at(-1);
    if (pending) applyTheme(root, pending.theme, pending.dark);
    else if (other) applyTheme(root, other.theme, other.dark);
    else clearTheme(root);
  };
  const drop = () => {
    held = Math.max(0, held - 1);
    if (held === 0) pending = null;
    settle();
  };
  return {
    preview(theme, dark) {
      previewing = true;
      others.delete(me);
      others.set(me, { theme, dark });
      applyTheme(root, theme, dark);
    },
    restore() {
      if (!previewing) return;
      previewing = false;
      others.delete(me);
      settle();
    },
    hold(theme, dark) {
      held += 1;
      if (theme) pending = { theme, dark };
      previewing = false;
      others.delete(me);
      settle();
    },
    release: drop,
    async commit(rev, active) {
      try {
        await swapSheet(doc, rev, active);
      } finally {
        drop();
      }
    },
  };
}
