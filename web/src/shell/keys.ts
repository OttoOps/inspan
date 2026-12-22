import { shortcutsOn } from "./shortcuts";

export function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

export function modalOpen(doc: Document = document, except?: string): boolean {
  return [...doc.querySelectorAll('[aria-modal="true"]:not([hidden]), dialog[open]')].some((el) => !except || !el.matches(except));
}

let chord = false;

export function setChord(open: boolean): void {
  chord = open;
}

export const chordOpen = (): boolean => chord;

const holds = new Set<() => boolean>();

export function holdKeys(when: () => boolean): () => void {
  holds.add(when);
  return () => void holds.delete(when);
}

export function singleKey(e: KeyboardEvent, except?: string): boolean {
  return shortcutsOn() && ![...holds].some((held) => held()) && !e.defaultPrevented && !e.altKey && !e.ctrlKey && !e.metaKey && !typingInto(e.target) && !modalOpen(document, except);
}
