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

  it("adds the mark meant for a folded pane only while it is folded", () => {
    const look = { tone: "look", n: 1, word: "to investigate" } as const;
    const summary = { ...tallied(3, [{ tone: "gate", n: 2, word: "need you" }]), folded: look };
    const said = (at: HTMLElement) => [...at.querySelectorAll("[data-tally]")].map((el) => el.getAttribute("aria-label"));
    expect(said(render(<SummaryView summary={summary} />).container)).toEqual(["2 need you"]);
    expect(said(render(<SummaryView summary={summary} folded />).container)).toEqual(["2 need you", "1 to investigate"]);
    const quiet = render(<SummaryView summary={{ count: 0, text: "None active", urgency: null, folded: look }} folded />);
    expect(quiet.container.querySelector(".pane-summary")).toHaveTextContent(/^0None active1to investigate$/);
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
