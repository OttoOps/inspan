import { describe, expect, it } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card } from "../test/fixtures";
import { minsAgo, NOW, ticket } from "../test/tickets";
import { feedKey, type FeedEntry } from "./activity";
import { digest, movedSince, sinceOf } from "./digest";
import type { FlowView } from "../api/generated/FlowView";
import type { Movement } from "./movement";
import type { LaneKind } from "./lanes";
import { threadLinks } from "./movement";
import { buildActivityStory, entryTone, formatGap, HOUR_MS, mergeNote, transitionText, type ActivityStoryModel, type StoryStep } from "./story";
import { ticketsOf, type Ticket } from "./tickets";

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

const refs = (story: ActivityStoryModel, kind: LaneKind) => story.lanes.find((l) => l.kind === kind)!.items;
const count = (story: ActivityStoryModel) => Object.fromEntries(story.lanes.map((l) => [l.kind, l.items.length]));

function build(opts: { entries: FeedEntry[]; board?: BoardState; flow?: FlowView; failing?: Ticket[]; movement?: Movement | null; lookMinsAgo?: number | null }) {
  const board = opts.board ?? boardState({ tree: [ticket(12), ticket(9)], feed: opts.entries as unknown as JsonValue[] });
  const since = opts.lookMinsAgo != null ? sinceOf({ at: NOW - opts.lookMinsAgo * 60_000, through: NOW - opts.lookMinsAgo * 60_000 }, NOW) : sinceOf(null, NOW);
  return buildActivityStory({
    board,
    flow: opts.flow ?? null,
    groups: digest(opts.entries, new Set(opts.entries.map(feedKey))),
    allFeed: opts.entries,
    tickets: ticketsOf(board.tree),
    failing: opts.failing,
    requests: new Map(board.cards.map((c) => [c.ticket ?? "", c] as const)),
    due: board.cards,
    asleep: new Set(),
    movement: opts.movement ?? null,
    moves: movedSince(opts.movement ?? null, since),
    links: threadLinks(board),
    since,
    now: NOW,
  });
}

function moved(events: { id: string; kind: "merge" | "start"; mins: number; thread: string; pr?: number; repo?: string }[], over: Partial<Movement> = {}): Movement {
  const of = (kind: "merge" | "start") => events.filter((e) => e.kind === kind).length;
  return {
    state: "moved",
    from: NOW - HOUR_MS,
    asOf: NOW,
    gaps: [],
    offline: null,
    merges: { exact: true, count: of("merge") },
    starts: { exact: true, count: of("start") },
    events: events.map((e) => ({
      id: e.id,
      kind: e.kind,
      observedAt: minsAgo(e.mins),
      mergedAt: null,
      tickets: [{ thread: e.thread, label: e.thread.replace("th-", "widgets#"), missing: false }],
      pr: e.pr ? { forge: "github", repo: e.repo ?? "acme/widgets", number: e.pr, reference: `${e.repo ?? "acme/widgets"}#${e.pr}`, url: `https://github.com/${e.repo ?? "acme/widgets"}/pull/${e.pr}` } : null,
    })),
    ...over,
  } as unknown as Movement;
}

