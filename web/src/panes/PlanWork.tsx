import { createContext, Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { GraphRunTarget } from "../api/board";
import type { GraphNode } from "../api/generated/GraphNode";
import { useOpenRun, useShowRun } from "../graph/RunDialog";
import { bulkArgs, bulkSummary } from "../graph/select";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { Seats } from "../launch/Manifest";
import { Exits, Layer, useExit } from "../layout/Exits";
import { useGlide } from "../layout/glide";
import { Icon } from "../layout/icons";
import { Lead } from "../layout/Lead";
import { useBoard, useBoardStore } from "../store/react";
import { PartGuard } from "../shell/lazy";
import { activeEl, focusFirst } from "./focusBack";
import { Segs } from "./FlowQueue";
import { useInspector } from "./inspect";
import { Glyph, type MarkState } from "./Mark";
import { safeUrl } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import {
  candidates,
  epicPick,
  flowModeLabel,
  heldUp,
  itemResults,
  laneNamed,
  planForecast,
  planItem,
  planRefs,
  policyLines,
  readyHeaderWhy,
  runningTally,
  runPicks,
  search,
  searchRuns,
  type Candidate,
  type ItemResult,
  type PlanAction,
  type PlanItem,
  type PlanState,
  type RunPick,
} from "./plan";
import { nodeById } from "./queue";
import "../graph/graph.css";
import "../launch/composer.css";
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
  ready: "pr-green",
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
  const reading = useRef<"queued" | "loading" | null>(null);
  useEffect(() => store.subscribe(() => {
    if (!reading.current) return;
    const snap = store.getState().flow;
    if (snap.loading) {
      reading.current = "loading";
      return;
    }
    if (reading.current === "queued") return;
    reading.current = null;
    if (snap.error) setSaid({ text: `Could not read the flow: ${errText(snap.error)}`, bad: true });
    else if (snap.data?.stale) setSaid({ text: `Could not read the flow from GitHub, so the planner still shows the last read.`, bad: true });
    else setSaid({ text: "Read the flow again.", bad: false });
  }), [store, setSaid]);
  return useCallback(() => {
    setSaid({ text: "Reading the flow again...", bad: false });
    reading.current = "queued";
    store.refreshFlow({ force: true }).catch((e: unknown) => {
      reading.current = null;
      setSaid({ text: `Could not read the flow: ${errText(e)}`, bad: true });
    });
  }, [store, setSaid]);
}

type PlanPick = Pick<PlanItem, "key" | "ref" | "node">;

