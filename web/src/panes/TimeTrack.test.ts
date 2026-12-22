import { describe, expect, it } from "vitest";
import type { StoryStep } from "./story";
import { spanText } from "./TimeTrack";

const NOW = Date.parse("2026-03-01T12:00:00Z");
const step = (label: string, minsAgo: number): StoryStep => {
  const at = NOW - minsAgo * 60_000;
  return { key: `${label}${minsAgo}`, at, iso: new Date(at).toISOString(), label, tone: "move", source: "feed", inHour: minsAgo <= 60 };
};

describe("spanText", () => {
  it("gives the time between two milestones, not the age of the first", () => {
    expect(spanText(step("Queued", 187), step("Refused", 2))).toBe("3h 5m · Queued → Refused");
    expect(spanText(step("Launched", 45), step("Merged #619", 37))).toBe("8m · Launched → Merged #619");
  });

  it("names a stage once when the ticket stayed in it", () => {
    expect(spanText(step("In review", 33), step("In review", 6))).toBe("27m · In review");
  });

  it("never says a step took now", () => {
    expect(spanText(step("Launched", 5), step("Testing", 5))).toBe("<1m · Launched → Testing");
  });
});
