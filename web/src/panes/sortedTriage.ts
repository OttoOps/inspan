import { cardThread } from "../api/board";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { MarkState } from "./Mark";
import { isFail, safeUrl } from "./needs";
import { coverLive, coverPr, coverRoute, coversOf, evidenceRouteOf, newAt, newLabels, type NewLabels, type RouteView } from "./newIssues";
import { livePr, loosePrs, PR_KIND, prIdentity, prVerdict } from "./prs";
import { rowState, workerState, type RowState, type Ticket, type TreePr } from "./tickets";

export type SortedPlace = "look" | "covered" | "closed" | "dismissed";

export interface SortedReport {
  i: NewIssueView;
  place: SortedPlace;
  mark: MarkState;
  word: string;
  why: string | null;
  at: string | null;
  exact: boolean;
  route: RouteView | null;
}

export interface SortedInput {
  open: readonly NewIssueView[];
  dismissed: readonly NewIssueView[];
  tickets: readonly Ticket[];
  cards: readonly PlacedCard[];
  loose: readonly JsonValue[];
}

export type SortedBoard = Pick<SortedInput, "tickets" | "cards" | "loose">;
type WorkState = RowState | "unread";

export type SortedReports = Readonly<Record<SortedPlace, readonly SortedReport[]>> & { unread: number };

