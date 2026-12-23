import { describe, expect, it } from "vitest";
import type { IssueCover } from "../api/generated/IssueCover";
import { filtering, matches, NO_FILTER } from "../filter/match";
import { newIssue } from "../test/fixtures";
import type { TriageRoute } from "../api/generated/TriageRoute";
import {
  coverHref,
  coverOf,
  coversOf,
  evidenceRouteOf,
  explicitTargetOf,
  hasCurrentOpenState,
  inShow,
  isUnverified,
  newDesc,
  newGroups,
  newLabels,
  routeOf,
  rowWhy,
  selectionScopeText,
  sharedStarts,
  showCounts,
  statusOf,
} from "./newIssues";

it("distinguishes similar titles across the list without dimming exact duplicates or short words", () => {
  const titles = ["fix: Keep the panel open on return", "Add retry", "Keep the panel open on reload", "Add retry", "Add retry UI", "Keep the panel size"];
  const reports = titles.map((title, i) => newIssue(String(i), "acme/widgets", i + 1, { title }));
  expect([...sharedStarts(reports)]).toEqual([
    ["0", "Keep the panel open on "],
    ["2", "Keep the panel open on "],
    ["5", "Keep the panel "],
  ]);
});

const cover = (over: Partial<IssueCover> = {}): IssueCover => ({
  kind: "pr",
  ticket: "widgets#22",
  ticketThread: "tt-1",
  worker: "widgets#22 PR 1/1",
  thread: "w-9",
  link: "https://app.t3.codes/threads/p/w-9",
  status: "running",
  pr: { url: "https://github.com/acme/widgets/pull/90", number: 90, state: "open" },
  ...over,
});

const ghOpen = (repo = "acme/widgets", number = 21) => ({
  ...newIssue("x").github,
  state: "open" as const,
  checkedAt: "2026-12-01T10:20:00Z",
  stale: null,
  repo,
  number,
});

const list = [
  newIssue("n1", "acme/widgets", 21, { at: "2026-12-01T10:00:00Z", thread: "th-a", threadTitle: "Sync" }),
  newIssue("n2", "acme/gizmo", 7, { at: "2026-12-01T10:20:00Z", thread: "th-b", threadTitle: "Docs" }),
  newIssue("n3", "acme/widgets", 22, { at: "2026-12-01T09:00:00Z", thread: "th-b", threadTitle: "Docs" }),
  newIssue("n4", "", 5, { at: "2026-12-01T08:00:00Z", thread: "", threadTitle: null }),
];

describe("newGroups", () => {
  it("groups by repository, largest first, newest inside", () => {
    const g = newGroups(list, "repo");
    expect(g.map((x) => [x.name, x.rows.map((r) => r.id)])).toEqual([
      ["acme/widgets", ["n1", "n3"]],
      ["acme/gizmo", ["n2"]],
      ["No repository", ["n4"]],
    ]);
  });

  it("groups by filing thread in the order of each thread's newest issue", () => {
    const g = newGroups(list, "thread");
    expect(g.map((x) => [x.name, x.rows.map((r) => r.id)])).toEqual([
      ["Docs", ["n2", "n3"]],
      ["Sync", ["n1"]],
      ["Thread unknown", ["n4"]],
    ]);
  });

  it("lists newest first as one group, by the dismissal time for dismissed issues", () => {
    expect(newGroups(list, "newest")[0]?.rows.map((r) => r.id)).toEqual(["n2", "n1", "n3", "n4"]);
    const gone = [
      newIssue("d1", "acme/a", 1, { dismissed: true, at: "2026-12-01T10:00:00Z", dismissedAt: "2026-12-01T08:00:00Z" }),
      newIssue("d2", "acme/a", 2, { dismissed: true, at: "2026-12-01T07:00:00Z", dismissedAt: "2026-12-01T09:00:00Z" }),
    ];
    expect(newGroups(gone, "newest")[0]?.rows.map((r) => r.id)).toEqual(["d2", "d1"]);
  });
});

