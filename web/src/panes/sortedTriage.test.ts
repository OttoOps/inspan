import { describe, expect, it } from "vitest";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { ReportGithub } from "../api/generated/ReportGithub";
import type { TriageRoute } from "../api/generated/TriageRoute";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { card, newIssue } from "../test/fixtures";
import { pr, ticket, worker } from "../test/tickets";
import { sortedReports, sortedRoute, type SortedInput } from "./sortedTriage";
import type { Ticket, TreeWorker } from "./tickets";

const github = (over: Partial<ReportGithub> = {}): ReportGithub => ({ ...newIssue("x").github, state: "open", ...over });
const route = (over: Partial<TriageRoute>): TriageRoute => ({ kind: "worker", label: "widgets#20 PR 1/1", url: null, thread: "w-20", link: null, id: null, ...over });
const cover = (over: Partial<IssueCover> = {}): IssueCover => ({ kind: "worker", ticket: "widgets#20", ticketThread: "th-20", worker: "widgets#20 PR 1/1", thread: "w-20", link: null, status: "running", pr: null, ...over });
const routed = (r: Partial<TriageRoute>, over: Partial<NewIssueView> = {}) =>
  newIssue("n1", "acme/widgets", 21, { disposition: "routed", reason: r.kind === "queue" ? "queued" : (r.kind ?? "worker"), github: github(), route: route(r), ...over });
const closed = (over: Partial<NewIssueView> = {}) => newIssue("n1", "acme/widgets", 21, { disposition: "closed", reason: "closed", github: github({ state: "closed", closedAt: "2026-12-01T09:00:00Z" }), ...over });
const tree = (w: Partial<TreeWorker> = {}, t: Partial<Ticket> = {}) => [ticket(20, { status: "running", workers: [worker("w-20", { status: "running", ...w })], ...t }) as unknown as Ticket];

const board = (over: Partial<SortedInput>): SortedInput => ({ open: [], dismissed: [], tickets: [], cards: [], loose: [], ...over });
const only = (i: NewIssueView, tickets: readonly Ticket[] = [], cards: readonly PlacedCard[] = [], loose: readonly JsonValue[] = []) => {
  const out = sortedReports(board({ open: [i], tickets, cards, loose }));
  const all = [...out.look, ...out.covered, ...out.closed];
  expect(all).toHaveLength(1);
  return all[0]!;
};

