import type { MenuItem } from "../shell/RowMenu";
import { safeUrl } from "./needs";

const shown = (row: HTMLElement, el: Element | null): el is HTMLElement => el instanceof HTMLElement && row.contains(el) && !el.closest("[hidden]");

const live = (el: HTMLElement) => !(el instanceof HTMLButtonElement && el.disabled) && el.getAttribute("aria-disabled") !== "true";

export function ctlItem(row: HTMLElement, sel: string, label?: string, id?: string): MenuItem | null {
  const el = row.querySelector(sel);
  if (!shown(row, el)) return null;
  const said = el.textContent ?? "";
  return {
    id: id ?? sel,
    label: label ?? said.trim(),
    name: el.getAttribute("aria-label") ?? undefined,
    disabled: !live(el),
    run: () => {
      if (el.isConnected && live(el) && el.textContent === said) el.click();
    },
  };
}

export function linkItem(row: HTMLElement, sel: string, label: string, thread = false, id?: string): MenuItem | null {
  const a = row.querySelector(sel);
  if (!shown(row, a) || a.tagName !== "A") return null;
  const href = safeUrl(a.getAttribute("href"));
  return href ? { id: id ?? sel, label, href, thread, name: a.getAttribute("aria-label") ?? undefined } : null;
}

export function prNumber(row: HTMLElement, sel: string): string {
  const m = /PR #(\d+)/.exec(row.querySelector(sel)?.getAttribute("aria-label") ?? "");
  return m ? ` #${m[1]}` : "";
}
