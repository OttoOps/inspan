import { describe, expect, it } from "vitest";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { ReportGithub } from "../api/generated/ReportGithub";
import type { TriageRoute } from "../api/generated/TriageRoute";
import { card, newIssue } from "../test/fixtures";
import { pr, ticket, worker } from "../test/tickets";
import { sortedReports } from "./sortedTriage";
import type { Ticket, TreeWorker } from "./tickets";

const github = (over: Partial<ReportGithub> = {}): ReportGithub => ({ ...newIssue("x").github, state: "open", ...over });
const route = (over: Partial<TriageRoute>): TriageRoute => ({ kind: "worker", label: "widgets#20 PR 1/1", url: null, thread: "w-20", link: null, id: null, ...over });
const cover = (over: Partial<IssueCover> = {}): IssueCover => ({ kind: "worker", ticket: "widgets#20", ticketThread: "th-20", worker: "widgets#20 PR 1/1", thread: "w-20", link: null, status: "running", pr: null, ...over });
const routed = (r: Partial<TriageRoute>, over: Partial<NewIssueView> = {}) =>
  newIssue("n1", "acme/widgets", 21, { disposition: "routed", reason: r.kind === "queue" ? "queued" : (r.kind ?? "worker"), github: github(), route: route(r), ...over });
const closed = (over: Partial<NewIssueView> = {}) => newIssue("n1", "acme/widgets", 21, { disposition: "closed", reason: "closed", github: github({ state: "closed", closedAt: "2026-12-01T09:00:00Z" }), ...over });
const tree = (w: Partial<TreeWorker> = {}, t: Partial<Ticket> = {}) => [ticket(20, { status: "running", workers: [worker("w-20", { status: "running", ...w })], ...t }) as unknown as Ticket];

const only = (i: NewIssueView, tickets: readonly Ticket[] = [], cards: readonly PlacedCard[] = []) => {
  const out = sortedReports([i], [], tickets, cards);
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
    expect(only(routed({ kind: "run", label: "epic widgets#100", thread: null, id: "r1" }))).toMatchObject({ place: "covered", word: "In a flow run", why: "epic widgets#100" });
    expect(only(routed({}))).toMatchObject({ place: "covered", word: "With a worker" });
  });

  it("asks for a second look when the covering work needs you, is blocked or failed", () => {
    expect(only(routed({}), tree({ status: "failed" }))).toMatchObject({ place: "look", mark: "fail", word: "Worker failed" });
    expect(only(routed({}), tree(), [card({ kind: "blocker", ticket: "w-20" })])).toMatchObject({ place: "look", mark: "need", word: "Worker needs you" });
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

  it("flags a closed issue only while work on it is still open", () => {
    expect(only(closed())).toMatchObject({ place: "closed", mark: "closed", word: "Closed", at: "2026-12-01T09:00:00Z" });
    expect(only(closed({ coveredBy: [cover({ kind: "merged", pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" } })] }))).toMatchObject({ place: "closed" });
    expect(only(closed({ coveredBy: [cover()] }))).toMatchObject({ place: "look", mark: "need", word: "Work still open" });
  });

  it("flags an issue GitHub lost or swapped, and counts a failed check without flagging it", () => {
    const lost = (reason: "notFound" | "identity" | "failed") => closed({ github: github({ state: "closed", stale: { since: "2026-12-01T09:00:00Z", last: "2026-12-01T10:00:00Z", reason } }) });
    expect(only(lost("notFound"))).toMatchObject({ place: "look", word: "Not found" });
    expect(only(lost("identity"))).toMatchObject({ place: "look", word: "Issue changed" });
    expect(only(lost("failed"))).toMatchObject({ place: "closed" });
    expect(sortedReports([lost("failed")], [], [], []).unread).toBe(1);
  });

  it("orders closed and dismissed reports by when that happened, and leaves out reports still to triage", () => {
    const shut = (id: string, at: string) => closed({ id, github: github({ state: "closed", closedAt: at }) });
    const gone = (id: string, at: string) => newIssue(id, "acme/widgets", 30, { dismissed: true, disposition: "dismissed", reason: "dismissed", dismissedAt: at });
    const out = sortedReports(
      [shut("a", "2026-12-01T07:00:00Z"), shut("b", "2026-12-01T09:00:00Z"), newIssue("t")],
      [gone("c", "2026-12-01T06:00:00Z"), gone("d", "2026-12-01T08:00:00Z")],
      [],
      [],
    );
    expect(out.closed.map((r) => r.i.id)).toEqual(["b", "a"]);
    expect(out.dismissed.map((r) => r.i.id)).toEqual(["d", "c"]);
    expect([...out.look, ...out.covered]).toEqual([]);
  });
});
