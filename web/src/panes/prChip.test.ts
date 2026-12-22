import { describe, expect, it } from "vitest";
import { prChip } from "./issues";
import { PR_KIND } from "./prs";
import type { TreePr } from "./tickets";

const pr = (readiness: Partial<NonNullable<TreePr["readiness"]>>) =>
  ({ url: "https://github.com/acme/widgets/pull/7", number: 7, state: "OPEN", readiness: { checks: "passing", mergeStateStatus: "BLOCKED", reviewDecision: null, isDraft: false, ...readiness } }) as unknown as TreePr;

describe("prChip", () => {
  it.each([
    ["checksFailing", { checks: "failing" }],
    ["changes", { reviewDecision: "CHANGES_REQUESTED" }],
    ["conflict", { mergeStateStatus: "DIRTY" }],
    ["draft", { isDraft: true }],
    ["checksPending", { checks: "pending" }],
    ["ready", { mergeStateStatus: "CLEAN" }],
  ] as const)("marks a %s pull request as its row does", (verdict, readiness) => {
    expect(prChip(pr(readiness as never))?.mark).toBe(PR_KIND[verdict]?.[1]);
  });
});
