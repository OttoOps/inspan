import { cardThread } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { changeRef } from "../forge";
import { ghIssue, issueUrl } from "../inspector/model";
import { markOf, prChip, stateWord, WORDS, type PrChip } from "./issues";
import type { MarkState } from "./Mark";
import { tokAt, type Inline } from "./markdown";
import { PR_TOK, refKey, safeUrl, shortRef } from "./needs";
import { livePr, loosePrs, prRepo, type LivePr } from "./prs";
import { ticketsOf, ticketState, workerState, type Ticket, type TreePr, type TreeWorker } from "./tickets";

type Tok = Extract<Inline, { t: "tok" }>;

interface Issue {
  ref: string;
  url: string;
}

interface Commit {
  sha: string;
  how: "merge" | "head";
  pr: LivePr;
}

export interface RefIndex {
  cards: ReadonlyMap<string, PlacedCard>;
  allCards: readonly PlacedCard[];
  tickets: ReadonlyMap<string, Ticket[]>;
  workers: ReadonlyMap<string, TreeWorker[]>;
  issues: ReadonlyMap<string, Issue[]>;
  prs: ReadonlyMap<string, LivePr[]>;
  owner: ReadonlyMap<TreeWorker, Ticket>;
  settled: ReadonlySet<Ticket>;
  commits: readonly Commit[];
}

export type Ref =
  | { kind: "ticket"; t: Ticket; cards: PlacedCard[]; settled: boolean; mk: MarkState; word: string; label: string; link: string | null; gh: string | null; issue: string }
  | { kind: "worker"; w: TreeWorker; t: Ticket; mk: MarkState; word: string; label: string; link: string | null }
  | { kind: "issue"; ref: string; url: string; label: string }
  | { kind: "pr"; chip: PrChip }
  | { kind: "card"; c: PlacedCard }
  | { kind: "commit"; sha: string; label: string; what: string; url: string | null };


const memo = new WeakMap<BoardState, RefIndex>();

function push<V>(m: Map<string, V[]>, k: string | null | undefined, v: V): void {
  if (!k) return;
  const key = refKey(k);
  const list = m.get(key) ?? [];
  if (!list.includes(v)) list.push(v);
  m.set(key, list);
}

const issueOf = (x: TreeWorker | Ticket, k: "issue" | "parentIssue") => (x as { issue?: string | null; parentIssue?: string | null })[k] ?? null;

export function refIndex(board: BoardState): RefIndex {
  const had = memo.get(board);
  if (had) return had;
  const tickets = new Map<string, Ticket[]>();
  const workers = new Map<string, TreeWorker[]>();
  const issues = new Map<string, Issue[]>();
  const prs = new Map<string, LivePr[]>();
  const owner = new Map<TreeWorker, Ticket>();
  const seen = new Map<string, Issue>();
  const live = ticketsOf(board.tree);
  const liveThreads = new Set(live.map((t) => t.thread).filter(Boolean));
  const settled = ticketsOf(board.settled.tickets as JsonValue[]).filter((t) => !t.thread || !liveThreads.has(t.thread));
  const all = [...live, ...settled];
  const fromLabel = (t: Ticket) => {
    const u = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/issues\/(\d+)$/.exec(issueUrl(t.label, t.repo) ?? "");
    return u ? `${u[1]}#${u[2]}` : null;
  };
  const ticketIssues = new Set(all.map((t) => (ghIssue(t.issue) ? (t.issue ?? null) : fromLabel(t))).filter((x): x is string => !!x).map(refKey));
  const issue = (ref: string | null | undefined, url?: string | null) => {
    const gi = ghIssue(ref);
    if (!gi || ticketIssues.has(refKey(gi.ref))) return;
    const it = seen.get(refKey(gi.ref)) ?? { ref: gi.ref, url: safeUrl(url) ?? gi.url };
    seen.set(refKey(gi.ref), it);
    push(issues, gi.ref, it);
    push(issues, shortRef(gi.ref), it);
  };
  const byUrl = new Map<string, LivePr>();
  const copies: LivePr[] = [];
  for (const t of all) {
    push(tickets, t.issue, t);
    if (ghIssue(t.issue)) push(tickets, shortRef(t.issue ?? ""), t);
    push(tickets, t.label, t);
    issue(t.parentIssue);
    for (const w of t.workers ?? []) {
      owner.set(w, t);
      push(workers, w.label, w);
      const n = /^#(\d+)( .+)$/.exec(w.label ?? "");
      if (n) for (const r of [t.issue, ghIssue(t.issue) ? shortRef(t.issue ?? "") : null, t.label]) if (r && r.endsWith(`#${n[1]}`)) push(workers, r + n[2], w);
      issue(issueOf(w, "issue"));
      issue(issueOf(w, "parentIssue"));
    }
    for (const x of [t, ...(t.workers ?? [])])
      for (const raw of [x.pr, ...(x.otherPrs ?? [])]) {
        const pr = livePr(raw);
        if (!pr) continue;
        if (!byUrl.has(pr.url)) byUrl.set(pr.url, pr);
        copies.push(pr);
      }
  }
  for (const raw of loosePrs(board.loosePrs)) {
    const pr = livePr(raw);
    if (!pr) continue;
    if (!byUrl.has(pr.url)) byUrl.set(pr.url, pr);
    copies.push(pr);
  }
  for (const i of [...board.newIssues, ...board.dismissedIssues]) issue(`${i.repo}#${i.number}`, i.url);
  for (const pr of byUrl.values()) push(prs, String(pr.number), pr);
  const commits: Commit[] = [];
  const shaOf = (pr: TreePr, k: "commit" | "head") => String((pr as Record<string, unknown>)[k] ?? "").toLowerCase();
  for (const [k, how] of [
    ["commit", "merge"],
    ["head", "head"],
  ] as const)
    for (const x of copies) {
      const sha = shaOf(x, k);
      const one = byUrl.get(x.url);
      if (one && /^[0-9a-f]{7,40}$/.test(sha) && !commits.some((c) => c.sha === sha && c.pr === one)) commits.push({ sha, how, pr: one });
    }
  const ix: RefIndex = {
    cards: new Map(board.cards.map((c) => [c.id, c])),
    allCards: board.cards,
    tickets,
    workers,
    issues,
    prs,
    owner,
    settled: new Set(settled),
    commits,
  };
  memo.set(board, ix);
  return ix;
}