describe("story model", () => {
  it("marks a break only when nothing happened on the board during it", () => {
    const entries = [
      ev("a2", "widgets#12", "th-12", "All checks passed", 5),
      ev("b1", "widgets#9", "th-9", "Launched worker", 35),
      ev("a1", "widgets#12", "th-12", "Queued", 20),
    ];
    expect(build({ entries }).rows.get("b1")!.gapBefore).toBeNull();
    const quiet = [ev("a2", "widgets#12", "th-12", "All checks passed", 5), ev("b1", "widgets#9", "th-9", "Launched worker", 42)];
    expect(build({ entries: quiet }).rows.get("b1")?.gapBefore?.label).toBe("37m quiet");
    expect(formatGap(10 * 60_000)).toBeNull();
  });

  it("stitches a ticket's updates into one path and counts its open blocker once", () => {
    const entries = [ev("m2", "widgets#12", "th-12", "Bulk write refused", 2, "testing"), ev("m1", "widgets#12", "th-12", "Reindex queued.", 180)];
    const board = boardState({
      tree: [ticket(12)],
      cards: [card({ id: "c1", ticket: "th-12", kind: "blocker", at: minsAgo(2), options: ["retry", "drop"] })],
      feed: entries as unknown as JsonValue[],
    });
    const story = build({ entries, board, failing: ticketsOf(board.tree) });
    const row = story.rows.get("m2")!;
    expect(row.tone).toBe("fail");
    expect(row.steps.map((s) => s.label)).toEqual(["Queued", "Refused"]);
    expect(count(story)).toEqual({ fail: 1, done: 0, need: 0, start: 0 });
    expect(refs(story, "fail")[0]).toMatchObject({ row: "m2", ref: "widgets#12", said: "blocker, 2m ago" });
    expect(story.sound).toBe(false);
    expect(story.lastLifeAt).toBe(Date.parse(minsAgo(2)));
  });

  it("puts a failing ticket in the Broken lane when the feed never mentions it", () => {
    const board = boardState({ tree: [ticket(9)], feed: [] });
    const story = build({ entries: [], board, failing: ticketsOf(board.tree) });
    expect(refs(story, "fail").map((i) => i.ref)).toEqual(["widgets#9"]);
    expect(story.sound).toBe(false);
    expect(build({ entries: [], board }).sound).toBe(true);
  });

  it("counts a merge once whether the board or a note reports it", () => {
    const entries = [
      ev("f1", "widgets#12", "th-12", "Merged [[pr:acme/widgets#99]] at [[commit:f1023ce]] (rebase, head abc1234): #99", 16),
      ev("f2", "widgets#9", "th-9", "Merged acme/widgets#81 after review.", 30),
      ev("f3", "widgets#9", "th-9", "Merged #81 by squash.", 29),
      ev("f4", "widgets#9", "th-9", "Merged origin/main into the branch", 5),
      ev("f5", "gizmo#4", "th-4", "Merged other/widgets#99 at last.", 8),
    ];
    const movement = moved([
      { id: "m", kind: "merge", mins: 20, thread: "th-12", pr: 99 },
      { id: "s", kind: "start", mins: 5, thread: "th-9" },
    ]);
    const story = build({ entries, movement });
    expect(count(story)).toMatchObject({ done: 3, start: 1 });
    expect(refs(story, "done").map((i) => [i.ref, i.said])).toEqual([
      ["widgets#99", "reported 8m ago"],
      ["widgets#99", "20m ago"],
      ["widgets#81", "reported 30m ago"],
    ]);
    expect(story.lanes.every((l) => !l.atLeast)).toBe(true);
  });

  it("does not count a merge again when its note arrives after the last look", () => {
    const entries = [ev("f1", "widgets#12", "th-12", "Merged [[pr:acme/widgets#99]] at [[commit:f1023ce]] (rebase)", 5)];
    const story = build({ entries, movement: moved([{ id: "m", kind: "merge", mins: 30, thread: "th-12", pr: 99 }]), lookMinsAgo: 10 });
    expect(count(story)).toMatchObject({ done: 0 });
    expect(story.visitAt).toBe(NOW - 10 * 60_000);
  });

  it("says at least when the board's record is missing or cut", () => {
    const entries = [ev("f1", "widgets#12", "th-12", "Merged #81 by squash.", 5)];
    const least = (story: ActivityStoryModel) => story.lanes.filter((l) => l.atLeast).map((l) => l.kind);
    expect(least(build({ entries }))).toEqual(["done", "start"]);
    expect(least(build({ entries, movement: moved([], { from: NOW - HOUR_MS / 2 }) }))).toEqual(["done", "start"]);
    expect(least(build({ entries, movement: moved([]) }))).toEqual([]);
  });

  it("names a ticket from the flow graph, and never from another owner's issue", () => {
    const node = (repo: string, number: number, title: string) => ({ repo, number, title, ticket: null });
    const flow = { graph: { nodes: [node("acme/widgets", 40, "Fold branches"), node("other/widgets", 41, "Not ours"), node("acme/gizmo", 7, "Ours"), node("other/gizmo", 7, "Theirs")] } } as unknown as FlowView;
    const at = (handle: string, label: string, repo: string | null) => ({ ...ev(handle, label, null, "Step done", 3), ticketLabel: label, repo });
    const story = build({ entries: [at("a", "widgets#40", "acme/widgets"), at("b", "widgets#41", "acme/widgets"), at("c", "gizmo#7", null), at("d", "widgets#40", null)] as FeedEntry[], flow });
    expect(["a", "b", "c", "d"].map((k) => story.rows.get(k)?.title)).toEqual(["Fold branches", "", "", "Fold branches"]);
  });

  it("leaves a busy feed one row per ticket", () => {
    const many = Array.from({ length: 40 }, (_, i) => ev(`e${i}`, `widgets#${100 + i}`, `th-${100 + i}`, `Update ${i}`, i + 1));
    const story = build({ entries: many });
    expect(story.rows.size).toBe(40);
    expect(story.headline).toBe("40 tickets changed");
    expect(build({ entries: [] }).headline).toBe("Quiet");
  });
});

describe("merge notes", () => {
  it("reads the change, commit and method", () => {
    const of = (head: string) => mergeNote({ head, repo: "acme/widgets" });
    expect(of("Merged [[pr:acme/widgets#81]] at [[commit:80487d8aa]] (rebase, head abc1234): #81")).toEqual({ pr: "acme/widgets#81", commit: "80487d8", method: "rebase" });
    expect(of("Merged widgets#81 by squash.")).toEqual({ pr: "acme/widgets#81", commit: null, method: "squash" });
    expect(of("Merged #81")).toEqual({ pr: "acme/widgets#81", commit: null, method: null });
    expect(of("Merged other/gizmo#4 after review.")?.pr).toBe("other/gizmo#4");
    expect(of("Merged origin/main into the branch")).toBeNull();
    expect(entryTone(ev("a", "widgets#1", null, "Merged origin/main into the branch", 1))).toBe("move");
  });
});

describe("transitionText", () => {
  const step = (label: string, mins: number): StoryStep => ({ key: label, at: Date.parse(minsAgo(mins)), iso: minsAgo(mins), label, tone: "move", source: "feed" });
  it("gives the time between two milestones, not the age of the first", () => {
    expect(transitionText(step("Queued", 187), step("Refused", 2))).toBe("Queued → Refused · 3h 5m");
    expect(transitionText(step("In review", 33), step("In review", 6))).toBe("In review · 27m");
    expect(transitionText(step("Launched", 5), step("Testing", 5))).toBe("Launched → Testing · <1m");
  });
});