const WORK_WORD: Readonly<Record<WorkState, readonly [MarkState, string]>> = {
  need: ["need", "needs you"],
  blocked: ["fail", "blocked"],
  fail: ["fail", "failed"],
  run: ["run", "running"],
  launch: ["launch", "starting"],
  wait: ["wait", "waiting"],
  pause: ["pause", "paused"],
  idle: ["idle", "idle"],
  done: ["idle", "finished"],
  unread: ["idle", "status unknown"],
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

const LOST: Readonly<Record<"notFound" | "identity", readonly [string, string]>> = {
  notFound: ["Not found", "GitHub no longer finds this issue."],
  identity: ["Issue changed", "GitHub now shows another issue at this address."],
};

const RANK: Readonly<Record<RouteView["kind"], number>> = { card: 0, pr: 1, worker: 2, ticket: 3, run: 4, queue: 5 };

const stuck = (st: WorkState) => st === "need" || st === "blocked" || st === "fail";

const time = (iso: string | null | undefined) => Date.parse(iso ?? "") || 0;

const valid = (iso: string | null | undefined) => (time(iso) ? iso! : null);

function closeOf(i: NewIssueView): { at: string | null; exact: boolean } {
  const seen = (state: string) => valid([...i.github.history].reverse().find((h) => h.state === state)?.seenAt);
  const at = valid(i.github.closedAt);
  return at && time(at) >= time(seen("open")) ? { at, exact: true } : { at: seen("closed"), exact: false };
}

export function lostOf(i: NewIssueView): "notFound" | "identity" | null {
  const reason = i.github.stale?.reason;
  return reason === "notFound" || reason === "identity" ? reason : null;
}

const urlId = (url: string | null | undefined) => (safeUrl(url) ? prIdentity(url!) : null);

export function mergedAgain({ i, route }: SortedReport): boolean {
  const id = urlId(route?.href);
  return !!id && coversOf(i).some((c) => c.kind === "merged" && urlId(coverPr(c)?.url) === id);
}

interface Work {
  ticket: Ticket;
  noun: "Worker" | "Ticket";
  state: WorkState;
}

function workOf(thread: string | null, { tickets, cards }: SortedBoard): Work | null {
  if (!thread) return null;
  const due = cards.filter((c) => !c.resolved);
  for (const ticket of tickets) {
    if (ticket.done) continue;
    const about = ticket.thread ? due.filter((c) => cardThread(c) === ticket.thread || c.ticket === ticket.thread) : [];
    if (ticket.thread === thread) {
      const state = rowState(ticket, about);
      return { ticket, noun: "Ticket", state: ticket.status === "unknown" && !stuck(state) ? "unread" : state };
    }
    const w = (ticket.workers ?? []).find((x) => x.thread === thread);
    if (!w) continue;
    const own = due.filter((c) => c.worker?.thread === thread || c.exception?.thread === thread || c.ticket === thread);
    const state = own.length ? (own.some(isFail) ? "blocked" : "need") : w.status === "unknown" && !w.done ? "unread" : workerState(w, about);
    return { ticket, noun: "Worker", state };
  }
  return null;
}

function prOf(route: RouteView, i: NewIssueView, ticket: Ticket | undefined, { loose }: SortedBoard): TreePr | null {
  const id = urlId(route.href);
  const seen = [
    ...(ticket ? [ticket, ...(ticket.workers ?? [])] : []).flatMap((w) => [w.pr, ...(w.otherPrs ?? [])]),
    ...loosePrs(loose),
    ...coversOf(i).map(coverPr),
  ];
  return (id && seen.map((pr) => livePr(pr)).find((pr) => urlId(pr?.url) === id)) || null;
}

const put = (i: NewIssueView, route: RouteView | null, place: SortedPlace, mark: MarkState, word: string, why: string | null = null): SortedReport => ({ i, place, mark, word, why, at: null, exact: true, route });

function judge(i: NewIssueView, route: RouteView, board: SortedBoard): SortedReport {
  const as = (place: SortedPlace, mark: MarkState, word: string, why: string | null = null) => put(i, route, place, mark, word, why);
  if (route.kind === "card") return as("look", "need", "Needs you", i.why || null);
  if (route.kind === "queue") return as("covered", "wait", "Queued");
  if (route.kind === "run") return as("covered", "wait", "Held by a flow run", i.why || route.label);
  const work = workOf(route.worker ?? route.thread, board);
  if (route.kind === "pr") {
    const pr = prOf(route, i, work?.ticket, board);
    const verdict = pr ? prVerdict(pr) : "open";
    const [station, mark] = PR_KIND[verdict] ?? PR_KIND.open!;
    if (station === "blocked") return as("look", "fail", PR_WORD[verdict] ?? "PR blocked", work ? `under ${work.ticket.label}` : null);
    if (work && stuck(work.state)) return as("look", WORK_WORD[work.state][0], `${work.noun} ${WORK_WORD[work.state][1]}`, `under ${work.ticket.label}`);
    return as("covered", PR_WORD[verdict] ? mark : "pr-review", PR_WORD[verdict] ?? "Open PR");
  }
  const by = `${route.kind === "ticket" ? "under" : "in"} ${route.label}`;
  if (!work) return as("covered", "wait", route.kind === "ticket" ? "Parent ticket" : "With a worker", by);
  if (stuck(work.state)) return as("look", WORK_WORD[work.state][0], `${work.noun} ${WORK_WORD[work.state][1]}`, by);
  if (route.kind === "ticket") return as("covered", "wait", "Parent ticket", by);
  if (work.noun === "Ticket") return as("covered", "launch", "Worker starting", by);
  const [mark, word] = WORK_WORD[work.state];
  return as("covered", mark, `Worker ${word}`, by);
}

function placeOf(i: NewIssueView, board: SortedBoard): SortedReport {
  const lead = evidenceRouteOf(i);
  const live = coversOf(i).filter(coverLive);
  const judged = [...(lead ? [lead] : []), ...live.flatMap((c) => coverRoute(i, c) ?? [])].map((r) => judge(i, r, board));
  const first = judged.find((r) => r.place === "look") ?? judged[0] ?? null;
  const lost = lostOf(i);
  if (lost) return put(i, i.disposition === "routed" || live.length ? (first?.route ?? null) : null, "look", "alert", ...LOST[lost]);
  if (i.disposition === "closed") {
    const close = closeOf(i);
    const word = close.at && !close.exact ? "Seen closed" : "Closed";
    return { ...(live.length ? put(i, first?.route ?? null, "look", "need", "Work still open", "The issue is closed, but work on it is not.") : put(i, lead, "closed", "closed", word)), ...close };
  }
  return first ?? put(i, null, "covered", "wait", "Covered", i.why || null);
}

export function labelsOn(i: NewIssueView, board: SortedBoard): NewLabels {
  const L = newLabels(i);
  if (i.dismissed || (i.disposition !== "routed" && i.disposition !== "closed")) return L;
  const { route } = placeOf(i, board);
  return { ...L, route, primary: route ? "route" : lostOf(i) ? "review" : "none" };
}

export function sortedReports({ open, dismissed, ...board }: SortedInput): SortedReports {
  const all = open.filter((i) => !i.dismissed && i.disposition !== "dismissed" && i.disposition !== "triage").map((i) => placeOf(i, board));
  const at = (place: SortedPlace) => all.filter((r) => r.place === place);
  const recent = (a: SortedReport, b: SortedReport) => newAt(b.i) - newAt(a.i);
  const latest = (a: SortedReport, b: SortedReport) => time(b.at ?? b.i.at) - time(a.at ?? a.i.at);
  return {
    look: at("look").sort(recent),
    covered: at("covered").sort((a, b) => (a.route ? RANK[a.route.kind] : 9) - (b.route ? RANK[b.route.kind] : 9) || recent(a, b)),
    closed: at("closed").sort(latest),
    dismissed: dismissed
      .map((i): SortedReport => ({ i, place: "dismissed", mark: "idle", word: "Dismissed", why: null, at: valid(i.dismissedAt), exact: true, route: null }))
      .sort(latest),
    unread: all.filter((r) => r.i.github.stale?.reason === "failed").length,
  };
}