describe("coverage", () => {
  it("words each kind of cover", () => {
    expect(coverOf(cover())).toEqual({ mark: "pr-review", word: "PR #90 open", said: "PR #90 is open from widgets#22 PR 1/1" });
    expect(coverOf(cover({ kind: "merged" }))?.word).toBe("PR #90 merged");
    expect(coverOf(cover({ kind: "worker", pr: null }))?.said).toBe("A worker is on it: widgets#22 PR 1/1 under widgets#22");
    expect(coverOf(cover({ kind: "pr", pr: null }))).toBeNull();
  });

  it("links a cover to its pull request, else its thread", () => {
    expect(coverHref(cover())).toBe("https://github.com/acme/widgets/pull/90");
    expect(coverHref(cover({ pr: null }))).toBe("https://app.t3.codes/threads/p/w-9");
    expect(coverHref(cover({ pr: null, link: "javascript:alert(1)" }))).toBeNull();
  });

  it("drops covers on a dismissed issue and moves a covered triage item to Review status instead of Launch anyway", () => {
    const covered = newIssue("n1", "acme/widgets", 22, { coveredBy: [cover()], reason: "open", github: ghOpen("acme/widgets", 22) });
    expect(coversOf(covered)).toHaveLength(1);
    expect(newLabels(covered)).toMatchObject({
      primary: "review",
      canLaunch: false,
      canRelaunch: true,
      relaunchTarget: "acme/widgets#22",
      review: "Review status",
      flip: "Dismiss",
      flipStep: "dismiss",
    });
    const gone = { ...covered, dismissed: true, disposition: "dismissed" as const };
    expect(coversOf(gone)).toEqual([]);
    expect(newLabels(gone)).toMatchObject({ primary: "none", canLaunch: false, canRelaunch: false, flip: "Restore", flipSaid: "Restore widgets#22", flipStep: "restore" });
  });
});

