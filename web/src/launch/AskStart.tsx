import { useMemo } from "react";
import { Tick } from "../layout/Lead";
import { useDueCount } from "../panes/attention";
import { feedOf } from "../panes/activity";
import { Glyph, type MarkState } from "../panes/Mark";
import { loosePrs, prRows } from "../panes/prs";
import { ticketsOf } from "../panes/tickets";
import { useBoard } from "../store/react";

interface Starter {
  key: string;
  mark: MarkState;
  n: number;
  word: string;
  ask: string;
  instant?: boolean;
}

export const WORK_START = "Cut a release of ";

function useFacts(): { starters: Starter[]; reads: string } {
  const board = useBoard((s) => s.board);
  const flow = useBoard((s) => s.flow.data);
  const due = useDueCount();
  return useMemo(() => {
    if (!board) return { starters: [], reads: "" };
    const tickets = ticketsOf(board.tree).filter((t) => !t.done);
    const prs = prRows(ticketsOf(board.tree), board.cards, loosePrs(board.loosePrs)).filter((r) => r.pr && !r.merged && !r.closed);
    const failing = prs.filter((r) => r.pr?.readiness?.checks === "failing").length;
    const read = !prs.length || prs.some((r) => r.pr?.readiness?.checks);
    const ready = flow?.enabled ? flow.queue.length : 0;
    const merged = board.history?.merges.total ?? 0;
    const free = board.capacity?.slotsFree ?? 0;
    const all: Starter[] = [
      { key: "need", mark: due ? "need" : "done", n: due, word: due === 1 ? "waits on you" : "wait on you", ask: "What needs me?", instant: true },
      { key: "ci", mark: failing ? "fail" : read ? "done" : "idle", n: failing, word: read ? (failing === 1 ? "PR failing" : "PRs failing") : "known to fail", ask: "Which PRs have failing checks?", instant: true },
      { key: "run", mark: "run", n: board.capacity?.activeRunningWorkers ?? 0, word: "running", ask: "What is each worker doing now?" },
      { key: "merged", mark: "pr-merged", n: merged, word: "merged", ask: "What merged in the last hour?" },
      { key: "ready", mark: "pr-green", n: ready, word: "ready", ask: "What should start next, and why?" },
      { key: "room", mark: "idle", n: free, word: free === 1 ? "more fits" : "more fit", ask: "How much room do I have?", instant: true },
    ];
    const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
    return { starters: all, reads: `${count(tickets.length, "ticket")}, ${count(prs.length, "pull request")} and ${count(feedOf(board).length, "update")}` };
  }, [board, flow, due]);
}

export function AskReads({ local }: { local: boolean }) {
  const { reads } = useFacts();
  return (
    <p className="ask-reads" title={reads ? `Reads ${reads}` : undefined}>
      {local ? "Marked questions are answered here at once. Any other starts one thread." : "Each question starts one thread that reads this board."}
    </p>
  );
}

export function AskStart({ local, onPick }: { local: boolean; onPick: (text: string) => void }) {
  const { starters } = useFacts();
  if (!starters.length) return null;
  return (
    <ul className="as" aria-label="Questions to start from">
      {starters.map((s) => (
        <li key={s.key}>
          <button type="button" className="as-b" data-ask-start={s.key} aria-label={`${s.ask} ${s.n} ${s.word} now.${local && s.instant ? " Answered at once, with no thread." : ""} Put this question in the box`} onClick={() => onPick(s.ask)}>
            <span className={`as-n s-${s.mark}`}>
              <Glyph state={s.mark} />
              <Tick n={s.n} />
            </span>
            <span className="as-w">{s.word}</span>
            {local && s.instant ? <span className="as-now">At once</span> : null}
            <span className="as-q">{s.ask}</span>
          </button>
        </li>
      ))}
      <li className="as-work">
        <button type="button" className="as-b" data-ask-start="work" aria-label="Ask for work: cut a release of a project. Put this request in the box" onClick={() => onPick(WORK_START)}>
          <span className="as-n s-launch">
            <Glyph state="launch" />
          </span>
          <span className="as-w">Or ask for work</span>
          <span className="as-q">Cut a release of… starts one thread in that project</span>
        </button>
      </li>
    </ul>
  );
}
