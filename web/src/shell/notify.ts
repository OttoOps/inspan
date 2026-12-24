import type { PlacedCard } from "../api/generated/PlacedCard";
import { plainWithUrls } from "../panes/markdown";
import { FAIL_KINDS, plain } from "../panes/needs";

export type NotifyCard = Pick<PlacedCard, "id" | "at" | "kind" | "label" | "text">;
export type Permission = "default" | "denied" | "granted";

export const NOTIFY_ICON = "/icon-192.png";

export const seenMark = (c: Pick<PlacedCard, "id" | "at">) => `${c.id}@${c.at}`;

export function freshCards<C extends Pick<PlacedCard, "id" | "at">>(cards: readonly C[], seen: ReadonlySet<string>): C[] {
  return cards.filter((c) => !seen.has(seenMark(c)));
}

export function withSeen(seen: ReadonlySet<string>, cards: readonly Pick<PlacedCard, "id" | "at">[]): Set<string> {
  const next = new Set(seen);
  for (const c of cards) next.add(seenMark(c));
  return next;
}

export function freshNote(fresh: readonly Pick<PlacedCard, "kind">[]): string {
  const n = fresh.length;
  const urgent = fresh.filter((c) => FAIL_KINDS.has(c.kind)).length;
  return `${n}${n > 1 ? " new decisions" : " new decision"}${urgent ? `, ${urgent}${urgent > 1 ? " blockers" : " blocker"}` : ""}`;
}

export function notifyTitle(c: Pick<PlacedCard, "id" | "kind" | "label">): string {
  return `${c.label ? `${c.label} ` : ""}${c.kind} (${c.id})`;
}

export function notifyOptions(c: Pick<PlacedCard, "id" | "text" | "exception">): NotificationOptions {
  return { body: c.exception ? plainWithUrls(c.text) : plain(c.text), tag: `inspan-${c.id}`, icon: NOTIFY_ICON };
}

export function notifyWord(permission: Permission, unsupported: boolean): string {
  if (unsupported) return "Notifications unavailable";
  return permission === "granted" ? "Notifications on" : permission === "denied" ? "Notifications blocked" : "Notify me";
}

export function notifyHint(permission: Permission, unsupported: boolean): string | undefined {
  if (unsupported) return "This browser does not support direct page notifications";
  return permission === "default" ? "Show a browser notification for each new decision while this tab is hidden" : undefined;
}

export function shouldNotify(hidden: boolean, permission: Permission | null, unsupported: boolean): boolean {
  return hidden && permission === "granted" && !unsupported;
}
