import { Fragment, useCallback, useEffect, useMemo, useState, type MouseEvent, type ReactNode } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import { useBoardFilter } from "../filter/FilterProvider";
import type { PaneSummary } from "../layout/registry";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { activeTriage } from "../store/store";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { Mark, type MarkState } from "./Mark";
import { usePaneMemory } from "./memory";
import { safeUrl } from "./needs";
import {
  blockedFacts,
  flowPhase,
  hotBlocked,
  isExternal,
  issueId,
  nodeOf,
  readyFacts,
  readySlots,
  readyWhy,
  refText,
  SLOT_TIP,
  slotsLine,
  triageOf,
  triageRunning,
  type RefLike,
  type Seg,
  type Slot,
} from "./queue";
import { TriageBox } from "./Triage";
import "./newIssues.css";
import "./queue.css";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

const ALL_OPEN: Readonly<Record<"blocked" | "skipped", boolean>> = { blocked: true, skipped: true };

export const FLOW_OFF = "Flow queue is off. Nothing is queued or launched from GitHub; use Launch to start work.";

function RefLink({ r, home }: { r: RefLike; home: string | null }) {
  const text = refText(r, home);
  const u = safeUrl(r.url);
  return u ? (
    <a href={u} target="_blank" rel="noopener noreferrer" title={r.title ?? undefined}>
      {text}
    </a>
  ) : (
    <span>{text}</span>
  );
}

export function Segs({ segs }: { segs: readonly Seg[] }) {
  return (
    <>
      {segs.map((s, i) => (typeof s === "string" ? <Fragment key={i}>{s}</Fragment> : <RefLink key={i} r={s.ref} home={s.home} />))}
    </>
  );
}

interface RowIssue extends RefLike {
  title: string;
  external?: boolean;
}

interface RowProps {
  i: RowIssue;
  n: number;
  facts: readonly Seg[][];
  node: GraphNode | null;
  external: boolean;
  slot?: Slot | undefined;
  hot?: boolean;
}

