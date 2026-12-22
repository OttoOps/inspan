import { describe, expect, it } from "vitest";
import { card, newIssue } from "../test/fixtures";
import type { Ticket } from "./tickets";
import {
  ageShapeOf,
  arrangeGroupRows,
  arrangeGroups,
  clusterSimilar,
  groupMarkCounts,
  launchRoomOf,
  reasonTooltip,
  relatedWorkOf,
  repoPulseOf,
  severityOf,
} from "./triageJudge";
import { newGroups } from "./newIssues";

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

    expect(severityOf(loss, "broken")).toMatchObject({
      kind: "broken",
      tier: 3,
      inferred: false,
      cue: "mentions data loss",
      shortCue: "data loss?",
      matchedText: "deletes",
      plainReason: 'Looks broken: the title says "deletes"',
    });
    expect(reasonTooltip(severityOf(loss, "broken"), "Sidepull")).toBe("Sorted as broken by Sidepull from the title (guess)");
    expect(severityOf(loop, "broken")).toMatchObject({ kind: "broken", tier: 3, inferred: false, cue: "mentions a loop", shortCue: "loops?", matchedText: "loops" });
    expect(severityOf(flash, "broken")).toMatchObject({ kind: "broken", tier: 2, inferred: false, cue: null, matchedText: "flashes" });
    expect(severityOf(upkeep, "upkeep")).toMatchObject({ kind: "upkeep", tier: 0, inferred: false });

    expect(severityOf(loss)).toMatchObject({ kind: "broken", tier: 3, inferred: true, cue: "mentions data loss", matchedText: "deletes" });
    expect(severityOf(upkeep)).toMatchObject({ kind: "upkeep", tier: 0, inferred: true });
  });

  it("puts a failing verb before an upkeep word, and names hangs and loops apart", () => {
    const of = (title: string) => severityOf(newIssue("v", "acme/ledger", 1, { title }));
    expect(of("Migrate script deletes user rows")).toMatchObject({ kind: "broken", tier: 3, shortCue: "data loss?", matchedText: "deletes" });
    expect(of("Bump of the parser crashes on start")).toMatchObject({ kind: "broken", tier: 3, shortCue: "crash?" });
    expect(of("CI hangs after the upgrade")).toMatchObject({ kind: "broken", tier: 3, shortCue: "hangs?", cue: "mentions a hang" });
    expect(of("Upgrade the crash reporter")).toMatchObject({ kind: "upkeep", tier: 0 });
    expect(of("Document the billing export")).toMatchObject({ kind: "upkeep", tier: 0 });
    expect(of("Add infinite scroll")).toMatchObject({ kind: "experience" });
  });

  it("keeps a reopened report risky when an earlier pull request for it merged", () => {
    const cover = { kind: "pr" as const, ticket: "ledger#8", ticketThread: "th-8", worker: "PR 1/1", thread: "th-9", link: null, status: "done", pr: { repo: "acme/ledger", number: 12, state: "merged" } };
    const report = (reason: "reopened" | "open") => newIssue("r", "acme/ledger", 9, { title: "Clear import status", reason, disposition: "triage", coveredBy: [cover] });
    expect(severityOf(report("reopened")).tier).toBe(3);
    expect(severityOf(report("open")).tier).toBe(0);
  });

  it("names no repository for a cluster that spans two", () => {
    const a = newIssue("a", "acme/atlas", 552, { title: "Search loses filters after opening a result" });
    const b = newIssue("b", "acme/ledger", 551, { title: "Search loses filters when you go back" });
    const idx = clusterSimilar([a, b]);
    for (const c of idx.clusters) expect(c.repo).toBe("");
  });

  it("orders repo and thread groups by worst report, then count, then name, and prioritizes rows inside each group", () => {
    const atlas1 = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", at: "2026-12-21T19:52:00Z", thread: "th-atlas", threadTitle: "Review atlas" });
    const atlas2 = newIssue("a2", "acme/atlas", 549, { title: "Reduce memory use", at: "2026-12-21T19:00:00Z", thread: "th-atlas", threadTitle: "Review atlas" });
    const console1 = newIssue("c1", "acme/console", 876, { title: "Fix the billing date on leap years", at: "2026-12-21T13:08:00Z", thread: "th-console", threadTitle: "Review console" });
    const ledger1 = newIssue("l1", "acme/ledger", 481, { title: "Upgrade the test runner", at: "2026-12-21T19:55:00Z", thread: "th-ledger", threadTitle: "Review ledger" });
    const ledger2 = newIssue("l2", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect", at: "2026-12-21T16:53:00Z", thread: "th-ledger", threadTitle: "Review ledger" });
    const rows = [atlas1, atlas2, console1, ledger1, ledger2];
    const clusters = clusterSimilar(rows);

    const byRepo = arrangeGroups(newGroups(rows, "repo"), { by: "repo", clusters, now: NOW });
    expect(byRepo.map((g) => g.name)).toEqual(["acme/ledger", "acme/console", "acme/atlas"]);
    expect(byRepo[0]!.rows.map((r) => r.id)).toEqual(["l2", "l1"]);

    const byThread = arrangeGroups(newGroups(rows, "thread"), { by: "thread", clusters, now: NOW });
    expect(byThread.map((g) => g.name)).toEqual(["Review ledger", "Review console", "Review atlas"]);
    expect(byThread[0]!.rows.map((r) => r.id)).toEqual(["l2", "l1"]);

    expect(groupMarkCounts(byRepo[0]!.rows)).toEqual({ risky: 1, broken: 0, improvement: 0, upkeep: 1 });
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

  it("finds related active tickets with shared terms, open PRs, and latest progress note", () => {
    const tickets: Ticket[] = [
      {
        label: "ledger#101",
        repo: "acme/ledger",
        status: "running",
        title: "Split the sync engine's write path",
        thread: "t1",
        workers: [{ label: "PR 1/1", status: "running", pr: { number: 150, state: "open", verdict: "open" } }],
        latest: { head: "Rebased on main, rerunning the sync tests", iso: "2026-12-21T19:57:00Z" },
      },
      { label: "themes#120", repo: "acme/themes", status: "running", title: "Read saved theme settings", thread: "t2" },
      { label: "ledger#201", repo: "acme/ledger", status: "done", done: true, title: "Sync done work", thread: "t3" },
    ];
    const syncBug = newIssue("s", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect" });
    const themeChore = newIssue("t", "acme/themes", 820, { title: "Use a single source of truth for the theme preference" });

    const hits = relatedWorkOf(syncBug, tickets);
    expect(hits.map((h) => [h.ticket.label, h.running, h.shared, h.matchedIn, h.openPrs, h.latestHead])).toEqual([
      ["ledger#101", true, ["sync"], "both", ["PR #150"], "Rebased on main, rerunning the sync tests"],
    ]);
    expect(hits[0]!.noteWords).toEqual(["sync"]);
    expect(relatedWorkOf(themeChore, tickets)).toEqual([]);
  });

  it("lists every open pull request of an overlapping ticket, whoever holds it", () => {
    const pr = (number: number, state: string, repo = "acme/ledger") => ({ number, state, url: `https://github.com/${repo}/pull/${number}` });
    const t: Ticket = {
      label: "ledger#101",
      issue: "acme/ledger#101",
      repo: "acme/ledger",
      status: "running",
      title: "Split the sync engine",
      thread: "t1",
      pr: pr(149, "merged"),
      otherPrs: [pr(151, "open")],
      workers: [
        { label: "PR 1/2", status: "done", done: true, pr: pr(150, "merged"), otherPrs: [pr(152, "open"), pr(9, "open", "acme/docs")] },
        { label: "PR 2/2", status: "running", pr: pr(151, "open") },
      ],
    };
    const [hit] = relatedWorkOf(newIssue("s", "acme/ledger", 490, { title: "Sync deletes pending invoices" }), [t]);
    expect(hit!.openPrs).toEqual(["PR #151", "PR #152", "PR acme/docs#9"]);
  });

  it("puts the kind with the worst report first and keeps the kind order on a tie", () => {
    const flash = newIssue("b", "acme/themes", 1, { title: "Dark mode flashes on refresh" });
    const retry = newIssue("e", "acme/jobs", 2, { title: "Add a retry button" });
    const loss = newIssue("u", "acme/ledger", 3, { title: "Sync deletes pending invoices" });
    const calm = newIssue("v", "acme/ledger", 4, { title: "Dark icons look wrong" });
    const kinds = { b: "broken", e: "experience" } as const;
    const names = (rows: typeof loss[]) => arrangeGroups(newGroups(rows, "kind", kinds), { by: "kind", clusters: clusterSimilar(rows), kinds, now: NOW }).map((g) => g.id);
    expect(names([flash, retry, loss])).toEqual(["unsorted", "broken", "experience"]);
    expect(names([flash, retry, calm])).toEqual(["broken", "unsorted", "experience"]);
  });

  it("summarizes repo pulse including blocked and needs-you tickets outside overlap", () => {
    const tickets: Ticket[] = [
      { label: "ledger#101", repo: "acme/ledger", status: "running", title: "Split sync write path", thread: "t1" },
      { label: "ledger#102", repo: "acme/ledger", status: "running", title: "Batch conflict resolution", thread: "t2" },
      { label: "ledger#105", repo: "acme/ledger", status: "running", title: "Broken ledger worker", thread: "t5" },
    ];
    const cards = [
      card({ id: "c1", kind: "question", ticket: "t2" }),
      card({ id: "c2", kind: "blocker", ticket: "t5" }),
    ];
    const r1 = newIssue("r1", "acme/ledger", 490, { title: "Sync deletes invoices" });
    const r2 = newIssue("r2", "acme/ledger", 466, { title: "Clear import status" });
    const pulse = repoPulseOf("acme/ledger", tickets, cards, [r1, r2], "r1", new Set(["t1"]));
    expect(pulse.running).toBe(1);
    expect(pulse.needsYou).toBe(1);
    expect(pulse.blocked).toBe(1);
    expect(pulse.attentionBlocked).toBe(1);
    expect(pulse.attentionNeedsYou).toBe(1);
    expect(pulse.attention.map((a) => [a.ticket.label, a.state])).toEqual([
      ["ledger#105", "fail"],
      ["ledger#102", "need"],
    ]);
    expect(pulse.otherReports.map((r) => r.id)).toEqual(["r2"]);
  });

  it("never calls an open issue covered because an earlier pull request merged", () => {
    const merged = { kind: "merged" as const, ticket: "ledger#9", ticketThread: "", worker: "ledger#9 PR 1/1", thread: "w-9", link: null, status: "done", pr: { url: "https://github.com/acme/ledger/pull/88", number: 88, state: "merged" } };
    const say = (over: Parameters<typeof newIssue>[3]) => severityOf(newIssue("r1", "acme/ledger", 9, { title: "Sync deletes invoices", ...over })).plainReason;
    expect(say({ disposition: "triage", reason: "coverageEnded", coveredBy: [merged] })).toBe("Maybe done already");
    expect(say({ disposition: "routed", reason: "worker" })).toBe("Covered");
    expect(say({ disposition: "closed", reason: "closed", coveredBy: [merged] })).toBe("Closed");
    expect(say({ dismissed: true, disposition: "dismissed", reason: "dismissed" })).toBe("Dismissed");
  });

  it("names the word a progress note shares, whole, when the title shares none", () => {
    const tickets: Ticket[] = [{ label: "ledger#101", repo: "acme/ledger", status: "waiting", title: "Import path", thread: "t1", latest: { head: "Configuring the exporter", iso: "2026-12-21T19:57:00Z" } }];
    const [hit] = relatedWorkOf(newIssue("s", "acme/ledger", 9, { title: "Exporter ignores configuring twice" }), tickets);
    expect(hit).toMatchObject({ matchedIn: "note", sharedWords: ["Configuring", "exporter"] });
  });

  it("calls a ticket blocked for every kind of failure card", () => {
    const tickets: Ticket[] = [{ label: "ledger#101", repo: "acme/ledger", status: "running", title: "Sync writes", thread: "t1" }];
    const report = newIssue("s", "acme/ledger", 9, { title: "Sync drops rows" });
    for (const kind of ["blocker", "error", "escalate"] as const) expect(relatedWorkOf(report, tickets, [card({ id: "c", kind, ticket: "t1" })])[0]?.state).toBe("fail");
    expect(relatedWorkOf(report, tickets, [card({ id: "c", kind: "question", ticket: "t1" })])[0]?.state).toBe("need");
  });

  it("answers whether a launch has room from the ticket cap alone, the only cap a launch from the board checks", () => {
    const cap = (slotsUsed: number, activeWorkFree = 16) =>
      launchRoomOf({ slotsUsed, slotsCap: 30, slotsFree: Math.max(0, 30 - slotsUsed), activeWorkUsed: 40 - activeWorkFree, activeWorkCap: 40, activeWorkFree, activeRunningWorkers: 10, waitingPersonOpenTickets: 0, waitingPersonLaunchOffers: 0 });
    expect(cap(23)).toMatchObject({ free: 7, tone: "ok", verdict: "Room to start now", short: "7 ticket slots free" });
    expect(cap(23, 0)).toMatchObject({ free: 7, tone: "ok", verdict: "Room to start now" });
    expect(cap(29)).toMatchObject({ free: 1, tone: "tight", verdict: "Tight: room for 1 more now", short: "1 ticket slot free" });
    expect(cap(30)).toMatchObject({ free: 0, tone: "full", verdict: "Ticket cap full - launch refused", short: "30/30 open tickets" });
    expect(cap(31)).toMatchObject({ free: 0, tone: "full" });
  });
});
