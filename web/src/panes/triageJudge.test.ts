import { describe, expect, it } from "vitest";
import { newIssue } from "../test/fixtures";
import type { Ticket } from "./tickets";
import { ageShapeOf, arrangeGroupRows, clusterSimilar, launchRoomOf, relatedWorkOf, severityOf } from "./triageJudge";

const NOW = Date.parse("2026-12-21T20:00:00Z");

describe("triageJudge", () => {
  it("clusters likely duplicate reports in the same repo without merging unrelated issues", () => {
    const a = newIssue("a", "acme/atlas", 552, { title: "Search loses filters after opening a result in a new tab", at: "2026-12-21T19:52:00Z" });
    const b = newIssue("b", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect", at: "2026-12-21T16:53:00Z" });
    const c = newIssue("c", "acme/atlas", 551, { title: "Search loses filters when you go back to the results", at: "2026-12-21T10:28:00Z" });
    const d = newIssue("d", "acme/atlas", 549, { title: "Reduce memory use when rebuilding a large search index", at: "2026-12-20T05:40:00Z" });

    const idx = clusterSimilar([a, b, c, d]);
    expect(idx.clusters).toHaveLength(1);
    expect(idx.clusters[0]!.members.map((m) => m.id)).toEqual(["a", "c"]);
    expect(idx.byIssue.has("b")).toBe(false);
    expect(idx.byIssue.has("d")).toBe(false);

    const arranged = arrangeGroupRows([a, b, c, d], { clusters: idx, prioritize: false, now: NOW });
    expect(arranged.map((r) => r.id)).toEqual(["a", "c", "b", "d"]);
  });

  it("ranks severe broken title cues honestly both with and without sense", () => {
    const loss = newIssue("1", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect" });
    const loop = newIssue("2", "acme/storefront", 721, { title: "Storefront checkout sometimes loops after adding a coupon" });
    const flash = newIssue("3", "acme/themes", 874, { title: "Dark mode flashes on refresh" });
    const upkeep = newIssue("4", "acme/ledger", 481, { title: "Upgrade the test runner" });

    expect(severityOf(loss, "broken")).toMatchObject({ kind: "broken", tier: 3, inferred: false, cue: "mentions data loss" });
    expect(severityOf(loop, "broken")).toMatchObject({ kind: "broken", tier: 3, inferred: false, cue: "mentions hang or loop" });
    expect(severityOf(flash, "broken")).toMatchObject({ kind: "broken", tier: 2, inferred: false, cue: null });
    expect(severityOf(upkeep, "upkeep")).toMatchObject({ kind: "upkeep", tier: 0, inferred: false });

    expect(severityOf(loss)).toMatchObject({ kind: "broken", tier: 3, inferred: true, cue: "mentions data loss" });
    expect(severityOf(upkeep)).toMatchObject({ kind: "upkeep", tier: 0, inferred: true });
  });

  it("shapes age into fresh, recent, aging and stale bands with growing ratio", () => {
    const fresh = ageShapeOf("2026-12-21T19:00:00Z", NOW);
    const recent = ageShapeOf("2026-12-19T20:00:00Z", NOW);
    const aging = ageShapeOf("2026-12-17T10:00:00Z", NOW);
    const stale = ageShapeOf("2026-12-11T19:00:00Z", NOW);
    expect([fresh.band, recent.band, aging.band, stale.band]).toEqual(["fresh", "recent", "aging", "stale"]);
    expect(fresh.ratio).toBeLessThan(recent.ratio);
    expect(recent.ratio).toBeLessThan(aging.ratio);
    expect(aging.ratio).toBeLessThan(stale.ratio);
  });

  it("finds related active tickets in the same repo without matching on repo name alone", () => {
    const tickets: Ticket[] = [
      { label: "ledger#101", repo: "acme/ledger", status: "running", title: "Split the sync engine's write path", thread: "t1" },
      { label: "themes#120", repo: "acme/themes", status: "running", title: "Read saved theme settings", thread: "t2" },
      { label: "ledger#201", repo: "acme/ledger", status: "done", done: true, title: "Sync done work", thread: "t3" },
    ];
    const syncBug = newIssue("s", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect" });
    const themeChore = newIssue("t", "acme/themes", 820, { title: "Use a single source of truth for the theme preference" });

    const hits = relatedWorkOf(syncBug, tickets);
    expect(hits.map((h) => [h.ticket.label, h.running, h.shared])).toEqual([["ledger#101", true, ["sync"]]]);
    expect(relatedWorkOf(themeChore, tickets)).toEqual([]);
  });

  it("reports free launch room and flags full ticket or execution caps", () => {
    const ok = launchRoomOf({ slotsUsed: 23, slotsCap: 30, slotsFree: 7, activeWorkUsed: 24, activeWorkCap: 40, activeWorkFree: 16, activeRunningWorkers: 10, waitingPersonOpenTickets: 0, waitingPersonLaunchOffers: 0 });
    expect(ok).toMatchObject({ launchable: 7, tone: "ok" });
    expect(ok?.short).toContain("7 ticket slots free");

    const full = launchRoomOf({ slotsUsed: 30, slotsCap: 30, slotsFree: 0, activeWorkUsed: 24, activeWorkCap: 40, activeWorkFree: 16, activeRunningWorkers: 10, waitingPersonOpenTickets: 0, waitingPersonLaunchOffers: 0 });
    expect(full).toMatchObject({ launchable: 0, tone: "full" });
    expect(full?.short).toContain("Ticket cap full");
  });
});
