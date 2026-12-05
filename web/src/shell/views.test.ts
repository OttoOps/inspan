import { describe, expect, it } from "vitest";
import { paneFromHash, viewFromHash } from "./views";

describe("view hashes", () => {
  it("reads this board's own hashes", () => {
    expect(viewFromHash("#queue")).toBe("queue");
    expect(viewFromHash("#activity-settled")).toBe("activity");
    expect(paneFromHash("#queue")).toBeNull();
    expect(viewFromHash("#nowhere")).toBeNull();
  });

  it("takes the full board's older links to the same place", () => {
    expect([viewFromHash("#decisions"), paneFromHash("#decisions")]).toEqual(["dispatch", "needs"]);
    expect([viewFromHash("#needs"), paneFromHash("#needs")]).toEqual(["dispatch", "needs"]);
    expect([viewFromHash("#prs"), paneFromHash("#prs")]).toEqual(["dispatch", "prs"]);
    expect([viewFromHash("#tickets"), paneFromHash("#tickets")]).toEqual(["dispatch", "issues"]);
    expect([viewFromHash("#tickets-graph"), paneFromHash("#tickets-graph")]).toEqual(["queue", "graph"]);
    for (const tab of ["done", "settled", "activity"]) expect(viewFromHash(`#tickets-${tab}`)).toBe("activity");
  });
});
