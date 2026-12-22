import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { card } from "../test/fixtures";
import { AskLink } from "./AskLink";

const cases: [string, Partial<PlacedCard>][] = [
  ["Merge?", { kind: "gate", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?", options: ["merge", "hold"] }],
  ["Retry?", { kind: "blocker", text: "Retry, or drop the ticket?", options: ["retry", "drop"] }],
  ["100 or 500?", { kind: "question", text: "Which batch size?", options: ["100", "500"] }],
  ["Decide", { kind: "question", text: "Which plan?", options: ["use the first plan", "use the second plan"] }],
  ["Decide", { kind: "question", text: "Which plan?", options: ["a", "b", "c"] }],
  ["Unblock", { kind: "blocker", text: "The worker lost its credential.", options: [] }],
];

describe("the short question on a row", () => {
  it.each(cases)("says %s", (text, over) => {
    render(<AskLink card={card(over)} target="widgets#12" jump={vi.fn()} brief />);
    const link = screen.getByRole("button");
    expect(link.textContent).toBe(text);
    expect(link.getAttribute("aria-label")?.startsWith(`${text} View the `)).toBe(true);
    expect(link).toHaveAccessibleName(/ View the (decision|blocker) for widgets#12 in Needs you$/);
  });

  it.each([["Merge early?", "pending"], ["Merge anyway?", "failing"], ["Merge?", "passing"]])("says %s while checks are %s", (text, checks) => {
    const [, gate] = cases[0]!;
    render(<AskLink card={card(gate)} target="widgets#12" jump={vi.fn()} brief pr={{ url: "https://github.com/acme/widgets/pull/81", number: 81, readiness: { checks } }} />);
    expect(screen.getByRole("button")).toHaveTextContent(text);
  });

  it("names a report for what it is", () => {
    render(<AskLink card={card({ kind: "report", options: [] })} target="widgets#12" jump={vi.fn()} brief />);
    expect(screen.getByRole("button")).toHaveTextContent("View report");
  });
});