export function ticketRef(ix: RefIndex, t: Ticket): Extract<Ref, { kind: "ticket" }> {
  const cards = t.thread ? ix.allCards.filter((c) => cardThread(c) === t.thread) : [];
  const st = ticketState(t, cards);
  const onGh = !t.tracker || t.tracker === "github";
  const gi = onGh ? ghIssue(t.issue) : null;
  const settled = ix.settled.has(t);
  return {
    kind: "ticket",
    t,
    cards,
    settled,
    mk: settled ? "done" : markOf(st, cards),
    word: settled ? "settled" : stateWord(t, st),
    label: t.label,
    link: safeUrl(t.link),
    gh: gi ? gi.url : onGh ? issueUrl(t.label, t.repo) : null,
    issue: gi ? gi.ref : t.label,
  };
}

function workerRef(ix: RefIndex, w: TreeWorker): Ref | null {
  const t = ix.owner.get(w);
  if (!t) return null;
  const cards = ix.allCards.filter((c) => t.thread && cardThread(c) === t.thread);
  const mk = ix.settled.has(t) ? "done" : workerState(w, cards);
  return { kind: "worker", w, t, mk, word: WORDS[mk], label: w.label ?? "", link: safeUrl(w.link) };
}

function commitUrl(u: string, sha: string): string | null {
  const m = /^(https?:\/\/.+?)\/(-\/)?(?:pull|merge_requests)\/\d+(?:[/?#]|$)/.exec(u);
  return m ? `${m[1]}/${m[2] ?? ""}commit/${sha}` : null;
}

function one<T>(list: readonly T[] | undefined, make: (x: T) => Ref | null): Ref | null {
  return list?.length === 1 && list[0] !== undefined ? make(list[0]) : null;
}

export function tokPrs(ix: RefIndex, id: string): LivePr[] {
  const m = PR_TOK.exec(id);
  if (!m) return [];
  const list = ix.prs.get(m[2] ?? "") ?? [];
  const repo = m[1]?.toLowerCase();
  return repo ? list.filter((pr) => prRepo(pr) === repo || prRepo(pr).split("/").pop() === repo) : list;
}

export function resolveTok(ix: RefIndex, tok: Pick<Tok, "kind" | "id" | "cut">, until: number): Ref | null {
  if (tok.cut) return null;
  const k = refKey(tok.id);
  if (tok.kind === "ticket") return one(ix.tickets.get(k), (t) => ticketRef(ix, t));
  if (tok.kind === "worker") return one(ix.workers.get(k), (w) => workerRef(ix, w));
  if (tok.kind === "issue") {
    const tl = ix.tickets.get(k) ?? [];
    const il = ix.issues.get(k) ?? [];
    if (tl.length + il.length !== 1) return null;
    const t = tl[0];
    if (t) return ticketRef(ix, t);
    const it = il[0];
    return it ? { kind: "issue", ref: it.ref, url: it.url, label: shortRef(it.ref) } : null;
  }
  if (tok.kind === "pr") {
    return one(tokPrs(ix, tok.id), (pr) => {
      const chip = prChip(pr);
      return chip ? { kind: "pr", chip } : null;
    });
  }
  if (tok.kind === "card") {
    const c = ix.cards.get(tok.id);
    return c && Date.parse(c.at) < until ? { kind: "card", c } : null;
  }
  if (tok.kind === "commit" && /^[0-9a-f]{7,40}$/.test(k))
    return one(
      ix.commits.filter((c) => c.sha.startsWith(k)),
      (c) => ({
        kind: "commit",
        sha: c.sha,
        label: c.sha.slice(0, 7),
        what: `${c.how === "merge" ? "merge commit" : "head"} of ${changeRef(c.pr)}`,
        url: commitUrl(c.pr.url, c.sha),
      }),
    );
  return null;
}

export type TextPart = { t: "text"; s: string } | Tok;

export function tokSplit(s: string): TextPart[] {
  const out: TextPart[] = [];
  let buf = "";
  for (let i = 0; i < s.length; ) {
    const k = s.startsWith("[[", i) ? tokAt(s.slice(i), true) : null;
    if (!k) {
      buf += s[i];
      i += 1;
      continue;
    }
    if (buf) out.push({ t: "text", s: buf });
    buf = "";
    out.push(k.n);
    i += k.len;
  }
  if (buf) out.push({ t: "text", s: buf });
  return out;
}
