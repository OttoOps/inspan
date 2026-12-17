import { describe, expect, it } from "vitest";
import type { IssueCover } from "../api/generated/IssueCover";
import { filtering, matches, NO_FILTER } from "../filter/match";
import { newIssue } from "../test/fixtures";
import type { TriageRoute } from "../api/generated/TriageRoute";
import { coverHref, coverOf, coversOf, inShow, newDesc, newGroups, newLabels, routeOf, rowWhy, showCounts } from "./newIssues";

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
    expect(coverOf(cover({ kind: "merged" }))?.word).toBe("Fixed by PR #90");
    expect(coverOf(cover({ kind: "worker", pr: null }))?.said).toBe("A worker is on it: widgets#22 PR 1/1 under widgets#22");
    expect(coverOf(cover({ kind: "pr", pr: null }))).toBeNull();
  });

  it("links a cover to its pull request, else its thread", () => {
    expect(coverHref(cover())).toBe("https://github.com/acme/widgets/pull/90");
    expect(coverHref(cover({ pr: null }))).toBe("https://app.t3.codes/threads/p/w-9");
    expect(coverHref(cover({ pr: null, link: "javascript:alert(1)" }))).toBeNull();
  });

  it("drops covers on a dismissed issue and offers Launch anyway on a covered one", () => {
    const covered = newIssue("n1", "acme/widgets", 22, { coveredBy: [cover()] });
    expect(coversOf(covered)).toHaveLength(1);
    expect(newLabels(covered)).toMatchObject({ launch: "Launch anyway", flip: "Dismiss", flipStep: "dismiss" });
    expect(newLabels(covered).launchSaid).toBe("Launch another ticket for widgets#22, already covered: PR #90 is open from widgets#22 PR 1/1");
    const gone = { ...covered, dismissed: true };
    expect(coversOf(gone)).toEqual([]);
    expect(newLabels(gone)).toMatchObject({ launch: "Launch", flip: "Restore", flipSaid: "Restore widgets#22", flipStep: "restore" });
  });
});

const route = (over: Partial<TriageRoute> = {}): TriageRoute => ({ kind: "pr", label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-9", link: "https://app.t3.codes/threads/p/w-9", id: null, ...over });
const routed = (over: Partial<TriageRoute> = {}) =>
  newIssue("n5", "acme/widgets", 23, { disposition: "routed", reason: over.kind === "card" ? "card" : "pr", why: "PR #90 is open in worker widgets#23 PR 1/1 under widgets#23.", route: route(over) });
const closed = newIssue("n6", "acme/widgets", 24, { disposition: "closed", reason: "closed", why: "Closed on GitHub.", github: { ...newIssue("x").github, state: "closed" } });

describe("disposition", () => {
  it("filters the list by disposition and counts each one", () => {
    const all = [newIssue("n1"), newIssue("n2", "acme/gizmo", 7, { reason: "reopened" }), routed(), closed];
    expect(all.filter((i) => inShow(i, "triage")).map((i) => i.id)).toEqual(["n1", "n2"]);
    expect(all.filter((i) => inShow(i, "routed")).map((i) => i.id)).toEqual(["n5"]);
    expect(all.filter((i) => inShow(i, "closed")).map((i) => i.id)).toEqual(["n6"]);
    expect(all.filter((i) => inShow(i, "all"))).toHaveLength(4);
    expect(showCounts(all)).toEqual({ triage: 2, routed: 1, closed: 1, all: 4 });
  });

  it("says why on the row only when it is more than open and uncovered", () => {
    expect(rowWhy(newIssue("n1", "acme/widgets", 21, { reason: "open", why: "Open on GitHub, and nothing on the board covers it." }))).toBeNull();
    expect(rowWhy(newIssue("n1"))).toBeNull();
    const back = newIssue("n1", "acme/widgets", 21, { reason: "coverageEnded", why: "PR #90 merged, but GitHub still shows the issue open, and nothing else covers it." });
    expect(rowWhy(back)).toBe(back.why);
    expect(rowWhy(routed())).toBe("PR #90 is open in worker widgets#23 PR 1/1 under widgets#23.");
    expect(rowWhy(closed)).toBe("Closed on GitHub.");
    expect(rowWhy({ ...back, disposition: "dismissed", reason: "dismissed", dismissed: true })).toBeNull();
  });

  it("routes each kind to where its work is", () => {
    expect(routeOf(routed())).toMatchObject({ kind: "pr", word: "Open PR #90", said: "Follow widgets#23 in PR #90 on GitHub", href: "https://github.com/acme/widgets/pull/90" });
    expect(routeOf(routed({ kind: "worker", label: "widgets#23 PR 1/1", url: null }))).toMatchObject({ word: "Open worker", said: "Follow widgets#23 in worker widgets#23 PR 1/1", href: null, t3: "https://app.t3.codes/threads/p/w-9" });
    expect(routeOf(routed({ kind: "ticket", label: "widgets#20", url: null, thread: "th-20" }))).toMatchObject({ word: "Open widgets#20", said: "Follow widgets#23 under ticket widgets#20", thread: "th-20" });
    expect(routeOf(routed({ kind: "card", label: "widgets#23", url: null, id: "b7" }))).toMatchObject({ word: "Go to card b7", said: "Answer the card about widgets#23 in Needs you, card b7", id: "b7" });
    expect(routeOf(routed({ kind: "run", label: "epic widgets#100", url: null, link: null, thread: null, id: "run-3" }))).toMatchObject({ word: "Go to run-3", said: "Follow widgets#23 in flow run run-3 for epic widgets#100" });
    expect(routeOf(routed({ kind: "queue", label: "Flow queue", url: null, link: null, thread: null }))).toMatchObject({ word: "Go to flow queue", said: "Follow widgets#23 in the flow queue" });
    expect(routeOf(routed({ url: "javascript:alert(1)", link: "javascript:alert(1)" }))).toMatchObject({ href: null, t3: null });
    expect(routeOf(closed)).toBeNull();
    expect(routeOf(newIssue("n1"))).toBeNull();
  });

  it("offers no primary launch on a routed or closed issue", () => {
    expect(newLabels(newIssue("n1"))).toMatchObject({ primary: true, launch: "Launch" });
    expect(newLabels(routed())).toMatchObject({ primary: false, launch: "Launch anyway", launchSaid: "Launch another ticket for widgets#23, already routed: PR #90 is open in worker widgets#23 PR 1/1 under widgets#23." });
    expect(newLabels(closed)).toMatchObject({ primary: false, launch: "Launch anyway", launchSaid: "Launch another ticket for widgets#24, already closed: Closed on GitHub." });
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

  it("matches the full owner/repo#N ref and the issue URL", () => {
    const i = newIssue("n1", "acme/widgets", 21);
    const known = new Map();
    const q = (text: string) => ({ ...NO_FILTER, q: text });
    for (const text of ["acme/widgets#21", "ACME/Widgets#21", "https://github.com/acme/widgets/issues/21"]) expect(matches(newDesc(i), q(text), known)).toBe(true);
    for (const text of ["acme/gizmo#21", "https://github.com/acme/widgets/issues/22"]) expect(matches(newDesc(i), q(text), known)).toBe(false);
  });
});