function useDraft() {
  const [picked, setPicked] = useState<PlanPick[]>([]);
  const [results, setResults] = useState<ReadonlyMap<string, ItemResult>>(new Map());
  const [byAction, setByAction] = useState<ReadonlyMap<string, ItemResult>>(new Map());
  const [said, setSaid] = useState<Said | null>(null);
  const [busy, setBusy] = useState(false);
  const readAgain = useReadAgain(setSaid);
  const turns = useRef(0);
  const keep = useRef<ReadonlyMap<string, number>>(new Map());
  useLayoutEffect(() => {
    const was = keep.current;
    keep.current = new Map(picked.map((p) => [p.key, was.get(p.key) ?? ++turns.current]));
  }, [picked]);
  const record = useCallback((action: PlanAction, sent: ReadonlyMap<string, number>, per: Iterable<readonly [string, ItemResult]>) => {
    const mine = [...per].filter(([k]) => sent.has(k) && keep.current.get(k) === sent.get(k));
    setResults((prev) => new Map([...prev, ...mine]));
    setByAction((prev) => new Map([...prev, ...mine.map(([k, r]) => [actKey(k, action), r] as const)]));
  }, []);
  return { picked, setPicked, results, setResults, byAction, setByAction, keep, record, said, setSaid, busy, setBusy, readAgain };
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

function fateTag(item: PlanItem): { mark: MarkState; text: string } {
  if (item.liveMark && item.liveWord) return { mark: item.liveMark, text: item.liveWord };
  if (item.state === "ready" && item.queueAt) return { mark: "pr-green", text: `Queue #${item.queueAt}` };
  if (item.state === "optedOut" && item.add.ok && item.predictedAt) return { mark: MARK.optedOut, text: `Joins #${item.predictedAt}` };
  if (item.state === "blocked" && item.hard) return { mark: "fail", text: "Blocked" };
  return { mark: MARK[item.state], text: item.word };
}

function PickedRow({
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
  const tag = fateTag(item);
  const warn = item.launch.ok && heldUp(item);
  const showState = item.state !== "ready" && item.state !== "optedOut";
  const named = item.state === "blocked" && !!item.lineSegs;
  const told = item.add.ok || item.state === "blocked" || item.state === "ready";
  return (
    <li className="pl-item mf-row" data-key={item.key} data-issue={item.key} data-state={item.state} data-fate={item.launch.ok ? "starts" : "open"}>
      <span className={`mf-g s-${tag.mark}`}>
        <Glyph state={tag.mark} />
      </span>
      <span className="pl-item-head">
        <span className="mf-t" title={item.title || undefined}>{item.title || item.label}</span>
      </span>
      <span className={`mf-w s-${tag.mark}`}>{tag.text}</span>
      <button type="button" className="mf-x" aria-label={`Remove ${item.label} from the plan`} title="Remove from plan" onClick={onDrop}>
        <Icon name="dismiss" small />
      </button>
      <div className="pl-item-body">
        <div className="pl-item-sub">
          <span className="mf-ref">
            {u ? (
              <a href={u} target="_blank" rel="noopener noreferrer" className="pl-ref-link">
                {item.label}
              </a>
            ) : (
              item.label
            )}
          </span>
          {item.order ? (
            <span className="pl-order" data-part="order">
              {item.order}
            </span>
          ) : null}
        </div>
        {showState ? (
          <p className="pl-line" data-part="state" data-check={named || undefined}>
            {item.lineSegs ? <Segs segs={item.lineSegs} /> : item.line}
          </p>
        ) : (
          <p className="sr" data-part="state">
            {item.lineSegs ? <Segs segs={item.lineSegs} /> : item.line}
          </p>
        )}
        {item.blockers.length && !named ? (
          <p className="pl-meta" data-part="blockers" data-check={warn || undefined}>
            {`Blocked by ${item.blockers.join(", ")}${item.moreBlockers ? " and more" : ""}.`}
          </p>
        ) : null}
        {item.hold && !item.blockers.length ? (
          <p className="pl-meta" data-part="hold" data-check="">
            {`${item.hold.text}.`}
          </p>
        ) : null}
        {item.subIssues ? (
          <p className="pl-meta" data-part="epic" data-check="">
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
          <li data-gate="add" data-ok={item.add.ok ? "" : undefined} className={told ? "sr" : undefined}>
            {item.add.ok ? "Can be added to the queue." : `Add to the queue: no. ${item.add.why}`}
          </li>
          {!item.launch.ok ? (
            <li data-gate="launch">
              {`Launch now: no. ${item.launch.why}`}
            </li>
          ) : (
            <li data-gate="launch" data-ok="" className="sr">
              Can launch now.
            </li>
          )}
        </ul>
        {item.state === "uncovered" ? (
          <p className="pl-meta" data-part="alt">
            To queue it, add its repository to flow.repos or flow.includeRepos in the config. Launch now still starts a ticket.
          </p>
        ) : null}
        {item.state === "other" ? (
          <p className="pl-meta" data-part="alt">
            <button type="button" className="cmp-btn pl-alt-btn" aria-disabled={busy || undefined} onClick={() => !busy && onOpen()}>
              {`Open ${item.label} in Launch`}
            </button>
          </p>
        ) : null}
        {item.state === "unread" ? (
          <p className="pl-meta" data-part="alt">
            If its repository is outside the flow, add it to flow.repos or flow.includeRepos to queue it. Launch now still starts a ticket.{" "}
            <button type="button" className="cmp-link" aria-disabled={busy || undefined} onClick={() => !busy && onRead()}>
              Read the flow again
            </button>
          </p>
        ) : null}
        {result ? (
          <p className="pl-res" data-part="result" data-ok={result.ok ? "" : undefined}>
            {result.text}
          </p>
        ) : null}
      </div>
    </li>
  );
}

const GROUPS = [
  { group: "ready", name: "Ready in the queue", why: "" },
  { group: "addable", name: "Not queued", why: "Can add to queue or launch now" },
  { group: "waiting", name: "Held & waiting", why: "Blocked, skipped, or in a run" },
] as const;

function CandidateRow({ c, picked, onToggle }: { c: Candidate; picked: boolean; onToggle: () => void }) {
  const running = c.group === "running";
  const showDetail = Boolean(c.detail) && !running;
  const rankTag = c.group === "ready" && c.rank ? `#${c.rank}` : null;
  const aria = [
    c.label,
    c.title,
    rankTag ? `queue ${rankTag}` : "",
    c.detail || c.where,
    picked ? "picked" : "",
  ].filter(Boolean).join(", ");
  return (
    <li className="nx-row" data-key={c.key}>
      <button
        type="button"
        className={`nx-b pl-cand${running ? " pl-cand-run" : ""}`}
        aria-pressed={picked}
        aria-label={aria}
        data-issue={c.key}
        data-group={c.group}
        data-facts={showDetail ? "" : undefined}
        onClick={onToggle}
      >
        <span className={`mf-g s-${c.mark}`}>
          <Glyph state={c.mark} />
        </span>
        <span className="nx-t pl-cand-title">
          {rankTag ? <span className="pl-rank num">{rankTag}</span> : null}
          <span className="pl-cand-name">{c.title || c.shortLabel}</span>
        </span>
        <span className="mf-ref">{c.shortLabel}</span>
        {showDetail ? (
          <span className="nx-f pl-cand-f" data-tone={c.detailTone}>
            {c.detail}
          </span>
        ) : null}
        {running ? (
          <span className={`pl-run-state s-${c.mark}`}>
            {picked ? <Icon name="clear" small /> : null}
            {c.detail}
          </span>
        ) : (
          <span className="nx-add pl-check" data-on={picked ? "" : undefined} aria-hidden="true">
            <Icon name={picked ? "clear" : "launch"} small />
          </span>
        )}
      </button>
    </li>
  );
}

function RunList({ picks, onRun, onShowRun }: { picks: readonly RunPick[]; onRun: (t: GraphRunTarget, from: HTMLElement) => void; onShowRun: (id: string) => void }) {
  return (
    <ul className="pl-runs" aria-label="Epics and lanes">
      {picks.map((r) => (
        <li key={r.key} className="pl-run-li" data-target={r.key}>
          <button
            type="button"
            className="nx-b pl-run-b"
            aria-haspopup="dialog"
            data-facts=""
            aria-label={`Preview a run of ${r.say}${r.title ? `, ${r.title}` : ""}: ${r.where}${r.open ? `, run ${r.open.id} ${r.open.state}` : ""}`}
            onClick={(e) => onRun(r.target, e.currentTarget)}
          >
            <span className="mf-g s-run">
              <Icon name="runs" small />
            </span>
            <span className="nx-t">{r.title || r.name}</span>
            <span className="mf-ref">{r.name}</span>
            <span className="nx-f">
              <span>{r.where}</span>
              {r.open ? <span className="pl-run-open">{`Run ${r.open.id} ${r.open.state}`}</span> : null}
            </span>
            <span className="pl-run-go" aria-hidden="true">
              <Icon name="chevron" small />
            </span>
          </button>
          {r.open ? (
            <button type="button" className="cmp-link pl-show" data-act="show-run" onClick={() => onShowRun(r.open!.id)}>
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
  const exit = useExit(dialog);
  const input = useRef<HTMLInputElement>(null);
  const tray = useRef<HTMLDivElement>(null);
  const browse = useRef<HTMLDivElement>(null);
  const head = useId();
  const rulesId = useId();
  const hintId = useId();
  const flowOn = !!board?.flow;
  const v = snap.data;
  const room = board ? board.capacity.slotsFree : null;
  const ctx = useMemo(() => ({ flowOn, v, room, board }), [flowOn, v, room, board]);
  const [text, setText] = useState("");
  const [hint, setHint] = useState<{ text: string; quiet: boolean }>({ text: "", quiet: false });
  const [rulesOpen, setRulesOpen] = useState(false);
  const [runningOpen, setRunningOpen] = useState(false);
  const { picked, setPicked, results, setResults, byAction, setByAction, record, said, setSaid, busy, setBusy, readAgain } = draft;
  const unread = !!snap.error || !!v?.stale;

  useEffect(() => input.current?.focus(), []);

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
        const reading = { ok: false, why: "The flow is being read again, so its launch policy may change. Add it once the read lands.", short: "Waiting for the flow's read to land" };
        const old = { ok: false, why: "The last flow read failed, so the launch policy shown may be out of date. Read the flow again first.", short: "Read the flow again first" };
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
  const pool = useMemo(() => candidates(v, board), [v, board]);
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
  const fc = useMemo(() => planForecast(items, ctx), [items, ctx]);
  const modeWord = flowModeLabel(ctx);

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
    setHint({ text: "", quiet: false });
  };

  const clearAll = () => {
    setPicked([]);
    setResults(new Map());
    setByAction(new Map());
    setHint({ text: "Cleared all picked issues.", quiet: true });
    input.current?.focus();
  };

  const toggle = (ref: string, key: string, label: string) => {
    if (keys.has(key)) {
      drop(key);
      setHint({ text: `Removed ${label}.`, quiet: true });
    } else {
      pick([ref]);
      setHint({ text: `Picked ${label}.`, quiet: true });
    }
  };

  const takeTyped = () => {
    const n = pick(typed.refs);
    setText("");
    setHint({ text: n ? `Picked ${issues(n)}.` : "Already picked.", quiet: true });
    input.current?.focus();
  };

  const run = (action: PlanAction, only: ReadonlySet<string> | null = null) => {
    if (off) return;
    const go = items.filter((i) => i.github && (action === "addToFlow" ? i.add.ok : i.launch.ok) && (!only || only.has(i.key)));
    if (!go.length) return;
    setBusy(true);
    setSaid({ text: action === "launch" ? `Launching ${issues(go.length)}...` : `Adding ${issues(go.length)} to the queue...`, bad: false });
    const sent = draft.keep.current;
    store.bulkFlow(bulkArgs({ action }, go)).then(
      (res) => {
        setBusy(false);
        if (!res) {
          setSaid({ text: "Another graph change is still saving. Try again in a moment.", bad: true });
          return;
        }
        const per = itemResults(action, res);
        record(action, sent, per);
        const sum = bulkSummary({ action }, res, new Map(go.map((i) => [i.ref, { id: i.key, name: i.label }])));
        setSaid("err" in sum ? { text: sum.err, bad: true } : { text: sum.text, bad: !sum.ok });
      },
      (e: unknown) => {
        setBusy(false);
        const unknown: ItemResult = { ok: false, text: "No reply came back, so this may or may not have applied. Read the flow again to see where it stands. To send it again, remove it and pick it again.", action, retry: false };
        record(action, sent, go.map((i) => [i.key, unknown] as const));
        setSaid({ text: `Could not tell whether the change applied: ${errText(e)}`, bad: true });
      },
    );
  };

  const { groups, actionable, shownList, runningAll } = useMemo(() => {
    const can = found.filter((c) => c.group !== "running");
    const shown = GROUPS.flatMap((g) => can.filter((c) => c.group === g.group)).slice(0, PLAN_SHOWN);
    return {
      groups: GROUPS.map((g) => ({ ...g, total: can.filter((c) => c.group === g.group).length, rows: shown.filter((c) => c.group === g.group) })).filter((g) => g.total),
      actionable: can.length,
      shownList: shown,
      runningAll: found.filter((c) => c.group === "running"),
    };
  }, [found]);
  const runningRows = runningAll.slice(0, PLAN_SHOWN);
  const tally = useMemo(() => runningTally(runningAll), [runningAll]);
  const searching = text.trim().length > 0;
  const hasActionable = actionable > 0;
  const showRunning = searching || runningOpen || !hasActionable;
  const readyWhy = useMemo(() => readyHeaderWhy(v), [v]);

  const browseSig = shownList.map((c) => c.key).join("\n");
  const traySig = items.map((i) => i.key).join("\n");
  useGlide({ root: browse, rows: "[data-key]", signature: browseSig, push: browseSig });
  useGlide({ root: tray, rows: "[data-key]", signature: traySig, push: traySig });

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
        : actionable > PLAN_SHOWN
          ? `Showing ${PLAN_SHOWN} of ${actionable}. Type more to narrow the list.`
          : "";

  return (
    <dialog
      ref={dialog}
      className="plan-dlg"
      aria-labelledby={head}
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
      {...exit}
    >
      <div className="cmp-top pl-head">
        <h2 id={head}>Plan work</h2>
        <button
          type="button"
          className="pl-rules-btn"
          aria-label={`${modeWord}, Rules`}
          aria-expanded={rulesOpen}
          aria-controls={rulesOpen ? rulesId : undefined}
          onClick={() => setRulesOpen((o) => !o)}
        >
          <span>{modeWord}</span>
          <span className="pl-rules-sep" aria-hidden="true">·</span>
          <span>Rules</span>
          <Icon name={rulesOpen ? "collapse" : "chevron"} small />
        </button>
        <button type="button" className="cmp-x" aria-label="Close" onClick={onClose}>
          <Icon name="dismiss" />
        </button>
      </div>

      <Exits>
        {rulesOpen ? (
          <Layer key="rules" as="section" id={rulesId} className="pl-rules" data-part="policy" aria-label="How work starts">
            <ul className="pl-policy">
              {policy.map((l) => (
                <li key={l}>{l}</li>
              ))}
            </ul>
          </Layer>
        ) : null}
      </Exits>

      <div className="pl-top-pin">
        {unread ? (
          <div className="pl-alert" role="alert">
            <span className="mf-g s-fail">
              <Glyph state="alert" />
            </span>
            <span className="pl-alert-text">
              The last flow read failed, so this may be out of date and Add to the queue waits for a fresh read.
            </span>
            <button type="button" className="cmp-btn pl-alert-btn" onClick={readAgain}>
              Read the flow again
            </button>
          </div>
        ) : null}

        <section className="pl-find-sec" data-part="find" aria-label="Find issues">
          <div className="pl-search">
            <span className="pl-search-ico" aria-hidden="true">
              <Icon name="search" small />
            </span>
            <input
              ref={input}
              type="search"
              enterKeyHint="go"
              autoComplete="off"
              spellCheck={false}
              aria-label="Issue, URL or search"
              placeholder="owner/repo#41, an issue URL, a lane, or words"
              aria-describedby={hintId}
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                setHint({ text: "", quiet: false });
              }}
              onKeyDown={(e) => {
                if (e.key !== "Enter") return;
                e.preventDefault();
                const lane = laneNamed(picks, text);
                if (lane) onRun(lane.target, e.currentTarget);
                else if (typedOk) takeTyped();
                else if (found.length === 1) toggle(found[0]!.ref, found[0]!.key, found[0]!.label);
                else if (!found.length && runsFound.length === 1) onRun(runsFound[0]!.target, e.currentTarget);
                else if (text.trim()) setHint({ text: typed.refs.length ? `Not an issue reference: ${typed.bad.join(", ")}.` : "Pick an issue, epic or lane from the lists, or type owner/repo#41, an issue URL or a lane's name.", quiet: false });
              }}
            />
          </div>
          {typedOk ? (
            <button type="button" className="cmp-go pl-typed" onClick={takeTyped}>
              {typed.refs.length === 1 ? `Pick ${typed.refs[0]}` : `Pick ${typed.refs.length} typed issues`}
            </button>
          ) : null}
          <p className={hint.quiet ? "sr" : "pl-hint"} id={hintId} role="status" aria-live="polite">
            {hint.text}
          </p>
        </section>

        {items.length > 0 ? (
          <section className="pl-picked" ref={tray} data-part="picked" aria-labelledby={`${head}-picked`}>
            <div className="nx-h pl-picked-h">
              <h3 id={`${head}-picked`}>
                Picked <b className="num">{items.length}</b>
              </h3>
              {items.length > 1 ? (
                <button type="button" className="cmp-link pl-clear" onClick={clearAll}>
                  Clear all {items.length}
                </button>
              ) : null}
            </div>
            <ul className="mf pl-items">
              {items.map((i) => {
                const node = i.github ? nodeById(v, i.ref) : null;
                return (
                  <PickedRow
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
            {items.length > 1 ? (
              <p className="pl-meta pl-multi">
                Acts on each issue on its own. These issues are not an epic or a run.
              </p>
            ) : null}
          </section>
        ) : null}
      </div>

      <div className="cmp-body pl-body" ref={browse}>
        {shownList.length > 0 ? (
          <ul className="nx pl-list" aria-label="Issues in the flow">
            {groups.map((g) => (
              <Fragment key={g.group}>
                <li className="pl-gh" role="presentation">
                  <span className="nx-h">
                    {g.name} <b className="num">{g.total}</b>
                    <span>{g.group === "ready" ? readyWhy : g.why}</span>
                  </span>
                </li>
                {g.rows.map((c) => (
                  <CandidateRow key={c.key} c={c} picked={keys.has(c.key)} onToggle={() => toggle(c.ref, c.key, c.label)} />
                ))}
              </Fragment>
            ))}
          </ul>
        ) : null}

        {listNote ? <p className="pl-meta">{listNote}</p> : null}

        {v?.enabled && flowOn && picks.length > 0 ? (
          <section className="nx-g pl-runs-sec" data-part="runs" aria-labelledby={`${head}-runs`}>
            <h3 className="nx-h" id={`${head}-runs`}>
              Run an epic or a lane <b className="num">{runsFound.length}</b>
              <span>Preview before starting</span>
            </h3>
            {runsShown.length ? <RunList picks={runsShown} onRun={onRun} onShowRun={onShowRun} /> : null}
            {!runsFound.length ? (
              <p className="pl-meta">No epic or lane matches.</p>
            ) : runsFound.length > PLAN_SHOWN ? (
              <p className="pl-meta">{`Showing ${PLAN_SHOWN} of ${runsFound.length}. Type more to narrow the list.`}</p>
            ) : null}
          </section>
        ) : null}

        {runningRows.length > 0 ? (
          <section className="pl-run-sec" aria-label="Already on the board">
            {!searching && hasActionable ? (
              <button
                type="button"
                className="pl-fold"
                aria-expanded={runningOpen}
                onClick={() => setRunningOpen((o) => !o)}
              >
                <Icon name={runningOpen ? "collapse" : "chevron"} small />
                <span className="pl-fold-t">
                  Already on the board <b className="num">{tally.total}</b>
                </span>
                <span className="pl-tally">
                  {tally.parts.map((p) => (
                    <span key={p.key} className={`pl-tally-p s-${p.mark}`}>
                      <Glyph state={p.mark} />
                      {p.text}
                    </span>
                  ))}
                </span>
              </button>
            ) : (
              <div className="nx-h">
                Already on the board <b className="num">{tally.total}</b>
                <span>Ticket open · cannot start again</span>
              </div>
            )}
            {showRunning ? (
              <ul className="pl-list">
                {runningRows.map((c) => (
                  <CandidateRow key={c.key} c={c} picked={keys.has(c.key)} onToggle={() => toggle(c.ref, c.key, c.label)} />
                ))}
              </ul>
            ) : null}
            {showRunning && tally.total > PLAN_SHOWN ? (
              <p className="pl-meta">{`Showing ${PLAN_SHOWN} of ${tally.total}. Type more to narrow the list.`}</p>
            ) : null}
          </section>
        ) : null}
      </div>

      <div className="cmp-dock pl-dock">
        <div className="pl-dock-top">
          <Lead tone={fc.lead.tone} focus={fc.lead.focus} rest={fc.lead.rest} sub={fc.lead.sub} />
          {fc.flowCap ? (
            <span className="pl-flow-pill num" data-full={fc.flowCap.flow.free === 0 ? "" : undefined}>
              {fc.flowCap.flow.free === 0
                ? `Flow ${fc.flowCap.flow.used}/${fc.flowCap.flow.cap} full`
                : `Flow ${fc.flowCap.flow.used}/${fc.flowCap.flow.cap}`}
            </span>
          ) : null}
        </div>

        <Seats plan={{ lines: [], starts: fc.seatsStarts, room: fc.room }} />

        <section className="pl-acts" data-part="effects" aria-label="What each action does">
          <div className="pl-act-col" data-act="addToFlow" data-ready={addN > 0 ? "" : undefined}>
            <button
              type="button"
              className="cmp-btn pl-act-btn"
              data-act="addToFlow"
              aria-describedby={`${head}-add${fc.add.warning ? ` ${head}-add-warn` : ""}`}
              aria-disabled={off || !addN || undefined}
              onClick={() => run("addToFlow")}
            >
              {addN ? `Add ${issues(addN)} to the queue` : "Add to the queue"}
            </button>
            <p className="pl-eff" id={`${head}-add`} data-act="addToFlow">
              {addN > 0 ? fc.add.summary : fc.add.offReason}
            </p>
            {fc.add.warning ? (
              <p className="pl-eff-warn" id={`${head}-add-warn`} data-tone={fc.add.warnTone ?? undefined}>
                {fc.add.warning}
              </p>
            ) : null}
          </div>

          <div className="pl-act-col" data-act="launch" data-ready={launchN > 0 ? "" : undefined}>
            <button
              type="button"
              className="cmp-go pl-act-btn"
              data-go=""
              data-act="launch"
              aria-describedby={`${head}-launch${fc.launch.warning ? ` ${head}-launch-warn` : ""}`}
              data-idle={!launchN ? "" : undefined}
              aria-disabled={off || !launchN || undefined}
              onClick={() => run("launch")}
            >
              {launchN ? `Launch ${issues(launchN)} now` : "Launch now"}
            </button>
            <p className="pl-eff" id={`${head}-launch`} data-act="launch">
              {launchN > 0 ? fc.launch.summary : fc.launch.offReason}
            </p>
            {fc.launch.warning ? (
              <p className="pl-eff-warn" id={`${head}-launch-warn`} data-tone={fc.launch.warnTone ?? undefined}>
                {fc.launch.warning}
              </p>
            ) : null}
          </div>
        </section>

        <div className="pl-foot-msg" data-empty={said?.text || retries.length ? undefined : ""}>
          <p className="rd-msg" role="status" aria-live="polite" data-bad={said?.bad ? "" : undefined}>
            {said?.text ?? ""}
          </p>
          {retries.map(([action, rkeys]) => (
            <button
              key={action}
              type="button"
              className="cmp-btn"
              data-act="retry"
              aria-disabled={off || undefined}
              onClick={() => run(action, new Set(rkeys))}
            >
              {retries.length > 1 ? `Retry ${rkeys.length} failed ${action === "launch" ? "launches" : "adds"}` : `Retry ${rkeys.length} failed`}
            </button>
          ))}
        </div>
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
      <Exits>
        {open && !auth ? (
          <PartGuard key={gen} name="Plan work">
            <PlanHost draft={draft} onClose={() => close(true)} onLaunchElsewhere={elsewhere} from={from} close={close} inspect={inspect} />
          </PartGuard>
        ) : null}
      </Exits>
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
