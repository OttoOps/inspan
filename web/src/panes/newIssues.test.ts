import { describe, expect, it } from "vitest";
import type { IssueCover } from "../api/generated/IssueCover";
import { filtering, matches, NO_FILTER } from "../filter/match";
import { newIssue } from "../test/fixtures";
import { coverHref, coverOf, coversOf, newDesc, newGroups, newLabels } from "./newIssues";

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