describe("where a report went", () => {
  it("says how the covering worker, ticket or queue is doing", () => {
    expect(only(routed({}), tree())).toMatchObject({ place: "covered", mark: "run", word: "Worker running", why: "widgets#20 PR 1/1" });
    expect(only(routed({ thread: "th-20" }), tree())).toMatchObject({ place: "covered", mark: "launch", word: "Worker starting" });
    expect(only(routed({ kind: "ticket", label: "widgets#20", thread: "th-20" }), tree())).toMatchObject({ place: "covered", mark: "wait", word: "Parent ticket", why: "widgets#20" });
    expect(only(routed({ kind: "queue", label: "Flow queue", thread: null }))).toMatchObject({ place: "covered", word: "Queued" });
    const cancelled = "Flow run r1 for epic widgets#100 was cancelled and holds it until its opt-in label comes off.";
    expect(only(routed({ kind: "run", label: "epic widgets#100", thread: null, id: "r1" }, { why: cancelled }))).toMatchObject({ place: "covered", word: "Held by a flow run", why: cancelled });
    expect(only(routed({}), tree({ status: "unknown" }))).toMatchObject({ place: "covered", mark: "idle", word: "Worker status unknown" });
    expect(only(routed({}))).toMatchObject({ place: "covered", word: "With a worker" });
  });

  it("asks for a second look when the covering work needs you, is blocked or failed", () => {
    expect(only(routed({}), tree({ status: "failed" }))).toMatchObject({ place: "look", mark: "fail", word: "Worker failed" });
    const relayed = { ticket: "th-20", worker: { thread: "w-20", label: "widgets#20 PR 1/1", link: null, gate: "blocked" } };
    expect(only(routed({}), tree({ status: "idle" }), [card({ kind: "blocker", ...relayed })])).toMatchObject({ place: "look", mark: "fail", word: "Worker blocked" });
    expect(only(routed({}), tree({ status: "idle" }), [card({ kind: "question", ...relayed })])).toMatchObject({ place: "look", mark: "need", word: "Worker needs you" });
    expect(only(routed({}), tree(), [card({ kind: "blocker", ...relayed, worker: { ...relayed.worker, thread: "w-21" } })])).toMatchObject({ place: "covered", word: "Worker running" });
    expect(only(routed({ kind: "card", label: "widgets#21", thread: null, id: "c1" }, { why: "Card c1 asks about it." }))).toMatchObject({ place: "look", mark: "need", word: "Needs you", why: "Card c1 asks about it." });
  });

  it("names the covering pull request's state and flags one that cannot move", () => {
    const about = (verdict: string) => {
      const p = pr(90, { verdict });
      return only(routed({ kind: "pr", label: "PR #90", url: p.url }, { coveredBy: [cover({ kind: "pr", pr: { url: p.url!, number: 90, state: "open" } })] }), tree({ pr: p }));
    };
    expect(about("review")).toMatchObject({ place: "covered", word: "PR in review" });
    expect(about("ready")).toMatchObject({ place: "covered", mark: "pr-green", word: "PR ready" });
    expect(about("conflict")).toMatchObject({ place: "look", mark: "fail", word: "PR conflict", why: "widgets#20" });
    expect(about("checksFailing")).toMatchObject({ place: "look", word: "PR failing CI" });
  });

  it("reads a standalone pull request's verdict from the board, by its exact address", () => {
    const url = "https://github.com/acme/widgets/pull/90";
    const i = routed({ kind: "pr", label: "PR #90", url, thread: "t-9" }, { coveredBy: [cover({ kind: "pr", ticket: "", ticketThread: "", worker: "", thread: "t-9", pr: { url, number: 90, state: "open" } })] });
    expect(only(i, [], [], [pr(90, { verdict: "checksFailing" }) as unknown as JsonValue])).toMatchObject({ place: "look", mark: "fail", word: "PR failing CI" });
    expect(only(i, [], [], [pr(90, { url: "https://github.com/acme/gizmo/pull/90", verdict: "conflict" }) as unknown as JsonValue])).toMatchObject({ place: "covered", word: "Open PR" });
  });

  it("flags a closed issue only while work on it is still open", () => {
    expect(only(closed())).toMatchObject({ place: "closed", mark: "closed", word: "Closed", at: "2026-12-01T09:00:00Z" });
    expect(only(closed({ coveredBy: [cover({ kind: "merged", pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" } })] }))).toMatchObject({ place: "closed" });
    expect(only(closed({ coveredBy: [cover()] }))).toMatchObject({ place: "look", mark: "need", word: "Work still open" });
    const change = (state: string) => cover({ kind: "pr", pr: { url: "https://github.com/acme/widgets/pull/90", number: 90, state } });
    expect(only(closed({ coveredBy: [change("queued")] }))).toMatchObject({ place: "look", word: "Work still open" });
    for (const state of ["closed", "ended"]) expect(only(closed({ coveredBy: [change(state)] })).place).toBe("closed");
  });

  it("leads to live work past a merged pull request, and never repeats the merged one", () => {
    const merged = cover({ kind: "merged", pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" } });
    expect(sortedRoute(closed({ coveredBy: [merged] }))).toBeNull();
    expect(sortedRoute(closed({ coveredBy: [merged, cover()] }))).toMatchObject({ kind: "ticket", thread: "th-20" });
    expect(sortedRoute(routed({ kind: "card", label: "widgets#21", thread: null, id: "c1" }, { coveredBy: [merged] }))).toMatchObject({ kind: "card", id: "c1" });
  });

  it("tells a close GitHub dated from one it only saw, and drops a date it cannot read", () => {
    const seen = { state: "closed" as const, closedAt: null, history: [{ state: "closed" as const, seenAt: "2026-12-01T08:00:00Z" }] };
    expect(only(closed({ github: github(seen) }))).toMatchObject({ word: "Seen closed", at: "2026-12-01T08:00:00Z", exact: false });
    expect(only(closed({ github: github({ ...seen, closedAt: "soon" }) }))).toMatchObject({ word: "Seen closed", exact: false });
    expect(only(closed({ github: github({ state: "closed", closedAt: "soon", history: [] }) }))).toMatchObject({ word: "Closed", at: null });
  });

  it("flags an issue GitHub lost or swapped, and counts a failed check without flagging it", () => {
    const lost = (reason: "notFound" | "identity" | "failed") => closed({ github: github({ state: "closed", stale: { since: "2026-12-01T09:00:00Z", last: "2026-12-01T10:00:00Z", reason } }) });
    expect(only(lost("notFound"))).toMatchObject({ place: "look", word: "Not found" });
    expect(only(lost("identity"))).toMatchObject({ place: "look", word: "Issue changed" });
    expect(only(lost("failed"))).toMatchObject({ place: "closed" });
    expect(sortedReports(board({ open: [lost("failed")] })).unread).toBe(1);
    expect(sortedRoute(routed({}, { github: github({ stale: { since: "2026-12-01T09:00:00Z", last: "2026-12-01T10:00:00Z", reason: "identity" } }) }))).toBeNull();
  });

  it("orders closed and dismissed reports by when that happened, and leaves out reports still to triage", () => {
    const shut = (id: string, at: string) => closed({ id, github: github({ state: "closed", closedAt: at }) });
    const gone = (id: string, at: string) => newIssue(id, "acme/widgets", 30, { dismissed: true, disposition: "dismissed", reason: "dismissed", dismissedAt: at });
    const out = sortedReports(
      board({
        open: [shut("a", "2026-12-01T07:00:00Z"), shut("b", "2026-12-01T09:00:00Z"), newIssue("t")],
        dismissed: [gone("c", "2026-12-01T06:00:00Z"), gone("d", "2026-12-01T08:00:00Z")],
      }),
    );
    expect(out.closed.map((r) => r.i.id)).toEqual(["b", "a"]);
    expect(out.dismissed.map((r) => r.i.id)).toEqual(["d", "c"]);
    expect([...out.look, ...out.covered]).toEqual([]);
  });
});
