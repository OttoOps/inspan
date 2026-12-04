import { describe, expect, it } from "vitest";
import type { Ticket } from "../panes/tickets";
import { ticketPr } from "./model";

const pr = (n: number) => ({ url: `https://github.com/acme/widgets/pull/${n}`, number: n, state: "open" });

describe("ticketPr", () => {
  const t: Ticket = { label: "widgets#12", thread: "th-12", pr: pr(81), otherPrs: [pr(82)], workers: [{ thread: "w-1", label: "w", pr: pr(83) }] };

  it("shows the pull request the row picked, not the ticket's first", () => {
    expect(ticketPr(t, null, pr(82).url)?.number).toBe(82);
    expect(ticketPr(t, null, pr(83).url)?.number).toBe(83);
  });

  it("keeps the picked pull request when it leaves the snapshot", () => {
    expect(ticketPr(t, null, pr(82).url)?.number).toBe(82);
    const later: Ticket = { ...t, otherPrs: [] };
    expect(ticketPr(later, null, pr(82).url)).toMatchObject({ number: 82, state: "open" });
    expect(ticketPr(later, null, "https://github.com/acme/widgets/pull/99")?.number).toBe(99);
    expect(ticketPr(later, null, "https://gitlab.acme.test/acme/widgets/-/merge_requests/184")?.number).toBe(184);
  });

  it("falls back to the ticket's own pull request", () => {
    expect(ticketPr(t, null)?.number).toBe(81);
    expect(ticketPr(t, null, "https://example.test/not-a-change")).toBeNull();
  });
});