const route = (over: Partial<TriageRoute> = {}): TriageRoute => ({ kind: "pr", label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-9", link: "https://app.t3.codes/threads/p/w-9", id: null, ...over });
const routed = (over: Partial<TriageRoute> = {}) =>
  newIssue("n5", "acme/widgets", 23, { disposition: "routed", reason: over.kind === "card" ? "card" : "pr", why: "PR #90 is open in worker widgets#23 PR 1/1 under widgets#23.", route: route(over) });
const closed = newIssue("n6", "acme/widgets", 24, { disposition: "closed", reason: "closed", why: "Closed on GitHub.", github: { ...newIssue("x").github, state: "closed" } });
const closedWithPr = newIssue("n7", "acme/widgets", 25, {
  disposition: "closed",
  reason: "closed",
  why: "Closed on GitHub.",
  github: { ...newIssue("x").github, state: "closed" },
  coveredBy: [cover({ kind: "merged", pr: { url: "https://github.com/acme/widgets/pull/1090", number: 1090, state: "merged" } })],
});

describe("disposition and safe actions", () => {
  it("filters the list by disposition and unverified state and counts each view", () => {
    const open = newIssue("n1", "acme/widgets", 21, { reason: "open", github: ghOpen("acme/widgets", 21) });
    const unchecked = newIssue("n2", "acme/gizmo", 7, { reason: "unchecked" });
    const unverified = newIssue("n3", "acme/gizmo", 8, {
      reason: "unverified",
      why: "GitHub could not find the issue at the last check, so its state is unknown.",
      github: { ...newIssue("x").github, stale: { since: "2026-12-01T09:00:00Z", last: "2026-12-01T10:00:00Z", reason: "notFound" } },
    });
    const all = [open, unchecked, unverified, routed(), closed];
    expect(all.filter((i) => inShow(i, "triage")).map((i) => i.id)).toEqual(["n1", "n2", "n3"]);
    expect(all.filter((i) => inShow(i, "unverified")).map((i) => i.id)).toEqual(["n2", "n3"]);
    expect(all.filter((i) => inShow(i, "routed")).map((i) => i.id)).toEqual(["n5"]);
    expect(all.filter((i) => inShow(i, "closed")).map((i) => i.id)).toEqual(["n6"]);
    expect(all.filter((i) => inShow(i, "all"))).toHaveLength(5);
    expect(showCounts(all)).toEqual({ triage: 3, unverified: 2, routed: 1, closed: 1, all: 5 });
    expect(isUnverified(open)).toBe(false);
    expect(isUnverified(routed())).toBe(false);
    expect(isUnverified(closed)).toBe(false);
    expect(isUnverified({ ...closed, github: { ...closed.github, stale: { since: "2026-12-01T09:00:00Z", last: "2026-12-01T10:00:00Z", reason: "failed" } } })).toBe(true);
  });

  it("shows truthful status pills and reasons for every non-dismissed row", () => {
    const open = newIssue("n1", "acme/widgets", 21, { reason: "open", why: "Open on GitHub, and nothing on the board covers it.", github: ghOpen() });
    expect(statusOf(open)).toEqual({ mark: "wait", word: "open" });
    expect(rowWhy(open)).toBe(open.why);
    expect(statusOf(newIssue("n1"))).toEqual({ mark: "idle", word: "unchecked" });
    expect(rowWhy(newIssue("n1"))).toBe("Not checked on GitHub yet, and nothing on the board covers it.");
    const ended = newIssue("n1", "acme/widgets", 21, { reason: "coverageEnded", why: "PR #90 merged, but GitHub still shows the issue open, and nothing else covers it.", github: ghOpen() });
    expect(statusOf(ended)).toEqual({ mark: "need", word: "review status" });
    expect(rowWhy(ended)).toBe(ended.why);
    expect(statusOf(routed())).toEqual({ mark: "pr-review", word: "open PR" });
    expect(statusOf(closed)).toEqual({ mark: "closed", word: "closed" });
    expect(rowWhy({ ...ended, disposition: "dismissed", reason: "dismissed", dismissed: true })).toBeNull();
  });

  it("routes each kind to its PR, its work, its card or the queue", () => {
    expect(routeOf(routed())).toMatchObject({ kind: "pr", word: "View PR #90", said: "View PR #90 for widgets#23 on GitHub", href: "https://github.com/acme/widgets/pull/90" });
    expect(routeOf(routed({ kind: "worker", label: "widgets#23 PR 1/1", url: null }))).toMatchObject({ word: "Follow work", said: "Follow widgets#23 in worker widgets#23 PR 1/1", href: null, t3: "https://app.t3.codes/threads/p/w-9" });
    expect(routeOf(routed({ kind: "ticket", label: "widgets#20", url: null, thread: "th-20" }))).toMatchObject({ word: "Follow work", said: "Follow widgets#23 under ticket widgets#20", thread: "th-20" });
    expect(routeOf(routed({ kind: "card", label: "widgets#23", url: null, id: "b7" }))).toMatchObject({ word: "Answer", said: "Answer the card about widgets#23 in Needs you, card b7", id: "b7" });
    expect(routeOf(routed({ kind: "run", label: "epic widgets#100", url: null, link: null, thread: null, id: "run-3" }))).toMatchObject({ word: "Follow work", said: "Follow widgets#23 in flow run run-3 for epic widgets#100" });
    expect(routeOf(routed({ kind: "queue", label: "Flow queue", url: null, link: null, thread: null }))).toMatchObject({ word: "View queue", said: "View queue: follow widgets#23 in the flow queue" });
    expect(routeOf(routed({ url: "javascript:alert(1)", link: "javascript:alert(1)" }))).toMatchObject({ href: null, t3: null });
    expect(routeOf(closed)).toBeNull();
    expect(evidenceRouteOf(closed)).toBeNull();
    expect(evidenceRouteOf(closedWithPr)).toMatchObject({ kind: "pr", word: "View PR #1090", href: "https://github.com/acme/widgets/pull/1090" });
  });

  it("never offers launch on closed or routed items, and requires current open state and explicit target to relaunch", () => {
    expect(newLabels(newIssue("n1", "acme/widgets", 21, { reason: "open", github: ghOpen() }))).toMatchObject({ primary: "launch", canLaunch: true, canRelaunch: false });
    expect(newLabels(routed())).toMatchObject({ primary: "route", canLaunch: false, canRelaunch: false });
    expect(newLabels(closed)).toMatchObject({ primary: "none", canLaunch: false, canRelaunch: false, route: null });
    expect(newLabels(closedWithPr)).toMatchObject({ primary: "route", canLaunch: false, canRelaunch: false });

    const endedOpen = newIssue("n8", "acme/widgets", 26, {
      reason: "coverageEnded",
      why: "PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.",
      github: ghOpen("acme/widgets-moved", 99),
      coveredBy: [cover({ kind: "merged", pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" } })],
    });
    expect(hasCurrentOpenState(endedOpen)).toBe(true);
    expect(explicitTargetOf(endedOpen)).toBe("acme/widgets-moved#99");
    expect(newLabels(endedOpen)).toMatchObject({ primary: "review", canLaunch: false, canRelaunch: true, relaunchTarget: "acme/widgets-moved#99" });

    const endedUnknown = newIssue("n9", "acme/widgets", 27, { reason: "coverageEnded", github: newIssue("x").github });
    expect(newLabels(endedUnknown)).toMatchObject({ primary: "review", canLaunch: false, canRelaunch: false, relaunchTarget: null });
    expect(newLabels(endedUnknown).relaunchBlocked).toContain("current open check");

    const endedStale = {
      ...endedOpen,
      github: { ...endedOpen.github, stale: { since: "2026-12-01T10:25:00Z", last: "2026-12-01T10:28:00Z", reason: "failed" as const } },
    };
    expect(newLabels(endedStale)).toMatchObject({ primary: "review", canLaunch: false, canRelaunch: false });

    const endedNoTarget = newIssue("n10", "", 0, { reason: "coverageEnded", github: { ...ghOpen("", 0), repo: null, number: null } });
    expect(explicitTargetOf(endedNoTarget)).toBeNull();
    expect(newLabels(endedNoTarget)).toMatchObject({ primary: "review", canLaunch: false, canRelaunch: false });
    expect(newLabels(endedNoTarget).relaunchBlocked).toContain("explicit owner/repo#number");
  });

  it("explains selection scope clearly without touching GitHub", () => {
    const text = selectionScopeText([newIssue("n1"), closed], false);
    expect(text).toContain("2 reports selected (1 to triage, 1 closed)");
    expect(text).toContain("Local dismissal only");
    expect(selectionScopeText([newIssue("n4", "acme/ledger", 3, { dismissed: true })], true)).toContain("1 dismissed report selected");
  });
});

describe("newDesc", () => {
  it("matches the search on label, repo, title, note and filing thread", () => {
    const i = newIssue("n1", "acme/widgets", 21, { note: "found in review", threadTitle: "Sync work" });
    const known = new Map();
    const q = (text: string) => ({ ...NO_FILTER, q: text });
    expect(filtering(q("review"))).toBe(true);
    for (const text of ["widgets#21", "acme/widgets", "issue 21", "review", "sync work"]) expect(matches(newDesc(i), q(text), known)).toBe(true);
    expect(matches(newDesc(i), q("ledger"), known)).toBe(false);
    expect(matches(newDesc(i), { ...NO_FILTER, projects: new Set(["acme/widgets"]) }, known)).toBe(true);
  });

  it("matches the full owner/repo#N ref, transferred GitHub ref and the issue URL", () => {
    const i = newIssue("n1", "acme/widgets", 21, { github: ghOpen("acme/widgets-v2", 44) });
    const known = new Map();
    const q = (text: string) => ({ ...NO_FILTER, q: text });
    for (const text of ["acme/widgets#21", "ACME/Widgets#21", "acme/widgets-v2#44", "https://github.com/acme/widgets/issues/21"]) {
      expect(matches(newDesc(i), q(text), known)).toBe(true);
    }
    for (const text of ["acme/gizmo#21", "https://github.com/acme/widgets/issues/22"]) expect(matches(newDesc(i), q(text), known)).toBe(false);
  });

  it("renders closed and ended standalone PR covers honestly while preserving View PR evidence", () => {
    const closedPr = newIssue("n9", "acme/widgets", 45, {
      disposition: "closed",
      reason: "closed",
      why: "Closed on GitHub.",
      coveredBy: [
        {
          kind: "pr",
          ticket: "",
          ticketThread: "",
          worker: "",
          thread: "mcp:solo",
          link: null,
          status: null,
          pr: { number: 10, url: "https://github.com/acme/widgets/pull/10", state: "closed" },
        },
      ],
    });
    expect(coverOf(closedPr.coveredBy[0]!)).toEqual({ mark: "pr-closed", word: "PR #10 closed", said: "PR #10 closed unmerged" });
    expect(newLabels(closedPr)).toMatchObject({
      primary: "route",
      canLaunch: false,
      canRelaunch: false,
      route: { word: "View PR #10", href: "https://github.com/acme/widgets/pull/10" },
    });
  });
});
