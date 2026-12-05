import type { BoardState } from "../api/generated/BoardState";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { ghIssue, issueUrl, type Worker } from "../inspector/model";
import type { MarkState } from "./Mark";
import { markOf, prChip, stateWord, WORDS, type PrChip } from "./issues";
import { refKey, safeUrl, shortRef } from "./needs";
import { livePr, prRepo, type LivePr } from "./prs";
import { ticketsOf, ticketState, workerState, type Ticket, type TreeWorker } from "./tickets";
import type { Tok } from "./tokens";

interface IssueItem {
  ref: string;
  url: string;
}

interface Commit {
  sha: string;
  how: "merge" | "head";
  pr: LivePr;
}

export interface RefBoard {
  board: BoardState;
  tickets: Map<string, Ticket[]>;
  workers: Map<string, TreeWorker[]>;
  issues: Map<string, IssueItem[]>;
  prs: Map<string, LivePr[]>;
  owner: Map<TreeWorker, Ticket>;
  commits: Commit[];
  settled: Set<Ticket>;
  cards: Map<string, PlacedCard>;
}

export type Ref =
  | { kind: "ticket"; t: Ticket; cards: PlacedCard[]; settled: boolean; mk: MarkState; word: string; label: string; link: string | null; gh: string | null; issue: string }
  | { kind: "worker"; w: TreeWorker; mk: MarkState; word: string; label: string; link: string | null }
  | { kind: "issue"; ref: string; url: string; label: string }
  | { kind: "pr"; chip: PrChip; label: string }
  | { kind: "card"; card: PlacedCard; label: string }
  | { kind: "commit"; sha: string; label: string; what: string; url: string | null };

const memo = new WeakMap<BoardState, RefBoard>();

function add<T>(m: Map<string, T[]>, k: string | null | undefined, v: T): void {
  if (!k) return;
  const key = refKey(k);
  const list = m.get(key) ?? [];
  if (!list.includes(v)) list.push(v);
  m.set(key, list);
}

export function refBoard(board: BoardState): RefBoard {
  const hit = memo.get(board);
  if (hit) return hit;
  const tickets = new Map<string, Ticket[]>();
  const workers = new Map<string, TreeWorker[]>();
  const issues = new Map<string, IssueItem[]>();
  const prs = new Map<string, LivePr[]>();
  const owner = new Map<TreeWorker, Ticket>();
  const seen = new Map<string, IssueItem>();
  const tree = ticketsOf(board.tree);
  const live = new Set(tree.map((t) => t.thread).filter(Boolean));
  const settled = ticketsOf(board.settled.tickets).filter((t) => !t.thread || !live.has(t.thread));
  const all = [...tree, ...settled];
  const byUrl = new Map<string, LivePr>();
  const copies: LivePr[] = [];
  const fromLabel = (t: Ticket) => {
    const u = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/issues\/(\d+)$/.exec(issueUrl(t.label, t.repo) ?? "");
    return u ? `${u[1]}#${u[2]}` : null;
  };
  const ticketIssues = new Set(
    all
      .map((t) => (ghIssue(t.issue) ? (t.issue ?? null) : fromLabel(t)))
      .filter((x): x is string => !!x)
      .map(refKey),
  );
  const issue = (ref: string | null | undefined, url?: string | null) => {
    const gi = ghIssue(ref);
    if (!gi || ticketIssues.has(refKey(gi.ref))) return;
    const it = seen.get(refKey(gi.ref)) ?? { ref: gi.ref, url: safeUrl(url) ?? gi.url };
    seen.set(refKey(gi.ref), it);
    add(issues, gi.ref, it);
    add(issues, shortRef(gi.ref), it);
  };
  for (const t of all) {
    const gi = ghIssue(t.issue);
    add(tickets, t.issue, t);
    if (gi) add(tickets, shortRef(gi.ref), t);
    add(tickets, t.label, t);
    issue(t.parentIssue);
    for (const w of t.workers ?? []) {
      owner.set(w, t);
      add(workers, w.label, w);
      const n = /^#(\d+)( .+)$/.exec(w.label ?? "");
      if (n) for (const r of [t.issue, gi ? shortRef(gi.ref) : null, t.label]) if (r && r.endsWith(`#${n[1]}`)) add(workers, r + n[2], w);
      issue((w as Worker).issue);
      issue((w as Worker).parentIssue);
    }
    for (const x of [t, ...(t.workers ?? [])]) {
      for (const raw of [x.pr, ...(x.otherPrs ?? [])]) {
        const pr = livePr(raw);
        if (!pr) continue;
        if (!byUrl.has(pr.url)) byUrl.set(pr.url, pr);
        copies.push(pr);
      }
    }
  }
  for (const i of [...board.newIssues, ...board.dismissedIssues]) issue(`${i.repo}#${i.number}`, i.url);
  for (const pr of byUrl.values()) add(prs, String(pr.number), pr);
  const commits: Commit[] = [];
  const shas = [...copies.map((x) => [x.commit, "merge", x] as const), ...copies.map((x) => [x.head, "head", x] as const)];
  for (const [sha, how, pr] of shas) {
    const k = String(sha ?? "").toLowerCase();
    const one = byUrl.get(pr.url);
    if (one && /^[0-9a-f]{7,40}$/.test(k) && !commits.some((c) => c.sha === k && c.pr === one)) commits.push({ sha: k, how, pr: one });
  }
  const ix: RefBoard = { board, tickets, workers, issues, prs, owner, commits, settled: new Set(settled), cards: new Map(board.cards.map((c) => [c.id, c])) };
  memo.set(board, ix);
  return ix;
}

