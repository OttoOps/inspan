import type { ThemeRevision } from "../api/generated/ThemeRevision";
import type { ThemeSession } from "../api/generated/ThemeSession";
import type { TurnStatus } from "../api/generated/TurnStatus";
import { plain } from "../panes/markdown";
import { parseColor } from "./color";
import { resolveTheme, type ResolvedTheme } from "./resolve";
import type { ThemeFile } from "./schema";

export const MAX_SESSIONS = 8;
export const MAX_TURNS = 20;
export const MAX_REVISIONS = 12;
export const MAX_REQUEST = 2000;

export const turnOpen = (status: TurnStatus) => status === "pending" || status === "running" || status === "waiting";

export function fresher(listed: ThemeSession | undefined, local: ThemeSession | null): ThemeSession | null {
  if (!listed) return local;
  if (!local || local.id !== listed.id) return listed;
  if (listed.turns.length !== local.turns.length) return listed.turns.length > local.turns.length ? listed : local;
  return local.updatedAt > listed.updatedAt ? local : listed;
}

export function statusLine(status: TurnStatus): string {
  switch (status) {
    case "pending":
      return "Waiting for T3 to start the agent…";
    case "running":
      return "The agent is working on it…";
    case "waiting":
      return "The agent is waiting on you in its thread.";
    case "answered":
      return "Done.";
    case "noAnswer":
      return "The agent finished without a reply.";
    case "failed":
      return "T3 could not run this change.";
    case "timedOut":
      return "The agent did not answer in time.";
    case "gone":
      return "The agent's thread is gone. Start a new session to go on.";
  }
}

export function blockedWhy(session: ThemeSession): string | null {
  if (session.status === "pending") return "You can send the next change once T3 starts the agent.";
  if (!session.thread && !turnOpen(session.status)) return "T3 never started this session's agent, so it takes no changes. Start a new session.";
  if (turnOpen(session.status)) return "One change at a time: you can send the next once the agent replies.";
  if (session.status === "gone") return "The agent's thread is gone, so this session takes no more changes.";
  if (session.turns.length >= MAX_TURNS) return `This session has had ${MAX_TURNS} changes, the most it takes. Start a new session to go on.`;
  return null;
}

export function droppedBefore(revisions: readonly ThemeRevision[]): number | null {
  const first = revisions[0];
  return first && first.n > 1 ? first.n : null;
}

export function revisionsOf(session: ThemeSession, turn: number): ThemeRevision[] {
  return session.revisions.filter((r) => r.turn === turn);
}

export function recap(text: string, max = 80): string {
  const shown = plain(text);
  const chars = [...shown];
  return chars.length > max ? `${chars.slice(0, max).join("").trimEnd()}…` : shown;
}

function canonical(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === "object") return Object.fromEntries(Object.keys(value).sort().map((k) => [k, canonical((value as Record<string, unknown>)[k])]));
  return value;
}

export function sameFile(a: unknown, b: unknown): boolean {
  return JSON.stringify(canonical(a)) === JSON.stringify(canonical(b));
}

function samePalette(a: Record<string, string>, b: Record<string, string>): boolean {
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  return keys.every((k) => {
    const x = a[k];
    const y = b[k];
    if (x === undefined || y === undefined) return false;
    if (x === y) return true;
    const p = parseColor(x);
    const q = parseColor(y);
    return !!p && !!q && p.r === q.r && p.g === q.g && p.b === q.b && p.a === q.a;
  });
}

export function samePalettes(x: ResolvedTheme, y: ResolvedTheme): boolean {
  return samePalette(x.light, y.light) && samePalette(x.dark, y.dark);
}

export function sameColors(a: ThemeFile, b: ThemeFile): boolean {
  try {
    return samePalettes(resolveTheme(a), resolveTheme(b));
  } catch {
    return false;
  }
}

const SPACE = /^\p{White_Space}$/u;

export function boardTrim(text: string): string {
  let start = 0;
  let end = text.length;
  while (start < end && SPACE.test(text[start]!)) start += 1;
  while (end > start && SPACE.test(text[end - 1]!)) end -= 1;
  return text.slice(start, end);
}
