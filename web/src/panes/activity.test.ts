import { describe, expect, it } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState } from "../test/fixtures";
import { ticket } from "../test/tickets";
import { canSettleAll, eventLine, feedGroups, feedHead, feedKey, holdFeed, holdList, movedNote, settledItems, whoOf, type FeedEntry } from "./activity";
import { ticketsOf } from "./tickets";

const ev = (handle: string, label: string, ticket: string | null, head = `${handle} happened`): FeedEntry => ({
  handle,
  label,
  ticket,
  head,
  iso: "2026-12-01T10:00:00Z",
  kind: "note",
});

describe("feedGroups", () => {
  it("collapses consecutive events from one sender on one ticket", () => {
    const g = feedGroups([ev("m3", "widgets#12 PR 1/2", "th-12"), ev("m2", "widgets#12 PR 1/2", "th-12"), ev("m1", "widgets#9", "th-9"), ev("m0", "widgets#12 PR 1/2", "th-12")]);
    expect(g.map((x) => [x.key, x.rows.length])).toEqual([
      ["m3", 2],
      ["m1", 1],
      ["m0", 1],
    ]);
  });

  it("keys events without a handle by time, sender and text", () => {
    expect(feedKey({ iso: "t", label: "a", head: "b" })).toBe("tab");
  });
});

describe("whoOf and feedHead", () => {
  const pool = ticketsOf([ticket(12)]);

  it("names the ticket and the sender under it", () => {
    expect(whoOf({ label: "widgets#12 PR 1/2", ticketLabel: "widgets#12" }, pool)).toEqual({ ticket: "widgets#12", sub: "PR 1/2" });
    expect(whoOf({ label: "#12 PR 2/2" }, pool)).toEqual({ ticket: "widgets#12", sub: "PR 2/2" });
    expect(whoOf({ label: "watcher" }, pool)).toEqual({ ticket: "watcher", sub: "" });
  });

  it("summarizes only board transfers with distinct endpoints", () => {
    const moved = ev("m", "board", null, "Moved import staging from agent-a to new-thread on agent-b (weighted pool)");
    expect(movedNote(moved)).toEqual({ item: "import staging", update: "Moved · agent-a → agent-b" });
    expect(movedNote({ ...moved, ticket: "th-2" })).toBeNull();
    expect(movedNote({ ...moved, label: "agent" })).toBeNull();
    expect(movedNote({ ...moved, head: "Moved #4 from a to b on a (replacement)" })).toBeNull();
    expect(movedNote({ ...moved, head: "Moved files from a to b" })).toBeNull();
  });

  it("keeps a confirmed merge method, commit and PR and a launch's model and actual instance", () => {
    const merge = "Merged [[pr:widgets#81]] at [[commit:f1023ce]] (squash, head `acd241326138`): https://github.com/acme/widgets/pull/81";
    expect(eventLine(feedHead(merge, ""))).toBe("Merged [[pr:widgets#81]] · [[commit:f1023ce]] · squash");
    expect(eventLine(feedHead(merge.replace("pull/81", "pull/82"), ""))).toBeNull();
    expect(eventLine(feedHead(merge + " with problems", ""))).toBeNull();
    const launch = "**PR 2 worker launched:** medium-v3, effort high on `agent-5`. As planned.";
    expect(eventLine(feedHead(launch, ""))).toBe("PR 2 launched · agent-5 · medium-v3 · high effort");
    expect(eventLine(feedHead(launch.replace("As planned.", "Waiting for a seat."), ""))).toBeNull();
    expect(eventLine(feedHead(launch + " Failed to attach the worker.", ""))).toBeNull();
  });

  it("drops the sender's PR prefix and long SHAs from the line, and keeps its board tokens", () => {
    expect(feedHead("PR 1/2 opened [[pr:widgets#81]] at head d4db97c0123abcd", "PR 1/2")).toBe("Opened [[pr:widgets#81]] at head d4db97c");
  });
});

