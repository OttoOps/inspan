import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import type { GraphRunTarget } from "../api/board";
import type { GraphNode } from "../api/generated/GraphNode";
import { useOpenRun, useShowRun } from "../graph/RunDialog";
import { bulkArgs, bulkSummary } from "../graph/select";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { useBoard, useBoardStore } from "../store/react";
import { PartGuard } from "../shell/lazy";
import { activeEl, focusFirst } from "./focusBack";
import { Segs } from "./FlowQueue";
import { useInspector } from "./inspect";
import { Mark, type MarkState } from "./Mark";
import { safeUrl } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import {
  candidates,
  effectOf,
  epicPick,
  itemResults,
  laneNamed,
  planItem,
  planRefs,
  policyLines,
  runPicks,
  search,
  searchRuns,
  type ItemResult,
  type PlanAction,
  type PlanItem,
  type PlanState,
  type RunPick,
} from "./plan";
import { nodeById } from "./queue";
import "../graph/graph.css";
import "./newIssues.css";
import "./queue.css";
import "./plan.css";

export const PLAN_SHOWN = 40;

export interface PlanApi {
  open: boolean;
  drafted: boolean;
  show(from?: HTMLElement | null): void;
  close(focus?: boolean): void;
}

export const PlanContext = createContext<PlanApi | null>(null);

export function usePlan(): PlanApi | null {
  return useContext(PlanContext);
}

const MARK: Readonly<Record<PlanState, MarkState>> = {
  ready: "launch",
  blocked: "wait",
  skipped: "idle",
  held: "wait",
  optedOut: "idle",
  locked: "idle",
  running: "run",
  closed: "done",
  uncovered: "external",
  unread: "alert",
  noFlow: "idle",
  other: "external",
};

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const issues = (n: number) => `${n} ${n === 1 ? "issue" : "issues"}`;

interface Said {
  text: string;
  bad: boolean;
}


const actKey = (key: string, action: PlanAction) => `${action} ${key}`;

function useReadAgain(setSaid: (s: Said) => void) {
  const store = useBoardStore();
  const snap = useBoard((s) => s.flow);
  const reading = useRef<{ left: number; was: boolean; error: unknown } | null>(null);
  useEffect(() => {
    const r = reading.current;
    if (!r) return;
    if (snap.loading) {
      r.was = true;
      return;
    }
    if (!r.was) return;
    r.was = false;
    r.left -= 1;
    if (r.left > 0) return;
    reading.current = null;
    if (snap.error && snap.error !== r.error) setSaid({ text: `Could not read the flow: ${errText(snap.error)}`, bad: true });
    else if (snap.data?.stale) setSaid({ text: `Could not read the flow from GitHub, so the planner still shows the last read.`, bad: true });
    else setSaid({ text: "Read the flow again.", bad: false });
  }, [snap, setSaid]);
  return useCallback(() => {
    if (reading.current) return;
    setSaid({ text: "Reading the flow again...", bad: false });
    reading.current = { left: snap.loading ? 2 : 1, was: snap.loading, error: snap.error };
    store.refreshFlow({ force: true }).catch((e: unknown) => {
      reading.current = null;
      setSaid({ text: `Could not read the flow: ${errText(e)}`, bad: true });
    });
  }, [snap, store, setSaid]);
}

type PlanPick = Pick<PlanItem, "key" | "ref" | "node">;

function useDraft() {
  const [picked, setPicked] = useState<PlanPick[]>([]);
  const [results, setResults] = useState<ReadonlyMap<string, ItemResult>>(new Map());
  const [byAction, setByAction] = useState<ReadonlyMap<string, ItemResult>>(new Map());
  const [said, setSaid] = useState<Said | null>(null);
  const [busy, setBusy] = useState(false);
  const readAgain = useReadAgain(setSaid);
  return { picked, setPicked, results, setResults, byAction, setByAction, said, setSaid, busy, setBusy, readAgain };
}

type Draft = ReturnType<typeof useDraft>;

