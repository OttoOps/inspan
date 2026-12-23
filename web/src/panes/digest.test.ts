import { describe, expect, it } from "vitest";
import { feedKey, type FeedEntry } from "./activity";
import { digest, isFresh, isRoutine, pushLanded, pushOf, routineText, sinceOf } from "./digest";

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

  it("reads which branch a push note is about and whether it landed", () => {
    const at = "acme/widgets branch fix/x at abc123 as @sam.";
    expect(pushOf(board(`GitHub push rejected. ${at} The remote refused it.`))).toBe("acme/widgets branch fix/x");
    expect(pushOf(board(`GitHub push unconfirmed. Check the remote before doing anything else. ${at}`))).toBe("acme/widgets branch fix/x");
    expect(pushOf(board("Moved widgets#4 from a to b"))).toBeNull();
    const landed = ["GitHub push confirmed", "The branch already pointed to the reviewed commit. Inspan made no update", "GitHub push rejected", "GitHub push in progress"].map((said) => pushLanded(board(`${said}. ${at}`)));
    expect(landed).toEqual([true, true, false, false]);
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
});
