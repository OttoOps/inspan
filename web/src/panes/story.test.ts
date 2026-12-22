import { describe, expect, it } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card } from "../test/fixtures";
import { minsAgo, NOW, pr, ticket } from "../test/tickets";
import { feedKey, type FeedEntry } from "./activity";
import { digest, movedSince, sinceOf } from "./digest";
import type { Movement } from "./movement";
import { buildActivityStory, formatGap, HOUR_MS, trackX, AXIS_START, AXIS_END } from "./story";
import { ticketsOf } from "./tickets";

const ev = (handle: string, label: string, ticketId: string | null, head: string, mins: number, activity?: string): FeedEntry => ({
  handle,
  label,
  ticket: ticketId,
  ticketLabel: ticketId ? ticketId.replace("th-", "widgets#") : undefined,
  head,
  kind: "note",
  activity: activity ?? null,
  iso: minsAgo(mins),
  at: "12:00",
  repo: "acme/widgets",
});

function build(opts: {
  entries: FeedEntry[];
  board?: BoardState;
  movement?: Movement | null;
  lookMinsAgo?: number | null;
}) {
  const board = opts.board ?? boardState({ tree: [ticket(12), ticket(9)], feed: opts.entries as unknown as JsonValue[] });
  const tickets = ticketsOf(board.tree);
  const groups = digest(opts.entries, new Set(opts.entries.map(feedKey)));
  const since = opts.lookMinsAgo != null
    ? sinceOf({ at: NOW - opts.lookMinsAgo * 60_000, through: NOW - opts.lookMinsAgo * 60_000 }, NOW)
    : sinceOf(null, NOW);
  const moves = movedSince(opts.movement ?? null, since);
  const requests = new Map(board.cards.map((c) => [c.ticket ?? "", c] as const));
  return buildActivityStory({
    board,
    groups,
    allFeed: opts.entries,
    tickets,
    requests,
    asleep: new Set(),
    movement: opts.movement ?? null,
    moves,
    since,
    now: NOW,
    askedCount: board.cards.filter((c) => Date.parse(c.at) > since.from).length,
  });
}

describe("story model", () => {
  it("places older events in the >1h gutter and last-hour events linearly on the axis", () => {
    const start = NOW - HOUR_MS;
    expect(trackX(start - 60_000, start, NOW)).toBeLessThan(AXIS_START);
    expect(trackX(start, start, NOW)).toBe(AXIS_START);
    expect(trackX(NOW, start, NOW)).toBe(AXIS_END);
    expect(trackX(NOW - 30 * 60_000, start, NOW)).toBeCloseTo((AXIS_START + AXIS_END) / 2, 4);
  });

  it("marks a break only when nothing happened on the board during it", () => {
    const entries = [
      ev("a2", "widgets#12", "th-12", "All checks passed", 5),
      ev("b1", "widgets#9", "th-9", "Launched worker", 35),
      ev("a1", "widgets#12", "th-12", "Queued", 20),
    ];
    const story = build({ entries });
    expect(story.rows.get("b1")!.gapBefore).toBeNull();

    const quietEntries = [
      ev("a2", "widgets#12", "th-12", "All checks passed", 5),
      ev("b1", "widgets#9", "th-9", "Launched worker", 42),
    ];
    const quietStory = build({ entries: quietEntries });
    expect(quietStory.rows.get("b1")?.gapBefore?.label).toBe("37m quiet");
  });

  it("stitches a ticket's feed updates and history events into one chronological path", () => {
    const entries = [
      ev("m2", "widgets#12", "th-12", "Bulk write refused", 2, "testing"),
      ev("m1", "widgets#12", "th-12", "Reindex queued.", 180),
    ];
    const board = boardState({
      tree: [ticket(12)],
      cards: [card({ id: "c1", ticket: "th-12", kind: "blocker", at: minsAgo(2), options: ["retry", "drop"] })],
      feed: entries as unknown as JsonValue[],
    });
    const story = build({ entries, board });
    const row = story.rows.get("m2")!;
    expect(row.tone).toBe("fail");
    expect(row.steps.map((s) => [s.label, s.inHour])).toEqual([
      ["Queued", false],
      ["Refused", true],
    ]);
    expect(story.verdict.broken).toBe(1);
    expect(story.verdict.headline).toBe("1 broken");
    expect(story.verdict.lastLifeAt).toBe(Date.parse(minsAgo(2)));
  });

  it("summarizes merges and failures together and tracks last visit coordinate", () => {
    const entries = [
      ev("f1", "widgets#12", "th-12", "Merged [[pr:widgets#81]] at [[commit:f1023ce]] (squash)", 10),
      ev("f2", "widgets#9", "th-9", "Build failed", 4),
    ];
    const board = boardState({
      tree: [ticket(12, { done: true, pr: pr(81, { state: "merged" }) }), ticket(9)],
      cards: [card({ id: "c2", ticket: "th-9", kind: "blocker", at: minsAgo(4), options: ["retry", "drop"] })],
      feed: entries as unknown as JsonValue[],
    });
    const story = build({ entries, board, lookMinsAgo: 20 });
    expect(story.verdict.headline).toBe("1 merged, 1 broken");
    expect(story.visitX).not.toBeNull();
    expect(story.visitX!).toBeGreaterThan(AXIS_START);
    expect(story.visitX!).toBeLessThan(AXIS_END);

    const settled = [ev("f1", "widgets#12", "th-12", "Settled the ticket", 10)];
    const quiet = build({ entries: settled, board: { ...board, cards: [], feed: settled as unknown as JsonValue[] }, lookMinsAgo: 20 });
    expect(quiet.verdict.headline).toBe("1 ticket changed");
  });

  it("handles empty, single-item, and 40-item feeds cleanly", () => {
    const empty = build({ entries: [] });
    expect(empty.verdict.headline).toBe("Quiet");
    expect(empty.dots).toHaveLength(0);

    const many = Array.from({ length: 40 }, (_, i) => ev(`e${i}`, `widgets#${100 + i}`, `th-${100 + i}`, `Update ${i}`, i + 1));
    const dense = build({ entries: many });
    expect(dense.dots.length).toBe(40);
    expect(dense.dots.every((d) => Number.isFinite(d.x) && d.x >= AXIS_START && d.x <= AXIS_END)).toBe(true);
    expect(formatGap(10 * 60_000)).toBeNull();
  });
});
