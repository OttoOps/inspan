import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { SummaryView } from "./PaneFrame";
import { tallied } from "./registry";

describe("SummaryView", () => {
  it("shows a healthy pane's count alone, with no empty words beside it", () => {
    const { container } = render(<SummaryView summary={{ count: 4, text: "", urgency: null }} />);
    expect(container.querySelector(".pane-count")).toHaveTextContent(/^4$/);
    expect(container.querySelector(".pane-summary-text")).toBeNull();
  });

  it("adds the words meant for a folded pane only while it is folded", () => {
    const summary = { count: 3, text: "2 need you", urgency: "gate" as const, folded: "1 to investigate" };
    const open = render(<SummaryView summary={summary} />);
    expect(open.container.querySelector(".pane-signal-word")).toHaveTextContent(/^2 need you$/);
    const folded = render(<SummaryView summary={summary} folded />);
    expect(folded.container.querySelector(".pane-signal-word")).toHaveTextContent(/^2 need you · 1 to investigate$/);
    const quiet = render(<SummaryView summary={{ count: 3, text: "", urgency: null, folded: "1 to investigate" }} folded />);
    expect(quiet.container.querySelector(".pane-summary-text")).toHaveTextContent(/^1 to investigate$/);
  });

  it("leaves a quiet count neutral for a gate, and red for a blocker", () => {
    const gate = render(<SummaryView summary={{ count: 4, text: "2 need you", urgency: "gate" }} quietCount />);
    expect(gate.container.querySelector(".pane-count")).not.toHaveAttribute("data-urgency");
    expect(gate.container.querySelector(".pane-signal")).toHaveClass("is-gate");
    const blocker = render(<SummaryView summary={{ count: 4, text: "1 failed", urgency: "blocker" }} quietCount />);
    expect(blocker.container.querySelector(".pane-count")).toHaveAttribute("data-urgency", "blocker");
    const needs = render(<SummaryView summary={{ count: 2, text: "Waiting", urgency: "gate" }} />);
    expect(needs.container.querySelector(".pane-count")).toHaveAttribute("data-urgency", "gate");
  });

  it("keeps words that say more than the count", () => {
    const { container } = render(<SummaryView summary={{ count: 0, text: "None open", urgency: null }} />);
    expect(container.querySelector(".pane-summary")).toHaveTextContent(/^0None open$/);
  });

  it("gives each kind of trouble its own count, and leaves out the kinds with none", () => {
    const summary = tallied(9, [
      { tone: "blocker", n: 1, word: "blocked" },
      { tone: "blocker", n: 0, word: "failed" },
      { tone: "gate", n: 4, word: "need you" },
      { tone: "stalled", n: 2, word: "silent" },
    ]);
    const { container } = render(<SummaryView summary={summary} />);
    expect([...container.querySelectorAll(".pane-signal")].map((el) => [el.className, el.getAttribute("aria-label")])).toEqual([
      ["pane-signal is-blocker", "1 blocked"],
      ["pane-signal is-gate", "4 need you"],
      ["pane-signal is-stalled", "2 silent"],
    ]);
    expect(summary).toMatchObject({ text: "1 blocked · 4 need you · 2 silent", urgency: "blocker" });
    expect(tallied(9, [{ tone: "stalled", n: 2, word: "silent" }]).urgency).toBeNull();
  });
});