describe("holdFeed", () => {
  const a = ev("m1", "w", "t");
  const b = ev("m2", "x", "u");
  const c = ev("m3", "x", "u");

  it("shows everything at the live edge", () => {
    const h = holdFeed(feedGroups([b, a]), feedGroups([a]), true);
    expect(h.groups.map((g) => g.key)).toEqual(["m2", "m1"]);
    expect(h.held).toBe(0);
  });

  it("keeps the shown groups as they were away from the live edge and counts what is new", () => {
    const first = holdFeed(feedGroups([b, a]), null, false).groups;
    const later = holdFeed(feedGroups([c, b, a]), first, false);
    expect(later.groups.map((g) => [g.key, g.rows.length])).toEqual([
      ["m2", 1],
      ["m1", 1],
    ]);
    expect(later.held).toBe(1);
    const fresh = holdFeed(feedGroups([ev("m4", "y", "v"), b, a]), first, false);
    expect(fresh.groups.map((g) => g.key)).toEqual(["m2", "m1"]);
    expect(fresh.held).toBe(1);
  });

  it("keeps a shown row that rolls out of the server's window while held", () => {
    const first = holdFeed(feedGroups([a]), null, false).groups;
    const rolled = holdFeed(feedGroups([b]), first, false);
    expect(rolled.groups.map((g) => g.key)).toEqual(["m1"]);
    expect(rolled.held).toBe(1);
    expect(holdFeed(feedGroups([b]), first, true).groups.map((g) => g.key)).toEqual(["m2"]);
  });

  it("shows fresh text for a row it keeps", () => {
    const first = holdFeed(feedGroups([a]), null, false).groups;
    const edited = holdFeed(feedGroups([{ ...a, head: "new words" }]), first, false);
    expect(edited.groups[0]?.rows[0]?.head).toBe("new words");
  });
});

describe("holdList", () => {
  const key = (s: string) => s;
  it("holds additions away from the live edge and drops removed items", () => {
    expect(holdList(["c", "a"], ["a", "b"], false, key)).toEqual({ shown: ["a"], held: 1 });
    expect(holdList(["c", "a"], ["a", "b"], true, key)).toEqual({ shown: ["c", "a"], held: 0 });
    expect(holdList(["c"], [], false, key)).toEqual({ shown: ["c"], held: 0 });
  });
});

describe("settled archive", () => {
  const board = boardState({
    tree: [ticket(1, { done: true }), ticket(2)],
    asks: [{ id: "a1", question: "Why?", status: "answered" }] as unknown as JsonValue[],
    settled: {
      tickets: [ticket(5, { link: "https://example.test/t/5" })],
      asks: [{ id: "a2", question: "How do I deploy?", answer: "Use the tag." }] as unknown as JsonValue[],
    },
  });

  it("lists settled tickets before asks and searches labels, links, questions and answers", () => {
    expect(settledItems(board, "").map((i) => i.key)).toEqual(["t:th-5", "a:a2"]);
    expect(settledItems(board, "TAG").map((i) => i.key)).toEqual(["a:a2"]);
    expect(settledItems(board, "example.test").map((i) => i.key)).toEqual(["t:th-5"]);
  });

  it("offers Settle all done for finished tickets or closed questions", () => {
    expect(canSettleAll(board)).toBe(true);
    expect(canSettleAll(boardState({ tree: [ticket(2)] }))).toBe(false);
    const counts = boardState().counts;
    expect(canSettleAll(boardState({ counts: { ...counts, closedAsks: 1 } }))).toBe(true);
    expect(canSettleAll(boardState({ asks: [{ id: "a", question: "q", status: "running" }] as unknown as JsonValue[] }))).toBe(false);
  });

  it("offers Settle all done for a closed question older than the shown ones", () => {
    const open = Array.from({ length: 8 }, (_, n) => ({ id: `q${n + 2}`, question: "q", status: "running" }));
    const counts = { ...boardState().counts, closedAsks: 1 };
    expect(canSettleAll(boardState({ asks: open as unknown as JsonValue[], counts }))).toBe(true);
  });

  it("falls back to the listed questions when the service sends no closedAsks count", () => {
    const { closedAsks: _, ...counts } = boardState().counts;
    const asks = [{ id: "a", question: "q", status: "failed" }] as unknown as JsonValue[];
    expect(canSettleAll(boardState({ asks, counts: counts as BoardState["counts"] }))).toBe(true);
    expect(canSettleAll(boardState({ counts: counts as BoardState["counts"] }))).toBe(false);
  });
});
