import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { shortRef, refKey } from "./needs";
import { titleOf, type Ticket } from "./tickets";

export type Titles = (at: { thread?: string | null; repo?: string | null; ref?: string | null }) => string;

const NUMBERED = /^(?:[\w./-]+)?#(\d+)\b/;

export function titlesOf(board: Pick<BoardState, "newIssues" | "dismissedIssues"> | null, flow: FlowView | null | undefined, tickets: readonly Ticket[]): Titles {
  const byThread = new Map<string, string>();
  const byRef = new Map<string, string>();
  const byShort = new Map<string, { full: string; title: string } | null>();
  const put = (full: string | null | undefined, title: string | null | undefined, thread?: string | null) => {
    const said = title?.trim();
    if (!said) return;
    if (thread && !byThread.has(thread)) byThread.set(thread, said);
    const key = refKey(full);
    if (!NUMBERED.test(key)) return;
    if (!byRef.has(key)) byRef.set(key, said);
    const short = shortRef(key);
    const had = byShort.get(short);
    if (had === undefined) byShort.set(short, { full: key, title: said });
    else if (had && had.full !== key) byShort.set(short, null);
  };
  for (const t of tickets) put(t.issue ?? (t.repo ? `${t.repo}#${t.label.split("#").pop()}` : t.label), titleOf(t), t.thread);
  for (const n of flow?.graph?.nodes ?? []) put(`${n.repo}#${n.number}`, n.title, n.ticket?.thread);
  for (const i of [...(flow?.queue ?? []), ...(flow?.blocked ?? []), ...(flow?.skipped ?? [])]) put(`${i.repo}#${i.number}`, i.title);
  for (const i of [...(board?.newIssues ?? []), ...(board?.dismissedIssues ?? [])]) put(`${i.repo}#${i.number}`, i.title);
  return ({ thread, repo, ref }) => {
    const known = thread ? byThread.get(thread) : undefined;
    if (known) return known;
    const key = refKey(ref?.trim());
    const n = NUMBERED.exec(key)?.[1];
    if (!n) return "";
    const own = key.slice(0, key.indexOf("#"));
    if (own.includes("/")) return byRef.get(`${own}#${n}`) ?? "";
    const home = refKey(repo);
    if (home && (!own || home.endsWith(`/${own}`))) return byRef.get(`${home}#${n}`) ?? "";
    return own ? (byShort.get(`${own}#${n}`)?.title ?? "") : "";
  };
}
