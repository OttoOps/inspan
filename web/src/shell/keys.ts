import { shortcutsOn } from "./shortcuts";

export function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

export function modalOpen(doc: Document = document, except?: string): boolean {
  return [...doc.querySelectorAll('[aria-modal="true"]:not([hidden]), dialog[open]')].some((el) => !except || !el.matches(except));
}

export function singleKey(e: KeyboardEvent, except?: string): boolean {
  return shortcutsOn() && !e.defaultPrevented && !e.altKey && !e.ctrlKey && !e.metaKey && !typingInto(e.target) && !modalOpen(document, except);
}
