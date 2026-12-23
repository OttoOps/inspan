import { describe, expect, it } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card } from "../test/fixtures";
import { minsAgo, NOW, ticket, worker } from "../test/tickets";
import { feedKey, type FeedEntry } from "./activity";
import { digest, sinceOf } from "./digest";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { FlowView } from "../api/generated/FlowView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { Movement } from "./movement";
import type { LaneKind } from "./lanes";
import { threadLinks } from "./movement";
import { mergesSince, sameItem } from "./lanes";
import { buildActivityStory, entryTone, formatGap, HOUR_MS, mergeNote, transitionText, type ActivityStoryModel, type StoryStep } from "./story";
import { hasFailed, ticketsOf, type Ticket } from "./tickets";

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

const STALE = { error: "timeout", since: minsAgo(4) };

const refs = (story: ActivityStoryModel, kind: LaneKind) => story.lanes.find((l) => l.kind === kind)!.items;
const count = (story: ActivityStoryModel) => Object.fromEntries(story.lanes.map((l) => [l.kind, l.items.length]));

function build(opts: { entries: FeedEntry[]; board?: BoardState; flow?: FlowView; failing?: Ticket[]; movement?: Movement | null; held?: FeedEntry[]; lookMinsAgo?: number | null; readMinsAgo?: number; due?: PlacedCard[]; asleep?: string[] }) {
  const board = opts.board ?? boardState({ tree: [ticket(12), ticket(9)], feed: opts.entries as unknown as JsonValue[] });
  const since = opts.lookMinsAgo != null ? sinceOf({ at: NOW - opts.lookMinsAgo * 60_000, through: NOW - (opts.readMinsAgo ?? opts.lookMinsAgo) * 60_000 }, NOW) : sinceOf(null, NOW);
  return buildActivityStory({
    board,
    flow: opts.flow ?? null,
    groups: digest(opts.held ?? opts.entries, new Set(opts.entries.map(feedKey))),
    allFeed: opts.entries,
    tickets: ticketsOf(board.tree),
    failing: opts.failing,
    requests: new Map((opts.due ?? board.cards).map((c) => [c.ticket ?? "", c] as const)),
    due: opts.due ?? board.cards,
    asleep: new Set(opts.asleep),
    movement: opts.movement ?? null,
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

  it("puts a blocker at its latest update and keeps when it began", () => {
    const entries = [ev("m2", "widgets#12", "th-12", "Bulk write refused", 2)];
    const board = boardState({ tree: [ticket(12)], cards: [card({ id: "c1", ticket: "th-12", kind: "blocker", at: minsAgo(50), options: ["retry", "drop"] })] });
    const [it] = refs(build({ entries, board }), "fail");
    expect(it).toMatchObject({ at: Date.parse(minsAgo(2)), from: Date.parse(minsAgo(50)), began: "blocker", said: "blocker, 50m ago, last update 2m ago" });
  });

  it("does not call the board sound beside a failing pull request or an update that says refused", () => {
    const quiet = (over: object) => build({ entries: [], board: boardState({ tree: [ticket(12, over)] }) }).sound;
    const pull = (checks: string) => ({ url: "https://github.com/acme/widgets/pull/81", number: 81, state: "open", readiness: { checks, isDraft: false, mergeStateStatus: "CLEAN", reviewDecision: "" } });
    expect(quiet({ pr: pull("passing") })).toBe(true);
    expect(quiet({ pr: pull("failing") })).toBe(false);
    expect(quiet({ status: "running", workers: [{ label: "w", status: "running", pr: pull("failing") }] })).toBe(false);
    expect(quiet({ workers: [{ label: "w", status: "done", done: true, pr: pull("failing") }] })).toBe(false);
    const facts = (over: object) => ({ ...pull("passing"), readiness: { ...pull("passing").readiness, ...over } });
    expect(quiet({ pr: facts({ isDraft: true, checks: "failing" }) })).toBe(false);
    expect(quiet({ pr: facts({ checks: "pending", mergeStateStatus: "DIRTY" }) })).toBe(false);
    expect(quiet({ pr: { ...pull("failing"), state: "merged" } })).toBe(true);
    expect(quiet({ pr: { ...pull("failing"), state: "queued" } })).toBe(false);
    expect(quiet({ pr: { ...pull("passing"), state: "queued" } })).toBe(true);
    expect(quiet({ status: "running", workers: [{ label: "w", status: "running", pr: pull("passing"), otherPrs: [pull("failing")] }] })).toBe(false);
    expect(quiet({ status: "done", done: true, latest: { head: "Cleanup failed", iso: minsAgo(50) } })).toBe(false);
    expect(quiet({ status: "done", done: true, latest: { head: "Cleanup finished", iso: minsAgo(50) } })).toBe(true);
    const loose = (checks: string) => build({ entries: [], board: boardState({ tree: [], loosePrs: [pull(checks)] as unknown as JsonValue[] }) }).sound;
    expect([loose("passing"), loose("failing")]).toEqual([true, false]);
    expect(quiet({ latest: { head: "Import failed on the last chunk", iso: minsAgo(50) } })).toBe(false);
    expect(build({ entries: [ev("m1", "widgets#12", "th-12", "Bulk write refused", 2)], board: boardState({ tree: [ticket(12, { status: "running" })] }) }).sound).toBe(false);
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

  it("keeps two repositories' merges apart whichever way a bare number arrives", () => {
    const bare = (mins: number) => ({ ...ev("f1", "loose", null, "Merged #81 by squash.", mins), repo: undefined });
    const named = [ev("f2", "widgets#9", "th-9", "Merged acme/widgets#81 after review.", 20), ev("f3", "ledger#4", "th-4", "Merged acme/ledger#81 after review.", 10)];
    for (const mins of [30, 15, 5]) expect(refs(build({ entries: [bare(mins), ...named] }), "done").map((i) => i.ref)).toEqual(["ledger#81", "widgets#81"]);
  });

  it("leaves a short merge note open when two of the ticket's pull requests fit it", () => {
    const events = ["alpha", "beta"].map((owner, i) => ({ id: owner, kind: "merge" as const, observedAt: new Date(NOW - (20 + i) * 60_000).toISOString(), pr: { url: `https://github.com/${owner}/gizmo/pull/81`, reference: `${owner}/gizmo#81` }, tickets: [] }) as unknown as HistoryEvent);
    const feed = [{ ...ev("f1", "gizmo#4", "th-4", "Merged gizmo#81", 5), repo: undefined }];
    const urls = events.map((e) => ({ url: e.pr!.url, number: 81 }));
    for (const otherPrs of [urls, [...urls].reverse()]) {
      const merges = mergesSince({ events, feed, tickets: [ticket(4, { otherPrs })] as unknown as Ticket[], from: 0, now: NOW });
      expect(merges.map((m) => [m.pr?.repo, m.notes.length])).toEqual([["alpha/gizmo", 0], ["beta/gizmo", 0]]);
    }
  });

  it("does not count a merge again when its note arrives after the last look", () => {
    const entries = [ev("f1", "widgets#12", "th-12", "Merged [[pr:acme/widgets#99]] at [[commit:f1023ce]] (rebase)", 5)];
    const story = build({ entries, movement: moved([{ id: "m", kind: "merge", mins: 30, thread: "th-12", pr: 99 }]), lookMinsAgo: 10 });
    expect(count(story)).toMatchObject({ done: 0 });
    expect(story.visitAt).toBe(NOW - 10 * 60_000);
  });

  it("counts a GitLab merge once, and a note without a repository under its ticket's", () => {
    const entries = [
      ev("f1", "widgets#12", "th-12", "Merged group/gizmo!48 by squash.", 16),
      { ...ev("f2", "widgets#9", "th-9", "Merged #81 by squash.", 12), repo: undefined },
      ev("f3", "widgets#9", "th-9", "Merged acme/widgets#81 after review.", 4),
    ];
    const movement = moved([{ id: "m", kind: "merge", mins: 20, thread: "th-12", pr: 48 }]);
    Object.assign(movement.events[0]!.pr!, { forge: "gitlab", repo: "gitlab.acme.example/group/gizmo", reference: "gitlab.acme.example/group/gizmo#48", url: "https://gitlab.acme.example/group/gizmo/-/merge_requests/48" });
    const story = build({ entries, movement });
    expect(refs(story, "done").map((i) => [i.ref, i.said])).toEqual([
      ["widgets#81", "reported 12m ago"],
      ["gizmo#48", "20m ago"],
    ]);
  });

  it("lists every failure it knows of and says only when it was last heard from", () => {
    const board = boardState({
      tree: [ticket(9, { status: "failed", lastProgressAt: minsAgo(30) }), ticket(10, { status: "stuck", thread: undefined, launchId: "l-1", lastProgressAt: null, upAt: undefined }), ticket(11, { status: "stuck", thread: undefined, launchId: "l-2", lastProgressAt: null, upAt: undefined })],
      cards: [card({ id: "g1", ticket: "th-9", kind: "gate", at: minsAgo(3) })],
      feed: [],
    });
    const story = build({ entries: [], board, failing: ticketsOf(board.tree) });
    expect(refs(story, "fail").map((i) => [i.ref, i.said]).sort()).toEqual([
      ["widgets#10", "stuck"],
      ["widgets#11", "stuck"],
      ["widgets#9", "failed, last update 30m ago"],
    ]);
    expect(refs(story, "need").map((i) => i.ref)).toEqual(["widgets#9"]);
    expect(story.sound).toBe(false);
  });

  it("calls a ticket broken when one of its workers failed, whatever else it asks", () => {
    const board = boardState({ tree: [ticket(12, { status: "running", workers: [worker("w1", { status: "failed" })] })], cards: [card({ id: "q", ticket: "th-12", kind: "question", at: minsAgo(4) })] });
    const story = build({ entries: [], board, failing: ticketsOf(board.tree).filter(hasFailed) });
    expect(count(story)).toMatchObject({ fail: 1, need: 1 });
    expect(story.sound).toBe(false);
  });

  it("keeps a refused push broken until a push of that branch lands", () => {
    const note = (handle: string, mins: number, head: string): FeedEntry => ({ handle, label: "board", head, iso: minsAgo(mins) });
    const at = "acme/widgets branch fix/x at abc123 as @sam.";
    const rejected = note("r", 50, `GitHub push rejected. ${at} The remote refused it.`);
    const story = build({ entries: [note("m", 20, "Moved widgets#9 from worker-1 to th-x on worker-2 (load)"), rejected] });
    expect(refs(story, "fail")).toMatchObject([{ title: "GitHub push rejected", ref: "", said: "50m ago", from: null, row: "m" }]);
    expect(story.sound).toBe(false);
    const other = build({ entries: [note("c", 2, "GitHub push confirmed. acme/widgets branch fix/y at abc123 as @sam."), rejected] });
    expect(count(other)).toMatchObject({ fail: 1 });
    const going = build({ entries: [note("p", 2, `GitHub push in progress. ${at}`), rejected] });
    expect(count(going)).toMatchObject({ fail: 1 });
    expect(going.sound).toBe(false);
    const stopped = build({ entries: [note("s", 2, `GitHub push stopped before sending. ${at} The request or its approval is no longer valid.`), rejected] });
    expect(count(stopped)).toMatchObject({ fail: 1 });
    expect(stopped.sound).toBe(false);
    const landed = build({ entries: [note("c", 2, `GitHub push confirmed. ${at}`), rejected] });
    expect(count(landed)).toMatchObject({ fail: 0 });
    expect(landed.sound).toBe(true);
  });

  it("counts two refused pushes as two updates, though the feed folds them into one row", () => {
    const refused = (handle: string, branch: string, mins: number): FeedEntry => ({ handle, label: "board", head: `GitHub push rejected. acme/widgets branch ${branch} at abc123 as @sam. Git refused the update.`, iso: minsAgo(mins) });
    const story = build({ entries: [refused("b", "fix/y", 2), refused("a", "fix/x", 4)] });
    expect(story.rows.size).toBe(1);
    expect(count(story)).toMatchObject({ fail: 2 });
    expect(story.headline).toBe("2 updates");
  });

  it("keeps one identity for a broken ticket through its next update and after its row leaves", () => {
    const board = boardState({ tree: [ticket(12, { status: "failed" })] });
    const failing = ticketsOf(board.tree);
    const first = ev("m1", "widgets#12", "th-12", "Import failed", 9);
    const ids = [[first], [ev("m2", "widgets#12", "th-12", "Import failed again", 1), first], []].map((entries) => refs(build({ entries, board, failing }), "fail").map((i) => i.id));
    expect(ids).toEqual([["ticket:th-12"], ["ticket:th-12"], ["ticket:th-12"]]);
  });

  it("counts a failure that waits behind the held feed", () => {
    const old = ev("m1", "gizmo#4", "th-4", "Tests passed", 9);
    const story = build({ entries: [ev("m2", "gizmo#7", "th-7", "Import crashed", 1), old], held: [old] });
    expect(refs(story, "fail")).toMatchObject([{ said: "crashed 1m ago", row: null }]);
    expect(story.sound).toBe(false);
    expect(build({ entries: [ev("m3", "gizmo#7", "th-7", "Import finished", 0), ev("m2", "gizmo#7", "th-7", "Import crashed", 1)] }).sound).toBe(true);
  });

  it("keeps a full record exact while its snapshot ages", () => {
    const old = moved([{ id: "m", kind: "merge", mins: 8, thread: "th-12", pr: 99 }], { asOf: NOW - 6 * 60_000, from: NOW - HOUR_MS + 1000 });
    expect(build({ entries: [], movement: old }).lanes.every((l) => !l.atLeast)).toBe(true);
    expect(build({ entries: [], movement: old, lookMinsAgo: 180 }).lanes.filter((l) => l.atLeast).map((l) => l.kind)).toEqual(["done", "start"]);
    expect(build({ entries: [], movement: moved([]), lookMinsAgo: 60.5 }).lanes[1]!.atLeast).toBe(true);
    expect(build({ entries: [], movement: moved([]), lookMinsAgo: 59 }).lanes[1]!.atLeast).toBe(false);
  });

  it("does not say nothing is new beside an ask raised since the last look", () => {
    const board = (mins: number) => boardState({ tree: [ticket(12)], cards: [card({ id: "q", ticket: "th-12", kind: "question", at: minsAgo(mins) })] });
    const entries = [ev("m1", "widgets#12", "th-12", "Tests passed", 40)];
    expect(build({ entries, board: board(5), lookMinsAgo: 20 }).headline).toBe("1 ticket changed");
    expect(build({ entries, board: board(30), lookMinsAgo: 20 }).headline).toBe("Nothing new");
  });

  it("keeps one identity for a merge whether a note or the record tells it", () => {
    const entries = [ev("f1", "widgets#12", "th-12", "Merged acme/widgets#99 by squash.", 5)];
    const [said] = refs(build({ entries }), "done");
    const [told] = refs(build({ entries, movement: moved([{ id: "m", kind: "merge", mins: 5, thread: "th-12", pr: 99 }]) }), "done");
    expect([said!.id, told!.id]).toEqual(["note:f1", "merge:m"]);
    expect(sameItem(said!, told!)).toBe(true);
  });

  it("keeps the feed row of a merge when the record names no ticket for it", () => {
    const entries = [ev("f1", "gizmo#4", null, "Merged acme/widgets#99 by squash.", 5)];
    const movement = moved([{ id: "m", kind: "merge", mins: 5, thread: "th-4", pr: 99 }]);
    movement.events[0]!.tickets = [];
    const story = build({ entries, movement });
    expect(refs(story, "done")).toMatchObject([{ id: "merge:m", row: "f1" }]);
    expect(story.headline).toBe("1 update");
  });

  it("does not take a note for the same merge once it resolves to another forge", () => {
    const entries = [ev("f1", "widgets#12", "th-12", "Merged acme/widgets#99 by squash.", 5)];
    const of = (url: string) => refs(build({ entries, board: boardState({ tree: [ticket(12, { pr: { url, number: 99, state: "merged" } })] }) }), "done")[0]!;
    const [hub, lab] = [of("https://github.com/acme/widgets/pull/99"), of("https://gitlab.acme.example/acme/widgets/-/merge_requests/99")];
    expect(hub.id).toBe(lab.id);
    expect(sameItem(hub, lab)).toBe(false);
  });

  it("counts two merges that share a path and a number on two forges, each with its own link", () => {
    const entries = [ev("f1", "widgets#12", "th-12", "Merged gitlab.other.example/acme/widgets!99 by squash.", 5)];
    const mine = { url: "https://github.com/acme/widgets/pull/99", number: 99, state: "merged", repository: "acme/widgets" };
    const story = build({ entries, board: boardState({ tree: [ticket(12, { pr: mine })] }), movement: moved([{ id: "m", kind: "merge", mins: 8, thread: "th-12", pr: 99 }]) });
    expect(refs(story, "done").map((i) => i.id)).toEqual(["note:f1", "merge:m"]);
    expect(refs(story, "done")[0]!.href).toBeNull();
  });

  it("does not count a snoozed blocker as broken", () => {
    const blocker = card({ id: "c1", ticket: "th-12", kind: "blocker", at: minsAgo(20) });
    const entries = [ev("m1", "widgets#12", "th-12", "Waiting for a decision", 6)];
    const board = boardState({ tree: [ticket(12)], cards: [blocker] });
    const story = build({ entries, board, due: [], asleep: ["th-12"] });
    expect(count(story)).toMatchObject({ fail: 0, need: 0 });
    expect(story.rows.get("m1")).toMatchObject({ word: "snoozed", tone: "move" });
    const question = card({ id: "q", ticket: "th-12", kind: "question", at: minsAgo(4) });
    const both = build({ entries, board: boardState({ tree: [ticket(12)], cards: [blocker, question] }), due: [question], asleep: ["th-12"] });
    expect(count(both)).toMatchObject({ fail: 0, need: 1 });
    expect(both.rows.get("m1")).toMatchObject({ word: "needs you", tone: "need" });
  });

  it("matches a board note to the ticket it names and to no other", () => {
    const note = (head: string): FeedEntry => ({ handle: "mv", label: "board", head, iso: minsAgo(4) });
    const row = (head: string) => build({ entries: [note(head)] }).rows.get("mv")!;
    expect(row("Moved widgets#12 from worker-1 to th-x on worker-2 (load)").ticket).toBe("th-12");
    expect(row("Moved widgets#12 resolver from worker-1 to th-x on worker-2 (load)")).toMatchObject({ ticket: null, title: "", ref: "widgets#12 resolver" });
    const gone = { ...ev("g1", "widgets#12", "th-gone", "Tests passed", 3), ticketLabel: "widgets#12" };
    expect(build({ entries: [gone] }).rows.get("g1")!.ref).toBe("widgets#12");
    expect(build({ entries: [gone] }).rows.get("g1")!.ticket).toBe("th-gone");
  });

  it("draws the last look at the visit, not at the newest update it covered", () => {
    const movement = moved([
      { id: "m", kind: "merge", mins: 25, thread: "th-12", pr: 99 },
      { id: "s", kind: "start", mins: 5, thread: "th-9" },
    ]);
    const story = build({ entries: [], movement, lookMinsAgo: 10, readMinsAgo: 40 });
    expect(story.visitAt).toBe(NOW - 10 * 60_000);
    expect(count(story)).toMatchObject({ done: 0, start: 1 });
  });

  it("counts a merge or a start as a change when no update mentions it", () => {
    const movement = moved([
      { id: "m", kind: "merge", mins: 5, thread: "th-12", pr: 99 },
      { id: "s", kind: "start", mins: 4, thread: "th-9" },
    ]);
    expect(build({ entries: [], movement }).headline).toBe("2 tickets changed");
    expect(build({ entries: [], movement, lookMinsAgo: 2 }).headline).toBe("Nothing new");
    expect(build({ entries: [ev("n1", "board", null, "Disk is nearly full", 3)] }).headline).toBe("1 update");
    expect(build({ entries: [ev("n1", "board", null, "Backup failed", 3)] }).headline).toBe("1 update");
  });

  it("makes no live claim from a status it could not refresh", () => {
    const entries = [ev("m1", "widgets#12", "th-12", "Import failed once", 5)];
    const at = (over: object) => build({ entries, board: boardState({ tree: [ticket(12, { status: "running", ...over })] }) });
    expect(at({}).rows.get("m1")!.liveNote).toBe("Running now");
    expect(at({ statusStale: STALE }).rows.get("m1")!.liveNote).toBeNull();
    expect(at({ status: "idle", workers: [worker("w1", { status: "running", statusStale: STALE })] }).rows.get("m1")!.liveNote).toBeNull();
    expect(build({ entries: [], board: boardState({ tree: [ticket(12, { status: "running", statusStale: STALE })] }) }).sound).toBe(false);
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
    expect(transitionText([step("Queued", 187), step("Refused", 2)])).toBe("Queued → Refused in 3h 5m");
    expect(transitionText([step("In review", 33), step("In review", 6)])).toBe("In review for 27m");
    expect(transitionText([step("Launched", 5), step("Testing", 5)])).toBe("Launched → Testing in <1m");
    expect(transitionText([step("Review", 20), step("Testing", 12), step("Review", 6)])).toBe("Review again after 14m");
  });
});
