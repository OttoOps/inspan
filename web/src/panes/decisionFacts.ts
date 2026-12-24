import { cardThread } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { changeNum } from "../forge";
import type { MarkState } from "./Mark";
import { type FlowIndex, isFail, isMergeGate, refKey, ticketOf, tileKind } from "./needs";
import { livePr, PR_KIND, prIdentity, prVerdict, type LivePr } from "./prs";
import { prsOf, ticketsOf, type Ticket } from "./tickets";

export type Sign = "pass" | "fail" | "run" | "unknown" | "plain";

export interface Check {
  sign: Sign;
  word: string;
}

export interface Verdict {
  mark: MarkState | "unknown";
  word: string;
  ready: boolean;
  ci?: "pending" | "failing";
}

export interface Facts {
  verdict: Verdict;
  checks: Check[];
}

export type Fate = "main" | "hold" | "worker" | "drop" | "dismiss";

const MERGE_WORD: Readonly<Record<string, string>> = {
  ready: "Ready to merge",
  queued: "In the merge queue",
  merged: "Already merged",
  closed: "PR is closed",
  checksPending: "Checks still running",
  checksFailing: "Checks failing",
  failing: "Checks failing",
  conflict: "Has conflicts",
  changes: "Changes requested",
  draft: "Still a draft",
  behind: "Behind its base",
};

const NO_CHECKS: Verdict = { mark: "unknown", word: "No checks reported", ready: false };
const NOT_KNOWN: Verdict = { mark: "unknown", word: "PR state not known", ready: false };

export function treePr(url: string | null, tree: readonly JsonValue[]): LivePr | null {
  if (!url) return null;
  const id = prIdentity(url);
  for (const t of ticketsOf(tree)) {
    const hit = prsOf(t).map(livePr).find((p) => p && prIdentity(p.url) === id);
    if (hit) return hit;
  }
  return null;
}

export function askedPr(card: PlacedCard, t: Ticket): LivePr | null {
  const prs = prsOf(t).flatMap((p) => livePr(p) ?? []);
  if (new Set(prs.map((p) => prIdentity(p.url))).size < 2) return prs[0] ?? null;
  const said = new Set(card.text.split(/\s+/).map(prIdentity));
  return prs.find((p) => said.has(prIdentity(p.url))) ?? null;
}

const moved = (pr: LivePr | null, head: string | null) => {
  const live = pr?.head?.toLowerCase();
  return !!head && !!live && !live.startsWith(head) && !head.startsWith(live);
};

export function mergeChecks(pr: LivePr | null, head: string | null, offline = false): Check[] {
  const r = pr?.readiness;
  const pass = offline ? "plain" : "pass";
  const out: Check[] = [];
  const unknown: string[] = [];
  if (moved(pr, head)) out.push({ sign: "fail", word: `New commits since ${head?.slice(0, 7)}` });
  if (r?.checks === "passing") out.push({ sign: pass, word: offline ? "Checks passed" : "Checks pass" });
  else if (r?.checks === "failing") out.push({ sign: "fail", word: offline ? "Checks failed" : "Checks failing" });
  else if (r?.checks === "pending") out.push(offline ? { sign: "plain", word: "Checks were running" } : { sign: "run", word: "Checks running" });
  else unknown.push("checks");
  const merge = r?.mergeStateStatus ?? "";
  if (["CLEAN", "HAS_HOOKS", "UNSTABLE"].includes(merge)) out.push({ sign: pass, word: "No conflicts" });
  else if (merge === "DIRTY") out.push({ sign: "fail", word: "Has conflicts" });
  else if (merge === "BEHIND") out.push(offline ? { sign: "plain", word: "Was behind its base" } : { sign: "run", word: "Behind its base" });
  else unknown.push("conflicts");
  if (r?.reviewDecision === "APPROVED") out.push({ sign: pass, word: "Approved" });
  else if (r?.reviewDecision === "CHANGES_REQUESTED") out.push({ sign: "fail", word: "Changes requested" });
  else if (r?.reviewDecision === "REVIEW_REQUIRED") out.push(offline ? { sign: "plain", word: "Review required" } : { sign: "run", word: "Needs a review" });
  else unknown.push("review");
  unknown.push("size");
  const last = unknown.pop();
  const said = unknown.length ? `${unknown.join(", ")} and ${last}` : last;
  return [...out, { sign: "unknown", word: `${said?.charAt(0).toUpperCase()}${said?.slice(1)} not known` }];
}

