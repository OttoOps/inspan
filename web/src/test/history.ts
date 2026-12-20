import type { DispatchHistory } from "../api/generated/DispatchHistory";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { HistoryTicket } from "../api/generated/HistoryTicket";
import { dispatchHistory } from "./fixtures";
import { NOW } from "./tickets";

export const MIN = 60_000;
export const at = (m: number) => new Date(NOW - m * MIN).toISOString();

export function tix(thread: string, over: Partial<HistoryTicket> = {}): HistoryTicket {
  const n = thread.replace(/\D/g, "");
  return { thread, missing: false, label: `widgets#${n}`, issue: `acme/widgets#${n}`, part: null, initiative: null, done: false, ...over };
}

export function merge(n: number, mins: number, tickets: HistoryTicket[] = [], over: Partial<HistoryEvent> = {}): HistoryEvent {
  return {
    id: `merge:github:acme/widgets#${n}`,
    kind: "merge",
    observedAt: at(mins),
    mergedAt: at(mins + 2),
    pr: { forge: "github", repo: "acme/widgets", number: n, reference: `acme/widgets#${n}`, url: `https://github.com/acme/widgets/pull/${n}` },
    tickets,
    repo: "acme/widgets",
    project: null,
    ...over,
  };
}

export function start(thread: string, mins: number, over: Partial<HistoryTicket> = {}): HistoryEvent {
  return { id: `start:${thread}`, kind: "start", observedAt: at(mins), mergedAt: null, pr: null, tickets: [tix(thread, over)], repo: "acme/widgets", project: null };
}

export function history(events: HistoryEvent[], over: Partial<DispatchHistory> = {}): DispatchHistory {
  const count = (kind: string) => events.filter((e) => e.kind === kind).length;
  return dispatchHistory({
    from: at(60),
    asOf: at(0),
    recordedSince: at(180),
    observedThrough: at(2),
    staleAfter: at(-28),
    merges: { total: count("merge"), shown: count("merge") },
    starts: { total: count("start"), shown: count("start") },
    events,
    ...over,
  });
}