function FlowRow({ i, n, facts, node, external, slot, hot }: RowProps) {
  const { current, inspect } = useInspector();
  const id = issueId(i);
  const target: InspectTarget | null = node ? { kind: "issue", key: node.id } : null;
  const gh = safeUrl(i.url);
  const click = (e: MouseEvent<HTMLLIElement>) => {
    const el = e.target as HTMLElement;
    if (!target || e.defaultPrevented || e.button !== 0 || el.closest("a, button")) return;
    if (String(window.getSelection?.() ?? "")) return;
    const btn = e.currentTarget.querySelector<HTMLElement>(".fq-t");
    if (btn) inspect(target, btn);
  };
  const shown = facts.filter((f) => f.length);
  return (
    <li
      className="fq-row"
      data-key={id}
      data-issue={node?.id ?? id}
      data-hot={hot ? "" : undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      onClick={click}
    >
      <span className="fq-n num" aria-hidden={n ? undefined : true}>
        {n || ""}
      </span>
      <span className="fq-1">
        <span className="fq-l" title={id}>
          {gh ? (
            <a href={gh} target="_blank" rel="noopener noreferrer" aria-label={`Open issue ${i.label} on GitHub`}>
              {i.label}
            </a>
          ) : (
            i.label
          )}
        </span>
        {target ? (
          <button type="button" className="fq-t" title={i.title || undefined} aria-label={`Inspect ${i.label}${i.title ? `: ${i.title}` : ""}`} onClick={(e) => inspect(target, e.currentTarget)}>
            {i.title || "Inspect"}
          </button>
        ) : (
          <span className="fq-t fq-t-plain" title={i.title || undefined}>
            {i.title}
          </span>
        )}
        {external ? (
          <span className="fq-pill" title={SLOT_TIP.external}>
            <Mark state="external" word="external" pill />
          </span>
        ) : null}
        {slot ? (
          <span className="fq-slot" data-offer={slot.offer ? "" : undefined} data-part="slot" title={slot.offer ? SLOT_TIP.offer : SLOT_TIP.ready}>
            {slot.text}
          </span>
        ) : null}
      </span>
      {shown.length ? (
        <span className="fq-2" data-part="why">
          {shown.map((f, k) => (
            <Fragment key={k}>
              {k ? <span aria-hidden="true"> · </span> : null}
              <span>
                <Segs segs={f} />
              </span>
            </Fragment>
          ))}
        </span>
      ) : null}
    </li>
  );
}

interface Col {
  id: "ready" | "blocked" | "skipped";
  title: string;
  mark: MarkState;
  rows: ReactNode[];
  total: number;
  why?: string;
}

function Fold({ col, open, onToggle, filtering, count }: { col: Col; open: boolean; onToggle: () => void; filtering: boolean; count: number | string }) {
  const listId = `fq-${col.id}-list`;
  return (
    <section className="fq-col" data-col={col.id} aria-label={col.title}>
      <button type="button" className="fq-h fq-fold" aria-expanded={open} aria-controls={listId} onClick={onToggle}>
        <svg className="fq-chev" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
          <path d="M4 6l4 4 4-4" />
        </svg>
        <Mark state={col.mark} word={col.title} />
        <span className="fq-hn num">{filtering ? count : col.total}</span>
      </button>
      <ul className="fq-list" id={listId} aria-label={`${col.title} issues`} hidden={!open}>
        {col.rows}
      </ul>
    </section>
  );
}

function useFlowData() {
  const board = useBoard((s) => s.board);
  const snap = useBoard((s) => s.flow);
  return { board, snap, v: board?.flow ? snap.data : null };
}

export function FlowQueue() {
  const { board, snap, v } = useFlowData();
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const filter = useBoardFilter();
  const { inspect } = useInspector();
  const triageRaw = useBoard(activeTriage);
  const triage = useMemo(() => triageOf(triageRaw), [triageRaw]);
  const [open, setOpen] = usePaneMemory("flow:open", ALL_OPEN);
  const [closedErr, setClosedErr] = usePaneMemory<string | null>("flow:closedErr", null);
  const [said, setSaid] = useState("");
  const [starting, setStarting] = useState(false);
  const [startErr, setStartErr] = useState<string | null>(null);

  const cards = board?.cards;
  const rows = useMemo(() => {
    if (!v?.enabled) return null;
    const slots = readySlots(v.queue, v.free, cards ?? []);
    const ready = v.queue.map((i, n) => ({ i, n: n + 1, node: nodeOf(v, i), external: isExternal(v, i), slot: slots[n], phase: flowPhase(v, i, ["ready"]) }));
    const blocked = v.blocked.map((b) => ({ b, node: nodeOf(v, b), external: isExternal(v, b), hot: hotBlocked(v, b), phase: flowPhase(v, b, ["blocked"]) }));
    const skipped = v.skipped.map((i) => ({ i, node: nodeOf(v, i), external: isExternal(v, i), phase: flowPhase(v, i, []) }));
    return { slots, ready, blocked, skipped };
  }, [v, cards]);

  const build = useCallback(
    (row: HTMLElement): MenuSpec | null => {
      const key = row.dataset.key;
      if (!key || !v) return null;
      const i = [...v.queue, ...v.blocked, ...v.skipped].find((x) => issueId(x) === key);
      if (!i) return null;
      const node = nodeOf(v, i);
      const gh = safeUrl(i.url);
      const opener = row.querySelector<HTMLElement>(".fq-t") ?? row;
      const refs = new Map<string, string>();
      for (const a of row.querySelectorAll<HTMLAnchorElement>('[data-part="why"] a')) {
        const href = a.getAttribute("href");
        if (href && !refs.has(href)) refs.set(href, a.textContent ?? href);
      }
      return {
        label: `Actions for ${i.label}`,
        items: [
          node ? { id: "inspect", label: "Inspect", name: `Inspect ${i.label}`, run: () => inspect({ kind: "issue", key: node.id }, opener) } : null,
          gh ? { id: "github", label: "Open on GitHub", href: gh, name: `Open issue ${i.label} on GitHub` } : null,
          "sep",
          ...[...refs].map(([href, text]) => ({ id: `ref:${href}`, label: `Open ${text}`, href })),
          "sep",
          {
            id: "copy",
            label: "Copy reference",
            name: `Copy reference ${key}`,
            run: () => {
              const fail = () => setSaid(`Could not copy ${key}. It is ${key}.`);
              try {
                navigator.clipboard.writeText(key).then(() => setSaid(`Copied ${key}.`), fail);
              } catch {
                fail();
              }
            },
          },
        ],
      };
    },
    [v, inspect],
  );
  const [menuOn, menu] = useRowMenu(".fq-row", build);

  if (!board) return <p className="pane-note">Loading the board.</p>;

  const err = !board.flow ? null : snap.error ? `Could not read the flow queue: ${snap.error.message}` : v?.stale ? "Could not read the flow queue from GitHub, so this is the last read." : null;
  const showErr = err && err !== closedErr ? err : null;
  const busy = snap.loading;
  const running = starting || triageRunning(triage);
  const canTriage = (snap.data?.graph?.nodes.length ?? 0) > 0 || !!triage;

  const refresh = () => {
    if (busy) return;
    setClosedErr(null);
    void store.refreshFlow();
  };
  const startTriage = () => {
    if (running) return;
    setStarting(true);
    setStartErr(null);
    store.startTriage().then(
      () => setSaid("Started read-only DAG triage."),
      (e: unknown) => {
        setStartErr(errText(e));
        setSaid(`Could not start DAG triage: ${errText(e)}`);
      },
    ).finally(() => setStarting(false));
  };

  const ctl = (
    <div className="fq-ctl">
      {canTriage ? (
        <button type="button" className="ni-btn" data-quiet="" aria-disabled={running || undefined} onClick={startTriage}>
          {running ? "Triaging DAG..." : "Triage DAG"}
        </button>
      ) : null}
      {board.flow ? (
        <button type="button" className="ni-btn" data-quiet="" aria-label="Refresh the flow queue from GitHub" aria-disabled={busy || undefined} onClick={refresh}>
          Refresh
        </button>
      ) : null}
    </div>
  );

  const status = (
    <p className="sr" role="status" aria-live="polite">
      {said}
    </p>
  );

  const triageBox = <TriageBox triage={triage} startErr={startErr} onCloseStartErr={() => setStartErr(null)} onSaid={setSaid} />;

  if (!v || !rows) {
    return (
      <div className="fq-pane">
        {status}
        {canTriage || board.flow ? ctl : null}
        {showErr ? <ErrStrip text={showErr} onClose={() => setClosedErr(showErr)} /> : null}
        {triageBox}
        {!showErr ? <p className="pane-note">{!board.flow ? FLOW_OFF : v ? "The flow queue is not enabled." : "Reading the flow queue."}</p> : null}
      </div>
    );
  }

  const readyRows = rows.ready.filter((r) => filter.flowIssue(r.i, r.phase));
  const blockedRows = rows.blocked.filter((r) => filter.flowIssue(r.b, r.phase));
  const skippedRows = rows.skipped.filter((r) => filter.flowIssue(r.i, r.phase));
  const toggle = (k: "blocked" | "skipped") => setOpen((o) => ({ ...o, [k]: !o[k] }));

  return (
    <div className="fq-pane">
      {status}
      {ctl}
      {showErr ? <ErrStrip text={showErr} onClose={() => setClosedErr(showErr)} /> : null}
      {triageBox}
      <div className="fq-strip" onContextMenu={menuOn.onContextMenu} onKeyDown={menuOn.onKeyDown}>
        <section className="fq-col" data-col="ready" aria-labelledby="fq-ready-h">
          <h3 className="fq-h" id="fq-ready-h">
            <Mark state="launch" word="Ready" />
            <span className="fq-why meta">{readyWhy(v.queue.length, rows.slots)}</span>
            {filter.on ? <span className="fq-hn num">{filter.count(readyRows.length, v.queue.length)}</span> : null}
          </h3>
          {readyRows.length ? (
            <ol className="fq-list" aria-label="Ready queue">
              {readyRows.map((r) => (
                <FlowRow key={issueId(r.i)} i={r.i} n={r.n} facts={readyFacts(r.i)} node={r.node} external={r.external} slot={r.slot} />
              ))}
            </ol>
          ) : (
            <p className="pane-note fq-empty">{filter.on && v.queue.length ? "No ready issues match the filter." : "No ready issues."}</p>
          )}
        </section>
        {v.blocked.length ? (
          <Fold
            col={{
              id: "blocked",
              title: "Blocked by dependency",
              mark: "alert",
              total: v.blocked.length,
              rows: blockedRows.map((r) => <FlowRow key={issueId(r.b)} i={r.b} n={0} facts={blockedFacts(r.b)} node={r.node} external={r.external} hot={r.hot} />),
            }}
            open={open.blocked}
            onToggle={() => toggle("blocked")}
            filtering={filter.on}
            count={filter.count(blockedRows.length, v.blocked.length)}
          />
        ) : null}
        {v.skipped.length ? (
          <Fold
            col={{
              id: "skipped",
              title: "Skipped",
              mark: "idle",
              total: v.skipped.length,
              rows: skippedRows.map((r) => <FlowRow key={issueId(r.i)} i={r.i} n={0} facts={readyFacts(r.i)} node={r.node} external={r.external} />),
            }}
            open={open.skipped}
            onToggle={() => toggle("skipped")}
            filtering={filter.on}
            count={filter.count(skippedRows.length, v.skipped.length)}
          />
        ) : null}
      </div>
      {menu}
    </div>
  );
}

export function ErrStrip({ text, onClose, action = "Close" }: { text: string; onClose: () => void; action?: string }) {
  return (
    <p className="ni-err" role="alert">
      <span className="ni-err-text">{text}</span>
      <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
        {action}
      </button>
    </p>
  );
}

export function useFlowShown(): boolean {
  const { board, snap, v } = useFlowData();
  if (!board) return true;
  if (!board.flow) return true;
  return !v || v.enabled || !!snap.error || v.stale === true;
}

export function useFlowSummary(): PaneSummary {
  const { board, v } = useFlowData();
  const filter = useBoardFilter();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    if (!board.flow) return { count: null, text: "Off", urgency: null };
    if (!v) return { count: null, text: "Loading", urgency: null };
    if (!v.enabled) return { count: null, text: "Not enabled", urgency: null };
    const n = v.queue.filter((i) => filter.flowIssue(i, flowPhase(v, i, ["ready"]))).length;
    return { count: filter.count(n, v.queue.length), text: slotsLine(v), urgency: null };
  }, [board, v, filter]);
}