interface DialogProps {
  draft: Draft;
  onClose: () => void;
  onLaunchElsewhere: (ref: string) => void;
  onInspect: (n: GraphNode) => void;
  onRun: (t: GraphRunTarget, from: HTMLElement) => void;
  onShowRun: (id: string) => void;
}

function RunLine({ pick, onRun, onShowRun }: { pick: RunPick; onRun: (t: GraphRunTarget, from: HTMLElement) => void; onShowRun: (id: string) => void }) {
  const run = pick.open;
  return (
    <>
      <button type="button" className="pl-link" data-act="run" aria-haspopup="dialog" onClick={(e) => onRun(pick.target, e.currentTarget)}>
        {`Preview a run of ${pick.say}`}
      </button>
      {run ? (
        <>
          {` Flow run ${run.id} is already ${run.state} for it. `}
          <button type="button" className="pl-link" data-act="show-run" onClick={() => onShowRun(run.id)}>{`Show run ${run.id}`}</button>
        </>
      ) : null}
    </>
  );
}

function Item({
  item,
  result,
  busy,
  run,
  onDrop,
  onOpen,
  onInspect,
  onRead,
  onRun,
  onShowRun,
}: {
  item: PlanItem;
  result: ItemResult | undefined;
  busy: boolean;
  run: RunPick | null;
  onDrop: () => void;
  onOpen: () => void;
  onInspect: (() => void) | null;
  onRead: () => void;
  onRun: (t: GraphRunTarget, from: HTMLElement) => void;
  onShowRun: (id: string) => void;
}) {
  const u = item.url ? safeUrl(item.url) : null;
  return (
    <li className="pl-item" data-issue={item.key} data-state={item.state}>
      <div className="pl-top">
        <Mark state={MARK[item.state]} word={item.word} pill />
        <span className="pl-l">
          {u ? (
            <a href={u} target="_blank" rel="noopener noreferrer">
              {item.label}
            </a>
          ) : (
            item.label
          )}
        </span>
        {item.title ? <span className="pl-t">{item.title}</span> : null}
        <button type="button" className="ni-btn pl-drop" data-quiet="" aria-label={`Remove ${item.label} from the plan`} onClick={onDrop}>
          Remove
        </button>
      </div>
      <p className="pl-line" data-part="state">
        {item.lineSegs ? <Segs segs={item.lineSegs} /> : item.line}
      </p>
      {item.blockers.length ? <p className="pl-meta" data-part="blockers">{`Blocked by ${item.blockers.join(", ")}.`}</p> : null}
      {item.order ? <p className="pl-meta" data-part="order">{`Ordering: ${item.order}.`}</p> : null}
      {item.subIssues ? (
        <p className="pl-meta" data-part="epic">
          {`An epic with ${item.subIssues} ${item.subIssues === 1 ? "sub-issue" : "sub-issues"}. Here it is one issue: adding or launching it acts on it alone, not on its sub-issues. ${run ? "A flow run launches its open sub-issues instead." : "Launch epic in its details runs them."}`}
          {run ? (
            <>
              {" "}
              <RunLine pick={run} onRun={onRun} onShowRun={onShowRun} />
            </>
          ) : onInspect ? (
            <>
              {" "}
              <button type="button" className="pl-link" onClick={onInspect}>{`Open ${item.label}'s details`}</button>
            </>
          ) : null}
        </p>
      ) : null}
      <ul className="pl-gates">
        <li data-gate="add" data-ok={item.add.ok ? "" : undefined}>{item.add.ok ? "Can be added to the queue." : `Add to the queue: no. ${item.add.why}`}</li>
        <li data-gate="launch" data-ok={item.launch.ok ? "" : undefined}>{item.launch.ok ? "Can launch now." : `Launch now: no. ${item.launch.why}`}</li>
      </ul>
      {item.state === "uncovered" ? <p className="pl-meta" data-part="alt">To queue it, add its repository to flow.repos or flow.includeRepos in the config. Launch now still starts a ticket.</p> : null}
      {item.state === "other" ? (
        <p className="pl-meta" data-part="alt">
          <button type="button" className="ni-btn" data-quiet="" aria-disabled={busy || undefined} onClick={() => !busy && onOpen()}>
            {`Open ${item.label} in Launch`}
          </button>
        </p>
      ) : null}
      {item.state === "unread" ? (
        <p className="pl-meta" data-part="alt">
          If its repository is outside the flow, add it to flow.repos or flow.includeRepos to queue it. Launch now still starts a ticket.{" "}
          <button type="button" className="ni-btn" data-quiet="" aria-disabled={busy || undefined} onClick={() => !busy && onRead()}>
            Read the flow again
          </button>
        </p>
      ) : null}
      {result ? (
        <p className="pl-res" data-part="result" data-ok={result.ok ? "" : undefined}>
          {result.text}
        </p>
      ) : null}
    </li>
  );
}

