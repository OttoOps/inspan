import { describe, expect, it } from "vitest";
import { card, exceptionCard } from "../test/fixtures";
import { pr, ticket } from "../test/tickets";
import { factsOf, fateOf } from "./decisionFacts";
import type { TreePr } from "./tickets";

const url = "https://github.com/acme/widgets/pull/81";
const gate = card({ ticket: "th-12" });
const facts = (p: Partial<TreePr>) => factsOf(gate, url, [ticket(12, { pr: pr(81, p) })]);
const clean = { checks: "passing", mergeStateStatus: "CLEAN", reviewDecision: "APPROVED", isDraft: false };

describe("decision facts", () => {
  it("calls a merge ready only when its checks pass, and names what the board does not know", () => {
    expect(facts({ verdict: "ready", readiness: clean })).toEqual({
      verdict: { mark: "pr-green", word: "Ready to merge", ready: true },
      checks: [
        { sign: "pass", word: "Checks pass" },
        { sign: "pass", word: "No conflicts" },
        { sign: "pass", word: "Approved" },
        { sign: "unknown", word: "Size not known" },
      ],
    });
  });

  it.each([
    ["pending", "Checks still running"],
    ["failing", "Checks failing"],
    [null, "No checks reported"],
  ])("does not call a ready verdict ready with checks %s", (checks, word) => {
    expect(facts({ verdict: "ready", readiness: { ...clean, checks } }).verdict).toMatchObject({ word, ready: false });
  });

  it("treats a disconnected board as a snapshot even without a last read time", () => {
    const tree = [ticket(12, { pr: pr(81, { verdict: "ready", readiness: clean }) })];
    const { verdict, checks } = factsOf(gate, url, tree, "17:24");
    expect(verdict).toEqual({ mark: "unknown", word: "Was ready at 17:24", ready: false });
    expect(checks[0]).toEqual({ sign: "plain", word: "Checks passed" });
    expect(checks.some(c => c.sign === "pass")).toBe(false);
    expect(factsOf(gate, url, tree, null).verdict).toMatchObject({ word: "Last reported ready", ready: false });
    expect(factsOf(gate, url, tree).verdict.ready).toBe(true);
    const running = [ticket(12, { pr: pr(81, { verdict: "checksPending", readiness: { checks: "pending" } }) })];
    expect(factsOf(gate, url, running, "17:24").verdict).toEqual({ mark: "unknown", word: "Checks pending at 17:24", ready: false });
  });

  it("keeps a failed check visible without suggesting that the board is still watching", () => {
    const readiness = { checks: "failing", mergeStateStatus: "BEHIND", reviewDecision: "REVIEW_REQUIRED" };
    const tree = [ticket(12, { pr: pr(81, { verdict: "checksFailing", readiness }) })];
    const { verdict, checks } = factsOf(gate, url, tree, "17:24");
    expect(verdict).toMatchObject({ word: "Checks failing at 17:24", mark: "alert", ready: false, ci: "failing" });
    expect(checks[0]).toEqual({ sign: "fail", word: "Checks failed" });
    expect(checks.some(c => c.sign === "pass" || c.sign === "run")).toBe(false);
    expect(factsOf(gate, url, tree, null).verdict.word).toBe("Last checks failed");
    expect(factsOf(gate, url, tree).verdict.word).toBe("Checks failing");
  });

  it("trusts the live checks over a card that says they are green", () => {
    const { verdict, checks } = facts({ verdict: "checksPending", readiness: { checks: "pending", mergeStateStatus: "BLOCKED" } });
    expect(gate.text).toContain("Checks are green");
    expect(verdict).toMatchObject({ word: "Checks still running", ready: false });
    expect(checks).toEqual([{ sign: "run", word: "Checks running" }, { sign: "unknown", word: "Conflicts, review and size not known" }]);
  });

  it("warns when the pull request moved past the head the card asked about", () => {
    const { verdict, checks } = facts({ verdict: "ready", head: "aaaaaaa1111", readiness: clean });
    expect(verdict).toMatchObject({ word: "Changed since it asked", ready: false });
    expect(checks[0]).toEqual({ sign: "fail", word: "New commits since d4db97c" });
  });

  it("reads a head the card writes in capitals as the same commit", () => {
    const shouted = { ...gate, text: gate.text.replace("d4db97c", "D4DB97C") };
    expect(shouted.text).not.toBe(gate.text);
    const { verdict } = factsOf(shouted, url, [ticket(12, { pr: pr(81, { verdict: "ready", head: "d4db97c0000", readiness: clean }) })]);
    expect(verdict.word).toBe("Ready to merge");
  });

  it("says so when the board has no state for the pull request", () => {
    expect(factsOf(gate, url, []).verdict).toEqual({ mark: "unknown", word: "PR state not known", ready: false });
    expect(factsOf(gate, null, []).checks).toEqual([{ sign: "unknown", word: "Checks, conflicts, review and size not known" }]);
  });

  it("leaves a question and an approval to the owner", () => {
    expect(factsOf(card({ text: "Ship it?", options: ["yes", "no"] }), null, []).verdict).toMatchObject({ mark: "need", ready: false });
    expect(factsOf(exceptionCard("th-12"), null, []).verdict.ready).toBe(false);
  });

  it("knows where each answer sends the work", () => {
    const fail = card({ kind: "blocker", text: "CI is red", options: ["retry", "drop"] });
    expect(["merge", "hold", "rebase first"].map((a) => fateOf(gate, a))).toEqual(["main", "hold", "worker"]);
    expect(["retry", "drop"].map((a) => fateOf(fail, a))).toEqual(["worker", "drop"]);
    expect(fateOf(gate, "drop")).toBe("worker");
    expect(fateOf(gate, "", "dismiss")).toBe("dismiss");
  });
});
