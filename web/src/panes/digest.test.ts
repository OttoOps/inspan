import { describe, expect, it } from "vitest";
import { feedKey, type FeedEntry } from "./activity";
import { digest, isFresh, isRoutine, movedSince, routineText, sinceOf } from "./digest";
import type { Movement } from "./movement";

const NOW = Date.parse("2026-12-21T21:00:00Z");
const iso = (mins: number) => new Date(NOW - mins * 60_000).toISOString();
const ev = (handle: string, ticket: string | null, mins: number, label = ticket ?? "board", head = "note"): FeedEntry => ({ handle, ticket, label, head, kind: "note", iso: iso(mins) });
const keys = (feed: readonly FeedEntry[], base: readonly FeedEntry[]) => digest(feed, new Set(base.map(feedKey))).map((g) => g.rows.map((r) => r.handle));

describe("digest", () => {
  const known = [ev("m5", "a", 5), ev("m4", "b", 6), ev("m3", "a", 7, "a PR 1/2"), ev("m2", "c", 8), ev("m1", "a", 9)];

  it("gives each ticket one row, newest first", () => {
    expect(keys(known, known)).toEqual([["m5", "m3", "m1"], ["m4"], ["m2"]]);
  });

  it("puts an update that arrives while reading on its own row and leaves the rest alone", () => {
    expect(keys([ev("m6", "c", 0), ...known], known)).toEqual([["m6"], ["m5", "m3", "m1"], ["m4"], ["m2"]]);
  });

  it("adds an update to the top row when it is about the same ticket", () => {
    expect(keys([ev("m6", "a", 0), ...known], known)).toEqual([["m6", "m5", "m3", "m1"], ["m4"], ["m2"]]);
  });

  it("does not change the feed it was given", () => {
    const before = JSON.stringify(known);
    keys(known, known);
    expect(JSON.stringify(known)).toBe(before);
  });
});

describe("board log", () => {
  const board = (head: string) => ev(head, null, 1, "board", head);

  it("folds only pushes that went through and launches that started", () => {
    expect(isRoutine(board("GitHub push in progress. acme/widgets branch x at abc."))).toBe(true);
    expect(isRoutine(board("GitHub push confirmed. acme/widgets branch x at abc."))).toBe(true);
    expect(isRoutine(board("Launched widgets#4 on branch `fix/x` to Address review on acme/widgets#4."))).toBe(true);
    for (const what of ["widgets#4", "Board question", "Launch resolver"]) {
      expect(isRoutine(board(`${what} launched on claude-2`)), what).toBe(true);
      expect(isRoutine(board(`${what} launched on claude-2 (weighted)`)), what).toBe(true);
    }
    expect(isRoutine(board("widgets#4 launched on claude-2 but never joined"))).toBe(false);
    for (const head of ["GitHub push rejected. acme/widgets", "GitHub push unconfirmed. Check the remote before doing anything else", "GitHub push stopped before sending", "Exception denied"])
      expect(isRoutine(board(head)), head).toBe(false);
    expect(isRoutine(ev("m1", "a", 1, "board", "GitHub push confirmed. acme/widgets"))).toBe(false);
  });

  it("counts one push for its start and its confirmation", () => {
    const at = "acme/widgets branch x at abc.";
    expect(routineText([board(`GitHub push confirmed. ${at}`), board(`GitHub push in progress. ${at}`), board("Launched widgets#4 on branch `fix/x`")])).toBe("1 push, 1 launch");
  });
});

describe("board log launches", () => {
  const board = (head: string) => ev(head, null, 1, "board", head);

  it("counts launches from a pool", () => {
    expect(routineText([board("widgets#4 launched on claude-2")])).toBe("1 launch");
    expect(routineText([board("Board question launched on claude-2"), board("Board question launched on claude-1 (weighted)")])).toBe("2 launches");
  });

  it("counts a branch launch and a pool launch that reuse one label as two", () => {
    expect(routineText([board("Launched widgets#4 on branch `fix/x` to Address review on acme/widgets#4."), board("widgets#4 launched on claude-2")])).toBe("2 launches");
  });

  it("folds a branch launch whose label was numbered to keep it unique", () => {
    const second = board("Launched widgets#4 (2) on branch `fix/y` to Address review on acme/widgets#4.");
    expect(isRoutine(second)).toBe(true);
    expect(routineText([second])).toBe("1 launch");
  });
});

describe("since the last look", () => {
  it("counts from the newest entry seen, or the last hour on a first visit", () => {
    const [g] = digest([ev("m1", "a", 30)], new Set());
    expect(isFresh(g!, sinceOf({ at: NOW - 60_000, through: NOW - 40 * 60_000 }, NOW))).toBe(true);
    expect(isFresh(g!, sinceOf({ at: NOW - 60_000, through: NOW - 30 * 60_000 }, NOW))).toBe(false);
    expect(isFresh(g!, sinceOf(null, NOW))).toBe(true);
  });

  const move = (id: string, kind: "merge" | "start", mins: number) => ({ id, kind, observedAt: iso(mins), mergedAt: null, pr: null, tickets: [], repo: null, project: null });
  const movement = (over: Partial<Movement> = {}): Movement => ({
    state: "moved",
    from: NOW - 3_600_000,
    asOf: NOW,
    events: [move("m1", "merge", 10), move("s1", "start", 50)],
    merges: { count: 1, exact: true },
    starts: { count: 1, exact: true },
    filtered: false,
    hidden: 0,
    sent: { merge: 1, start: 1 },
    gaps: [],
    offline: null,
    error: null,
    ...over,
  });
  const ids = (m: Movement | null, since: Parameters<typeof movedSince>[1]) => {
    const r = movedSince(m, since);
    return r && [r.merges.length, r.starts.length, r.span];
  };

  it("counts merges and starts since then, and names the window when the look is older than it", () => {
    expect(ids(movement(), { from: NOW - 20 * 60_000, at: NOW - 20 * 60_000 })).toEqual([1, 0, ""]);
    expect(ids(movement(), { from: NOW - 5 * 3_600_000, at: NOW - 5 * 3_600_000 })).toEqual([1, 1, " in the last hour"]);
    expect(ids(movement(), sinceOf(null, NOW))).toEqual([1, 1, ""]);
  });

  it("claims nothing when the history is missing, has gaps or lists only part", () => {
    const since = sinceOf(null, NOW);
    expect(ids(null, since)).toBeNull();
    expect(ids(movement({ state: "unknown" }), since)).toBeNull();
    expect(ids(movement({ offline: NOW }), since)).toBeNull();
    expect(ids(movement({ merges: { count: 9, exact: true } }), since)).toBeNull();
  });
});
