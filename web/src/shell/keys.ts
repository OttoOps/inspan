import { shortcutsOn } from "./shortcuts";

export function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

export function modalOpen(doc: Document = document): boolean {
  return doc.querySelector('[aria-modal="true"]:not([hidden]), dialog[open]') !== null;
}

export function singleKey(e: KeyboardEvent): boolean {
  return shortcutsOn() && !e.defaultPrevented && !e.altKey && !e.ctrlKey && !e.metaKey && !typingInto(e.target) && !modalOpen();
}
