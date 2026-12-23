import { cardThread } from "../api/board";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { MarkState } from "./Mark";
import { coverPr, coversOf, evidenceRouteOf, newAt, type RouteView } from "./newIssues";
import { livePr, PR_KIND, prVerdict } from "./prs";
import { rowState, workerState, type RowState, type Ticket, type TreePr } from "./tickets";

export type SortedPlace = "look" | "covered" | "closed" | "dismissed";

export interface SortedReport {
  i: NewIssueView;
  place: SortedPlace;
  mark: MarkState;
  word: string;
  why: string | null;
  at: string | null;
  route: RouteView | null;
}

export type SortedReports = Readonly<Record<SortedPlace, readonly SortedReport[]>> & { unread: number };

const WORK_WORD: Readonly<Record<RowState, readonly [MarkState, string]>> = {
  need: ["need", "needs you"],
  blocked: ["fail", "blocked"],
  fail: ["fail", "failed"],
  run: ["run", "running"],
  launch: ["launch", "starting"],
  wait: ["wait", "waiting"],
  pause: ["pause", "paused"],
  idle: ["idle", "idle"],
  done: ["idle", "finished"],
};

const PR_WORD: Readonly<Record<string, string>> = {
  ready: "PR ready",
  queued: "PR queued",
  checksPending: "PR in CI",
  review: "PR in review",
  draft: "Draft PR",
  behind: "PR behind",
  failing: "PR failing",
  checksFailing: "PR failing CI",
  conflict: "PR conflict",
  changes: "PR needs changes",
};

const RANK: Readonly<Record<RouteView["kind"], number>> = { card: 0, pr: 1, worker: 2, ticket: 3, run: 4, queue: 5 };

const stuck = (st: RowState) => st === "need" || st === "blocked" || st === "fail";

const time = (iso: string | null | undefined) => Date.parse(iso ?? "") || 0;

export function closedAtOf(i: NewIssueView): string | null {
  return i.github.closedAt ?? [...i.github.history].reverse().find((h) => h.state === "closed")?.seenAt ?? null;
}

interface Work {
  ticket: Ticket;
  noun: "Worker" | "Ticket";
  state: RowState;
}

function workOf(thread: string | null, tickets: readonly Ticket[], cards: readonly PlacedCard[]): Work | null {
  if (!thread) return null;
  const about = (t: string | null | undefined) => (t ? cards.filter((c) => !c.resolved && (cardThread(c) === t || c.ticket === t)) : []);
  for (const ticket of tickets) {
    if (ticket.done) continue;
    if (ticket.thread === thread) return { ticket, noun: "Ticket", state: rowState(ticket, about(ticket.thread)) };
    const w = (ticket.workers ?? []).find((x) => x.thread === thread);
    if (!w) continue;
    const own = about(w.thread);
    return { ticket, noun: "Worker", state: own.length ? "need" : workerState(w, about(ticket.thread)) };
  }
  return null;
}

function prOf(route: RouteView, i: NewIssueView, ticket: Ticket | undefined): TreePr | null {
  const seen = [...(ticket ? [ticket, ...(ticket.workers ?? [])] : []).flatMap((w) => [w.pr, ...(w.otherPrs ?? [])]), ...coversOf(i).map(coverPr)];
  return seen.map((pr) => livePr(pr)).find((pr) => pr?.url === route.href) ?? null;
}

function openCover(i: NewIssueView): boolean {
  return coversOf(i).some((c) => c.kind === "worker" || (c.kind === "pr" && (coverPr(c)?.state ?? "open") === "open"));
}

function placeOf(i: NewIssueView, tickets: readonly Ticket[], cards: readonly PlacedCard[]): SortedReport {
  const route = evidenceRouteOf(i);
  const put = (place: SortedPlace, mark: MarkState, word: string, why: string | null = null, at: string | null = null): SortedReport => ({ i, place, mark, word, why, at, route });
  const lost = i.github.stale?.reason;
  if (lost === "notFound") return put("look", "alert", "Not found", "GitHub no longer finds this issue.");
  if (lost === "identity") return put("look", "alert", "Issue changed", "GitHub now shows another issue at this address.");
  if (i.disposition === "closed") {
    return openCover(i) ? put("look", "need", "Work still open", "The issue is closed, but work on it is not.", closedAtOf(i)) : put("closed", "closed", "Closed", null, closedAtOf(i));
  }
  if (!route) return put("covered", "wait", "Covered", i.why || null);
  if (route.kind === "card") return put("look", "need", "Needs you", i.why || null);
  if (route.kind === "queue") return put("covered", "wait", "Queued");
  if (route.kind === "run") return put("covered", "wait", "In a flow run", route.label);
  const work = workOf(route.thread, tickets, cards);
  if (route.kind === "pr") {
    const pr = prOf(route, i, work?.ticket);
    const verdict = pr ? prVerdict(pr) : "open";
    const [station, mark] = PR_KIND[verdict] ?? PR_KIND.open!;
    if (station === "blocked") return put("look", "fail", PR_WORD[verdict] ?? "PR blocked", work?.ticket.label ?? null);
    if (work && stuck(work.state)) return put("look", WORK_WORD[work.state][0], `${work.noun} ${WORK_WORD[work.state][1]}`, work.ticket.label);
    return put("covered", PR_WORD[verdict] ? mark : "pr-review", PR_WORD[verdict] ?? "Open PR");
  }
  if (!work) return put("covered", "wait", route.kind === "ticket" ? "Parent ticket" : "With a worker", route.label);
  if (stuck(work.state)) return put("look", WORK_WORD[work.state][0], `${route.kind === "ticket" ? "Ticket" : work.noun} ${WORK_WORD[work.state][1]}`, route.label);
  if (route.kind === "ticket") return put("covered", "wait", "Parent ticket", route.label);
  if (work.noun === "Ticket") return put("covered", "launch", "Worker starting", route.label);
  const [mark, word] = WORK_WORD[work.state];
  return put("covered", mark, `Worker ${word}`, route.label);
}

export function sortedReports(open: readonly NewIssueView[], gone: readonly NewIssueView[], tickets: readonly Ticket[], cards: readonly PlacedCard[]): SortedReports {
  const all = open.filter((i) => !i.dismissed && i.disposition !== "dismissed" && i.disposition !== "triage").map((i) => placeOf(i, tickets, cards));
  const at = (place: SortedPlace) => all.filter((r) => r.place === place);
  const recent = (a: SortedReport, b: SortedReport) => newAt(b.i) - newAt(a.i);
  return {
    look: at("look").sort(recent),
    covered: at("covered").sort((a, b) => (a.route ? RANK[a.route.kind] : 9) - (b.route ? RANK[b.route.kind] : 9) || recent(a, b)),
    closed: at("closed").sort((a, b) => time(b.at ?? b.i.at) - time(a.at ?? a.i.at)),
    dismissed: gone
      .map((i): SortedReport => ({ i, place: "dismissed", mark: "idle", word: "Dismissed", why: null, at: i.dismissedAt ?? null, route: null }))
      .sort((a, b) => time(b.at ?? b.i.at) - time(a.at ?? a.i.at)),
    unread: all.filter((r) => r.i.github.stale?.reason === "failed").length,
  };
}
