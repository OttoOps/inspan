import { describe, expect, it } from "vitest";
import { LANDED, prChecks, slowAt, stageWord, ticketStage, usualText } from "./journey";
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

  it("calls a stage slow only for work that should be moving", () => {
    expect(slowAt(1, "run", 61)).toBe(true);
    expect(slowAt(1, "run", 60)).toBe(false);
    expect(slowAt(0, "launch", 11)).toBe(true);
    expect(slowAt(1, "need", 600)).toBe(false);
    expect(slowAt(1, "fail", 600)).toBe(false);
    expect(slowAt(1, "run", null)).toBe(false);
    expect(usualText(0)).toBe("under 10m");
    expect(usualText(2)).toBe("under 1h");
  });

  it("words a pull request's checks", () => {
    expect(prChecks({ readiness: { checks: "failing", reviewDecision: "APPROVED", mergeStateStatus: "DIRTY" } }).map((c) => c[1])).toEqual(["Checks failing", "Approved", "Merge conflict"]);
    expect(prChecks(null)).toEqual([]);
  });
});