function mergeVerdict(pr: LivePr | null, head: string | null): Verdict {
  if (!pr) return NOT_KNOWN;
  if (moved(pr, head)) return { mark: "alert", word: "Changed since it asked", ready: false };
  const said = prVerdict(pr);
  const checks = pr.readiness?.checks;
  if (said === "ready" && checks !== "failing" && checks !== "pending" && checks !== "passing") return NO_CHECKS;
  const v = said === "ready" && checks === "failing" ? "checksFailing" : said === "ready" && checks === "pending" ? "checksPending" : said;
  const known = MERGE_WORD[v];
  if (known) {
    const ci = v === "checksPending" ? "pending" : v === "checksFailing" || v === "failing" ? "failing" : undefined;
    return { mark: v === "merged" ? "pr-merged" : (PR_KIND[v]?.[1] ?? "pr-open"), word: known, ready: v === "ready", ci };
  }
  if (pr.readiness?.reviewDecision === "REVIEW_REQUIRED") return { mark: "pr-review", word: "Needs a review", ready: false };
  if (pr.readiness?.mergeStateStatus === "BLOCKED") return { mark: "alert", word: "Merge blocked", ready: false };
  return NOT_KNOWN;
}

const SIGN: Readonly<Record<string, Sign>> = { blocked: "fail", ready: "pass", merged: "pass", review: "run" };

function ticketPr(card: PlacedCard, tree: readonly JsonValue[]): Check[] {
  const t = ticketOf(card, tree) as Ticket | null;
  const seen = new Map((t ? prsOf(t) : []).map(livePr).flatMap((p) => (p ? [[prIdentity(p.url), p] as const] : [])));
  const [pr] = seen.values();
  if (seen.size !== 1 || !pr) return [];
  const [kind, mark, word] = PR_KIND[prVerdict(pr)] ?? [];
  const sign = mark === "pr-open" ? "plain" : SIGN[kind ?? ""];
  return sign && word && word !== "open" ? [{ sign, word: `PR ${changeNum(pr)} ${word}` }] : [];
}

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

export function factsOf(card: PlacedCard, url: string | null, tree: readonly JsonValue[], snapshotAt?: string | null): Facts {
  if (isMergeGate(card)) {
    const pr = treePr(url, tree);
    const head = /\bat (?:head )?([0-9a-f]{7,40})\b/i.exec(card.text)?.[1]?.toLowerCase() ?? null;
    const verdict = mergeVerdict(pr, head);
    const offline = snapshotAt !== undefined;
    const checks = mergeChecks(pr, head, offline);
    if (offline && verdict.ready) {
      const word = snapshotAt ? `Was ready at ${snapshotAt}` : "Last reported ready";
      return { verdict: { mark: "unknown", word, ready: false }, checks };
    }
    if (offline && verdict.ci === "pending") {
      const word = snapshotAt ? `Checks pending at ${snapshotAt}` : "Checks were pending";
      return { verdict: { mark: "unknown", word, ready: false }, checks };
    }
    if (offline && verdict.ci === "failing") {
      const word = snapshotAt ? `Checks failing at ${snapshotAt}` : "Last checks failed";
      return { verdict: { ...verdict, word }, checks };
    }
    return { verdict, checks };
  }
  const kind = card.exception ? "One-time exception" : tileKind(card);
  if (isFail(card)) return { verdict: { mark: "fail", word: kind ?? "Blocker", ready: false }, checks: ticketPr(card, tree) };
  const verdict: Verdict = { mark: "need", word: kind ?? "Your call", ready: false };
  const push = card.exception?.review;
  if (push) {
    const checks: Check[] = [{ sign: "plain", word: `${count(push.commits, "commit")}, ${count(push.files, "file")}` }];
    if (push.workflows) checks.push({ sign: "fail", word: "Changes CI workflows" });
    return { verdict, checks };
  }
  return { verdict, checks: ticketPr(card, tree) };
}

export function fateOf(card: Pick<PlacedCard, "kind" | "text">, answer: string, kind: "answer" | "discuss" | "dismiss" = "answer"): Fate {
  if (kind === "dismiss") return "dismiss";
  const said = answer.trim().toLowerCase();
  if (said === "merge" && isMergeGate(card)) return "main";
  if (said === "hold") return "hold";
  return said === "drop" && isFail(card) ? "drop" : "worker";
}

export interface Behind {
  name: string;
  done: number;
  total: number | null;
  open: number;
  holds: number;
  heldHere: number;
}

export function behindOf(card: PlacedCard, fx: FlowIndex, tree: readonly JsonValue[]): Behind | null {
  if (!fx.enabled) return null;
  const node = fx.nodeOf(card, tree);
  const id = node?.initiativeId ?? fx.initOfThread.get(cardThread(card) ?? "");
  const roll = id ? fx.rollups.get(id) : undefined;
  const [holds] = fx.impact(card, tree);
  if (!roll && !holds) return null;
  const reach = node ? fx.reachOf(node.id).trans : [];
  const threads = new Set(roll?.ticketThreads ?? []);
  return {
    name: roll?.name ?? "",
    done: roll?.progress.done ?? 0,
    total: roll?.progress.total ?? null,
    open: ticketsOf(tree).filter((t) => !t.done && t.thread && threads.has(t.thread)).length,
    holds,
    heldHere: reach.filter((r) => fx.nodes.get(refKey(r))?.initiativeId === id).length,
  };
}