function RunList({ picks, onRun, onShowRun }: { picks: readonly RunPick[]; onRun: (t: GraphRunTarget, from: HTMLElement) => void; onShowRun: (id: string) => void }) {
  return (
    <ul className="pl-cands pl-runs" aria-label="Epics and lanes">
      {picks.map((r) => (
        <li key={r.key} data-target={r.key}>
          <button
            type="button"
            className="pl-cand"
            aria-haspopup="dialog"
            aria-label={`Preview a run of ${r.say}${r.title ? `, ${r.title}` : ""}: ${r.where}${r.open ? `, run ${r.open.id} ${r.open.state}` : ""}`}
            onClick={(e) => onRun(r.target, e.currentTarget)}
          >
            <span className="pl-l">{r.name}</span>
            {r.title ? <span className="pl-t">{r.title}</span> : null}
            <span className="pl-where">{r.open ? `${r.where} · run ${r.open.id} ${r.open.state}` : r.where}</span>
          </button>
          {r.open ? (
            <button type="button" className="ni-btn pl-show" data-quiet="" data-act="show-run" onClick={() => onShowRun(r.open!.id)}>
              {`Show run ${r.open.id}`}
            </button>
          ) : null}
        </li>
      ))}
    </ul>
  );
}

function PlanDialog({ draft, onClose, onLaunchElsewhere, onInspect, onRun, onShowRun }: DialogProps) {
  const store = useBoardStore();
  const board = useBoard((s) => s.board);
  const snap = useBoard((s) => s.flow);
  const writing = useBoard((s) => s.flowBusy);
  useEffect(() => store.watchFlow(), [store]);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const head = useId();
  const sub = useId();
  const hintId = useId();
  const flowOn = !!board?.flow;
  const v = snap.data;
  const room = board ? board.capacity.slotsFree : null;
  const ctx = useMemo(() => ({ flowOn, v, room }), [flowOn, v, room]);
  const [text, setText] = useState("");
  const [hint, setHint] = useState("");
  const { picked, setPicked, results, setResults, byAction, setByAction, said, setSaid, busy, setBusy, readAgain } = draft;
  const unread = !!snap.error || !!v?.stale;

  useEffect(() => {
    const d = dialog.current;
    if (d && !d.open) {
      if (typeof d.showModal === "function") d.showModal();
      else d.setAttribute("open", "");
    }
    input.current?.focus();
  }, []);

  const items = useMemo(
    () =>
      picked.flatMap<PlanItem>(({ ref, node }) => {
        const i = planItem(ref, ctx);
        if (!i) return [];
        if (node && node !== i.node) {
          const changed = { ok: false, why: "Remove it and pick it again to confirm the issue." };
          const line = i.node ? "This reference now points at another issue." : "The flow can no longer verify this issue.";
          return [{ ...i, node, title: null, url: null, state: "locked", word: "Changed", line, lineSegs: undefined, order: null, blockers: [], subIssues: 0, add: changed, launch: changed }];
        }
        const held = (word: string) => ({ ok: false, why: `Its last ${word} is not confirmed yet. Remove it from the plan to clear this.` });
        const reading = { ok: false, why: "The flow is being read again, so its launch policy may change. Add it once the read lands." };
        const old = { ok: false, why: "The last flow read failed, so the launch policy shown may be out of date. Read the flow again first." };
        const unsure = (a: PlanAction) => {
          const r = byAction.get(actKey(i.key, a));
          return !!r && !r.ok && !r.retry;
        };
        return [
          {
            ...i,
            add: unsure("addToFlow") ? held("add") : i.add.ok && snap.loading ? reading : i.add.ok && unread ? old : i.add,
            launch: unsure("launch") ? held("launch") : i.launch,
          },
        ];
      }),
    [picked, ctx, byAction, snap.loading, unread],
  );
  useEffect(() => {
    const known = new Map(items.filter((i) => i.node).map((i) => [i.key, i.node]));
    if (picked.some((p) => !p.node && known.has(p.key))) {
      setPicked((prev) => prev.map((p) => (!p.node && known.has(p.key) ? { ...p, node: known.get(p.key) } : p)));
    }
  }, [items, picked, setPicked]);
  const keys = useMemo(() => new Set(items.map((i) => i.key)), [items]);
  const pool = useMemo(() => candidates(v), [v]);
  const found = useMemo(() => search(pool, text), [pool, text]);
  const typed = useMemo(() => planRefs(text), [text]);
  const typedOk = typed.refs.length > 0 && !typed.bad.length;
  const picks = useMemo(() => (flowOn ? runPicks(v) : []), [flowOn, v]);
  const runsFound = useMemo(() => searchRuns(picks, text, typed.refs), [picks, text, typed.refs]);
  const runsShown = runsFound.slice(0, PLAN_SHOWN);
  const addN = items.filter((i) => i.add.ok).length;
  const launchN = items.filter((i) => i.launch.ok).length;
  const off = busy || writing;
  const retryOf = (action: PlanAction) =>
    items.filter((i) => {
      const r = byAction.get(actKey(i.key, action));
      return r?.retry && (action === "addToFlow" ? i.add.ok : i.launch.ok);
    }).map((i) => i.key);
  const retries = (["addToFlow", "launch"] as const).map((a) => [a, retryOf(a)] as const).filter(([, k]) => k.length);
  const policy = useMemo(() => policyLines(ctx), [ctx]);

  const pick = useCallback(
    (refs: readonly string[]) => {
      const have = new Set(picked.map((p) => p.key));
      const add: PlanPick[] = [];
      for (const ref of refs) {
        const item = planItem(ref, ctx);
        if (!item || have.has(item.key)) continue;
        have.add(item.key);
        add.push({ ref, key: item.key, node: item.node });
      }
      if (add.length) setPicked((p) => [...p, ...add]);
      return add.length;
    },
    [picked, ctx, setPicked],
  );

  const drop = (key: string) => {
    setPicked((p) => p.filter((r) => r.key !== key));
    setResults((prev) => {
      if (!prev.has(key)) return prev;
      const next = new Map(prev);
      next.delete(key);
      return next;
    });
    setByAction((prev) => {
      const next = new Map(prev);
      next.delete(actKey(key, "addToFlow"));
      next.delete(actKey(key, "launch"));
      return next;
    });
    setHint("");
  };

  const toggle = (ref: string, key: string, label: string) => {
    if (keys.has(key)) {
      drop(key);
      setHint(`Removed ${label}.`);
    } else {
      pick([ref]);
      setHint(`Picked ${label}.`);
    }
  };

  const takeTyped = () => {
    const n = pick(typed.refs);
    setText("");
    setHint(n ? `Picked ${issues(n)}.` : "Already picked.");
    input.current?.focus();
  };

  const run = (action: PlanAction, only: ReadonlySet<string> | null = null) => {
    if (off) return;
    const go = items.filter((i) => i.github && (action === "addToFlow" ? i.add.ok : i.launch.ok) && (!only || only.has(i.key)));
    if (!go.length) return;
    setBusy(true);
    setSaid({ text: action === "launch" ? `Launching ${issues(go.length)}...` : `Adding ${issues(go.length)} to the queue...`, bad: false });
    store.bulkFlow(bulkArgs({ action }, go)).then(
      (res) => {
        setBusy(false);
        if (!res) {
          setSaid({ text: "Another graph change is still saving. Try again in a moment.", bad: true });
          return;
        }
        const per = itemResults(action, res);
        setResults((prev) => new Map([...prev, ...per]));
        setByAction((prev) => new Map([...prev, ...[...per].map(([k, r]) => [actKey(k, action), r] as const)]));
        const sum = bulkSummary({ action }, res, new Map(go.map((i) => [i.ref, { id: i.key, name: i.label }])));
        setSaid("err" in sum ? { text: sum.err, bad: true } : { text: sum.text, bad: !sum.ok });
      },
      (e: unknown) => {
        setBusy(false);
        const unknown: ItemResult = { ok: false, text: "No reply came back, so this may or may not have applied. Read the flow again to see where it stands. To send it again, remove it and pick it again.", action, retry: false };
        setResults((prev) => new Map([...prev, ...go.map((i) => [i.key, unknown] as const)]));
        setByAction((prev) => new Map([...prev, ...go.map((i) => [actKey(i.key, action), unknown] as const)]));
        setSaid({ text: `Could not tell whether the change applied: ${errText(e)}`, bad: true });
      },
    );
  };

  const shownList = found.slice(0, PLAN_SHOWN);
  const listNote = !v
    ? snap.error
      ? "Could not read the flow, so there is no list to pick from. Type or paste an issue reference."
      : flowOn
        ? "Reading the flow's issues..."
        : "The flow queue is off, so there is no list to pick from. Type or paste an issue reference."
    : !pool.length
      ? flowOn
        ? "The flow has no open issues to pick from. Type or paste an issue reference."
        : "The flow queue is off, so there is no list to pick from. Type or paste an issue reference."
        : !found.length
          ? "No issue in the flow matches. Type or paste an issue reference."
          : found.length > PLAN_SHOWN
            ? `Showing ${PLAN_SHOWN} of ${found.length}. Type more to narrow the list.`
            : "";

  return (
    <dialog
      ref={dialog}
      className="run-dlg plan-dlg"
      aria-labelledby={head}
      aria-describedby={sub}
      onClose={onClose}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="rd-head">
        <h2 id={head}>Plan work</h2>
        <p className="rd-meta" id={sub}>
          Pick issues to add to the flow's queue or to launch now, or preview a run of an epic or a lane. Nothing changes until you press an action.
        </p>
      </div>
      <div className="rd-body pl-body">
        <section className="pl-sec" data-part="policy" aria-label="How work starts">
          <ul className="pl-policy">
            {policy.map((l) => (
              <li key={l}>{l}</li>
            ))}
          </ul>
          {unread ? (
            <p className="pl-meta">
              The last flow read failed, so this may be out of date and Add to the queue waits for a fresh read.{" "}
              <button type="button" className="ni-btn" data-quiet="" aria-disabled={snap.loading || undefined} onClick={() => !snap.loading && readAgain()}>
                Read the flow again
              </button>
            </p>
          ) : null}
        </section>
        <section className="pl-sec" data-part="find" aria-label="Find issues">
          <label className="pl-find">
            <span>Issue, URL or search</span>
            <input
              ref={input}
              type="search"
              enterKeyHint="go"
              autoComplete="off"
              spellCheck={false}
              placeholder="owner/repo#41, an issue URL, a lane, or words from a title"
              aria-describedby={hintId}
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                setHint("");
              }}
              onKeyDown={(e) => {
                if (e.key !== "Enter") return;
                e.preventDefault();
                const lane = laneNamed(picks, text);
                if (lane) onRun(lane.target, e.currentTarget);
                else if (typedOk) takeTyped();
                else if (found.length === 1) toggle(found[0]!.ref, found[0]!.key, found[0]!.label);
                else if (!found.length && runsFound.length === 1) onRun(runsFound[0]!.target, e.currentTarget);
                else if (text.trim()) setHint(typed.refs.length ? `Not an issue reference: ${typed.bad.join(", ")}.` : "Pick an issue, epic or lane from the lists, or type owner/repo#41, an issue URL or a lane's name.");
              }}
            />
          </label>
          <p className="pl-meta" id={hintId} role="status" aria-live="polite">
            {hint}
          </p>
          {typedOk ? (
            <button type="button" className="ni-btn pl-typed" data-go="" onClick={takeTyped}>
              {typed.refs.length === 1 ? `Pick ${typed.refs[0]}` : `Pick ${typed.refs.length} typed issues`}
            </button>
          ) : null}
          {shownList.length ? (
            <ul className="pl-cands" aria-label="Issues in the flow">
              {shownList.map((c) => {
                const on = keys.has(c.key);
                return (
                  <li key={c.key}>
                    <button type="button" className="pl-cand" aria-pressed={on} data-issue={c.key} onClick={() => toggle(c.ref, c.key, c.label)}>
                      <span className="pl-l">{c.label}</span>
                      <span className="pl-t">{c.title}</span>
                      <span className="pl-where">{c.where}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          ) : null}
          {listNote ? <p className="pl-meta">{listNote}</p> : null}
        </section>
        {v?.enabled && flowOn ? (
          <section className="pl-sec" data-part="runs" aria-labelledby={`${head}-runs`}>
            <h3 id={`${head}-runs`}>Run an epic or a lane</h3>
            <p className="pl-meta">A run covers one epic's open sub-issues or one lane's issues, never the issues picked above. Pick one to preview the run: nothing starts until you confirm it there.</p>
            {runsShown.length ? <RunList picks={runsShown} onRun={onRun} onShowRun={onShowRun} /> : null}
            <p className="pl-meta">
              {!picks.length
                ? "The flow has no open epic or lane to run."
                : !runsFound.length
                  ? "No epic or lane matches."
                  : runsFound.length > PLAN_SHOWN
                    ? `Showing ${PLAN_SHOWN} of ${runsFound.length}. Type more to narrow the list.`
                    : ""}
            </p>
          </section>
        ) : null}
        <section className="pl-sec" data-part="picked" aria-labelledby={`${head}-picked`}>
          <h3 id={`${head}-picked`}>
            Picked <span className="rd-n num">{items.length}</span>
          </h3>
          {items.length ? (
            <>
              {items.length > 1 ? <p className="pl-meta">Each action acts on every issue on its own. These issues are not an epic or a run, and their order here is not the order the flow starts them in.</p> : null}
              <ul className="pl-items">
                {items.map((i) => {
                  const node = i.github ? nodeById(v, i.ref) : null;
                  return (
                    <Item
                      key={i.key}
                      item={i}
                      result={results.get(i.key)}
                      busy={off}
                      run={i.github && i.subIssues ? epicPick(picks, i.ref) : null}
                      onRun={onRun}
                      onShowRun={onShowRun}
                      onDrop={() => drop(i.key)}
                      onOpen={() => onLaunchElsewhere(i.ref)}
                      onInspect={node && i.subIssues ? () => onInspect(node) : null}
                      onRead={readAgain}
                    />
                  );
                })}
              </ul>
            </>
          ) : (
            <p className="rd-none">Nothing picked yet.</p>
          )}
        </section>
        {items.length ? (
          <section className="pl-sec" data-part="effects" aria-label="What each action does">
            <p className="pl-eff" data-act="addToFlow">
              <strong>Add to the queue.</strong> {effectOf("addToFlow", items, ctx)}
            </p>
            <p className="pl-eff" data-act="launch">
              <strong>Launch now.</strong> {effectOf("launch", items, ctx)}
            </p>
          </section>
        ) : null}
      </div>
      <div className="rd-foot pl-foot">
        <p className="rd-msg" role="status" aria-live="polite" data-bad={said?.bad ? "" : undefined}>
          {said?.text ?? ""}
        </p>
        <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
          Close
        </button>
        {retries.map(([action, keys]) => (
          <button key={action} type="button" className="ni-btn" data-quiet="" data-act="retry" aria-disabled={off || undefined} onClick={() => run(action, new Set(keys))}>
            {retries.length > 1 ? `Retry ${keys.length} failed ${action === "launch" ? "launches" : "adds"}` : `Retry ${keys.length} failed`}
          </button>
        ))}
        <button type="button" className="ni-btn" data-act="addToFlow" aria-disabled={off || !addN || undefined} onClick={() => run("addToFlow")}>
          {addN ? `Add ${issues(addN)} to the queue` : "Add to the queue"}
        </button>
        <button type="button" className="ni-btn" data-go="" data-act="launch" aria-disabled={off || !launchN || undefined} onClick={() => run("launch")}>
          {launchN ? `Launch ${issues(launchN)} now` : "Launch now"}
        </button>
      </div>
    </dialog>
  );
}

export function PlanProvider({ children }: { children: ReactNode }) {
  const [gen, setGen] = useState(0);
  const [open, setOpen] = useState(false);
  const draft = useDraft();
  const from = useRef<HTMLElement | null>(null);
  const { close: closeInspector, inspect } = useInspector();
  const composer = useOptionalComposer();
  const closeComposer = composer?.close;
  const launchRef = composer?.launchRef;
  const auth = useBoard((s) => s.auth);

  useEffect(() => {
    if (auth) setOpen(false);
  }, [auth]);

  const show = useCallback(
    (el?: HTMLElement | null) => {
      if (open) return;
      from.current = el ?? activeEl();
      closeInspector(false);
      closeComposer?.(false);
      setGen((g) => g + 1);
      setOpen(true);
    },
    [open, closeInspector, closeComposer],
  );

  const close = useCallback((focus = false) => {
    setOpen(false);
    const back = from.current;
    from.current = null;
    if (focus) requestAnimationFrame(() => focusFirst(back));
  }, []);

  const elsewhere = useCallback(
    (ref: string) => {
      const back = from.current;
      close(false);
      launchRef?.(ref, back);
    },
    [close, launchRef],
  );

  const applied = [...draft.results.values()].filter((r) => r.ok).length;
  const drafted = draft.busy || draft.picked.length > applied;
  const api = useMemo<PlanApi>(() => ({ open, drafted, show, close }), [open, drafted, show, close]);
  return (
    <PlanContext.Provider value={api}>
      {children}
      {open && !auth ? (
        <PartGuard name="Plan work">
          <PlanHost key={gen} draft={draft} onClose={() => close(true)} onLaunchElsewhere={elsewhere} from={from} close={close} inspect={inspect} />
        </PartGuard>
      ) : null}
    </PlanContext.Provider>
  );
}

function PlanHost({ draft, onClose, onLaunchElsewhere, from, close, inspect }: Omit<DialogProps, "onInspect" | "onRun" | "onShowRun"> & { from: { current: HTMLElement | null }; close: (focus?: boolean) => void; inspect: ReturnType<typeof useInspector>["inspect"] }) {
  const targetOf = useNodeTarget();
  const openRun = useOpenRun();
  const showRun = useShowRun();
  const onRun = useCallback(
    (t: GraphRunTarget, el: HTMLElement) =>
      openRun(t, el, {
        land: () => {
          const back = from.current;
          close(false);
          return back;
        },
      }),
    [openRun, from, close],
  );
  const onShowRun = useCallback(
    (id: string) => {
      const back = from.current;
      close(false);
      showRun(id, back);
    },
    [showRun, from, close],
  );
  const onInspect = useCallback(
    (n: GraphNode) => {
      const back = from.current;
      close(false);
      inspect(targetOf(n), back);
    },
    [from, close, inspect, targetOf],
  );
  return <PlanDialog draft={draft} onClose={onClose} onLaunchElsewhere={onLaunchElsewhere} onInspect={onInspect} onRun={onRun} onShowRun={onShowRun} />;
}
