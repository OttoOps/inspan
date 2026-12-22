import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { newIssue } from "../test/fixtures";
import type { NewBy } from "./newIssues";
import { TriageLead } from "./TriageLead";

const NOW = Date.parse("2026-12-01T12:00:00Z");

const show = (by: NewBy, onLane = vi.fn()) => {
  const rows = [
    newIssue("old", "acme/atlas", 4, { title: "chore: drop the old flag", at: "2026-11-20T12:00:00Z" }),
    newIssue("late", "acme/widgets", 21, { title: "fix(feed): stop the double refresh", at: "2026-12-01T10:00:00Z" }),
  ];
  const groups = rows.map((r) => ({ id: r.repo ?? "", name: r.repo ?? "", rows: [r] }));
  render(<TriageLead groups={groups} by={by} show="triage" dismissed={false} filtered={false} now={NOW} onLane={onLane} />);
  return onLane;
};

describe("Triage lead", () => {
  it("names the newest report and goes to its row", async () => {
    const onLane = show("repo");
    const latest = screen.getByRole("button", { name: /^Latest: stop the double refresh, widgets#21/ });
    await userEvent.click(latest);
    expect(onLane).toHaveBeenCalledWith({ row: "late" }, expect.any(Boolean));
  });

  it("leaves it out when the list already starts with the newest", () => {
    show("newest");
    expect(screen.queryByRole("button", { name: /^Latest:/ })).not.toBeInTheDocument();
  });
});
