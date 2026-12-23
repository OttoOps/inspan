import { describe, expect, it } from "vitest";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { LANDED, prChecks, silentAt, stageWord, stalledIn, ticketStage } from "./journey";
import type { Ticket } from "./tickets";

const pr = (verdict: string) => ({ url: "https://github.com/acme/widgets/pull/7", number: 7, state: verdict === "merged" ? "merged" : "open", verdict });

describe("ticket journey", () => {
  it("places a ticket on one of four stages", () => {
    const t = (x: Partial<Ticket>): Ticket => ({ label: "widgets#1", thread: "th-1", status: "running", ...x });
    expect(ticketStage(t({ joined: false, status: "launching" }))).toBe(0);
    expect(ticketStage(t({}))).toBe(1);
    expect(ticketStage(t({ pr: pr("draft") }))).toBe(2);
    expect(ticketStage(t({ workers: [{ pr: pr("ready") }] }))).toBe(3);
    expect(ticketStage(t({ workers: [{ pr: pr("merged") }] }))).toBe(1);
    expect(ticketStage(t({ done: true }))).toBe(LANDED);
    expect(stageWord(2)).toBe("Review");
    expect(stageWord(LANDED)).toBe("Done");
  });

  it("calls a ticket silent only for work that should be moving", () => {
    expect(silentAt(1, "run", 61)).toBe(true);
    expect(silentAt(1, "run", 60)).toBe(false);
    expect(silentAt(0, "launch", 11)).toBe(true);
    expect(silentAt(1, "need", 600)).toBe(false);
    expect(silentAt(1, "fail", 600)).toBe(false);
    expect(silentAt(1, "run", null)).toBe(false);
  });

  it("calls a ticket stalled past the stall threshold, and never one that waits or has a card", () => {
    const now = Date.parse("2026-12-01T12:00:00Z");
    const quiet = (mins: number, over: object = {}) => ({ t: { label: "widgets#1", thread: "th-1", status: "idle", lastProgressAt: new Date(now - mins * 60_000).toISOString() } as Ticket, st: "idle" as const, cards: [] as PlacedCard[], pending: [] as PlacedCard[], snoozed: [] as PlacedCard[], watcher: false, ...over });
    const held = [{ id: "c1" }] as unknown as PlacedCard[];
    expect(stalledIn(quiet(240), now, 240)).toBe(true);
    expect(stalledIn(quiet(239), now, 240)).toBe(false);
    expect(stalledIn(quiet(600, { st: "wait" }), now, 240)).toBe(false);
    for (const over of [{ cards: held }, { pending: held }, { snoozed: held }, { watcher: true }]) expect(stalledIn(quiet(600, over), now, 240)).toBe(false);
    for (const t of [{ status: "unknown" }, { paused: true }, { workers: [{ gate: "ci" }] }]) expect(stalledIn(quiet(600, { t: { ...quiet(600).t, ...t } }), now, 240)).toBe(false);
  });

  it("words a pull request's checks", () => {
    expect(prChecks({ readiness: { checks: "failing", reviewDecision: "APPROVED", mergeStateStatus: "DIRTY" } }).map((c) => c[1])).toEqual(["Checks failing", "Approved", "Merge conflict"]);
    expect(prChecks(null)).toEqual([]);
  });
});