function refTicket(ix: RefBoard, t: Ticket): Ref {
  const cards = ix.board.cards.filter((c) => !!c.ticket && c.ticket === t.thread);
  const st = ticketState(t, cards);
  const gi = ghIssue(t.issue);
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
    gh: gi ? gi.url : issueUrl(t.label, t.repo),
    issue: gi ? gi.ref : t.label,
  };
}

function refWorker(ix: RefBoard, w: TreeWorker): Ref {
  const t = ix.owner.get(w);
  const cards = t ? ix.board.cards.filter((c) => !!c.ticket && c.ticket === t.thread) : [];
  const mk = t && ix.settled.has(t) ? "done" : workerState(w, cards);
  return { kind: "worker", w, mk, word: WORDS[mk], label: w.label ?? "", link: safeUrl(w.link) };
}

function refIssue(it: IssueItem): Ref {
  return { kind: "issue", ref: it.ref, url: it.url, label: shortRef(it.ref) };
}

function commitUrl(u: string, sha: string): string | null {
  const m = /^(https?:\/\/.+?)\/(-\/)?(?:pull|merge_requests)\/\d+(?:[/?#]|$)/.exec(u);
  return m ? `${m[1]}/${m[2] ?? ""}commit/${sha}` : null;
}

function refCommit(c: Commit): Ref {
  const what = (c.how === "merge" ? "merge commit of PR #" : "head of PR #") + c.pr.number;
  return { kind: "commit", sha: c.sha, label: c.sha.slice(0, 7), what, url: commitUrl(c.pr.url, c.sha) };
}

const REF_TOK_PR = /^(?:([A-Za-z0-9_][\w.-]*(?:\/[A-Za-z0-9_][\w.-]*)?)(?:#| +PR ?#?)|(?:PR ?)?#?)(\d+)$/i;

function refPr(ix: RefBoard, n: string, repo: string | undefined): Ref | null {
  let list = ix.prs.get(n) ?? [];
  if (repo) {
    const want = repo.toLowerCase();
    list = list.filter((pr) => {
      const r = prRepo(pr);
      return r === want || r.split("/").pop() === want;
    });
  }
  const chip = list.length === 1 ? prChip(list[0]) : null;
  return chip ? { kind: "pr", chip, label: `#${chip.pr.number} ${chip.word}` } : null;
}

export function refTok(ix: RefBoard, n: Tok, at: string | null | undefined): Ref | null {
  if (n.cut !== undefined) return null;
  const k = refKey(n.id);
  const one = <T>(list: T[], ref: (x: T) => Ref): Ref | null => (list.length === 1 ? ref(list[0] as T) : null);
  if (n.kind === "ticket") return one(ix.tickets.get(k) ?? [], (t) => refTicket(ix, t));
  if (n.kind === "worker") return one(ix.workers.get(k) ?? [], (w) => refWorker(ix, w));
  if (n.kind === "issue") {
    const tl = ix.tickets.get(k) ?? [];
    const il = ix.issues.get(k) ?? [];
    if (tl.length + il.length !== 1) return null;
    return tl[0] ? refTicket(ix, tl[0]) : refIssue(il[0] as IssueItem);
  }
  if (n.kind === "pr") {
    const m = REF_TOK_PR.exec(n.id);
    return m ? refPr(ix, m[2] ?? "", m[1]) : null;
  }
  if (n.kind === "card") {
    const c = ix.cards.get(n.id);
    return c && Date.parse(c.at) < Date.parse(at ?? "") ? { kind: "card", card: c, label: c.id } : null;
  }
  return n.kind === "commit" && /^[0-9a-f]{7,40}$/.test(k) ? one(ix.commits.filter((c) => c.sha.startsWith(k)), refCommit) : null;
}
