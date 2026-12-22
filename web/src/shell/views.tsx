import type { ComponentType, KeyboardEvent, MouseEvent, ReactNode } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { Icon, type IconName } from "../layout/icons";
import { Tick } from "../layout/Lead";
import { SummaryView } from "../layout/PaneFrame";
import { useBoard } from "../store/react";
import type { PaneSpec } from "../layout/registry";
import { ACTIVITY_PANES, DISPATCH_PANES, DOCKABLE_PANES, NEW_ISSUES_PANE, QUEUE_PANES } from "../panes";
import { doneTickets } from "../panes/activity";
import { activityHash, tabFromHash } from "../panes/Finished";
import { readyCount } from "../panes/queue";
import { QueueLead } from "../panes/QueueLead";
import { useDueCount } from "../panes/attention";
import type { BoardStoreState } from "../store/store";
import type { PrefStorage } from "../theme/prefs";

export type ViewId = "dispatch" | "issues" | "queue" | "activity";

export interface ViewSpec {
  id: ViewId;
  title: string;
  short?: string;
  icon: IconName;
  digit: string;
  go: string;
  panes: readonly PaneSpec[];
  solo: PaneSpec | null;
  stack: boolean;
  lead?: ComponentType;
  pair?: boolean;
  dock?: readonly PaneSpec[];
  count: (b: BoardState, s: BoardStoreState, awake: number) => number;
  countWord: string;
  hot: boolean;
}

export const VIEWS: readonly ViewSpec[] = [
  { id: "dispatch", title: "Dispatch", icon: "overview", digit: "1", go: "d", panes: DISPATCH_PANES, dock: DOCKABLE_PANES, solo: null, stack: false, count: (_b, _s, awake) => awake, countWord: "waiting on you", hot: true },
  {
    id: "issues",
    title: "Triage",
    icon: "newIssues",
    digit: "2",
    go: "n",
    panes: [NEW_ISSUES_PANE],
    solo: NEW_ISSUES_PANE,
    stack: false,
    count: (b) => b.counts.newIssues,
    countWord: "to triage",
    hot: false,
  },
  {
    id: "queue",
    title: "Queue & graph",
    short: "Queue",
    icon: "queue",
    digit: "3",
    go: "q",
    panes: QUEUE_PANES,
    solo: null,
    stack: true,
    lead: QueueLead,
    count: (b, s) => (b.flow ? readyCount(s.flow.data) : 0),
    countWord: "ready in the flow queue",
    hot: false,
  },
  {
    id: "activity",
    title: "Activity & Settled",
    short: "Activity",
    icon: "activity",
    digit: "4",
    go: "a",
    panes: ACTIVITY_PANES,
    solo: null,
    stack: false,
    pair: true,
    count: (b) => doneTickets(b).length,
    countWord: "to settle",
    hot: false,
  },
];

export const VIEW_KEY = "t3board.view";

export function viewSpec(id: ViewId): ViewSpec {
  return VIEWS.find((v) => v.id === id) ?? (VIEWS[0] as ViewSpec);
}

export function viewOfPane(pane: string): ViewId | null {
  return VIEWS.find((v) => v.panes.some((p) => p.id === pane))?.id ?? null;
}

function known(v: string | null | undefined): ViewId | null {
  return VIEWS.find((x) => x.id === v)?.id ?? null;
}

const LEGACY: Readonly<Record<string, (tab: string) => readonly [ViewId, string | null]>> = {
  decisions: () => ["dispatch", "needs"],
  needs: () => ["dispatch", "needs"],
  prs: () => ["dispatch", "prs"],
  tickets: (tab) => (tab === "graph" ? ["queue", "graph"] : ["done", "settled", "activity"].includes(tab) ? ["activity", "finished"] : ["dispatch", "issues"]),
};

function legacy(hash: string): readonly [ViewId, string | null] | null {
  const [head = "", tab = ""] = hash.replace(/^#/, "").split("-");
  return LEGACY[head]?.(tab) ?? null;
}

export function viewFromHash(hash: string): ViewId | null {
  return known(hash.replace(/^#/, "").split("-")[0]) ?? legacy(hash)?.[0] ?? null;
}

export function paneFromHash(hash: string): string | null {
  return legacy(hash)?.[1] ?? null;
}

export function initialView(storage: PrefStorage | null): ViewId {
  let hash = "";
  try {
    hash = window.location.hash;
  } catch {
    hash = "";
  }
  const fromHash = viewFromHash(hash);
  if (fromHash) return fromHash;
  try {
    return known(storage?.getItem(VIEW_KEY)) ?? "dispatch";
  } catch {
    return "dispatch";
  }
}

function remember(id: ViewId, storage: PrefStorage | null): void {
  try {
    storage?.setItem(VIEW_KEY, id);
  } catch {
    return;
  }
}

export function saveView(id: ViewId, storage: PrefStorage | null): void {
  remember(id, storage);
  try {
    if (window.location.hash.split("-")[0] === `#${id}`) return;
    const hash = window.location.hash;
    const activity = legacy(hash) ? (tabFromHash(hash) === "settled" ? "#activity-settled" : "#activity") : activityHash();
    window.history.replaceState(window.history.state, "", id === "activity" ? activity : `#${id}`);
  } catch {
    return;
  }
}

function ViewTab({ v, selected, onPick }: { v: ViewSpec; selected: boolean; onPick: (e: MouseEvent<HTMLButtonElement>) => void }) {
  const awake = useDueCount();
  const n = useBoard((s) => (s.board ? v.count(s.board, s, awake) : 0));
  return (
    <button
      type="button"
      role="tab"
      className="vtab"
      id={`vtab-${v.id}`}
      data-view={v.id}
      aria-selected={selected}
      aria-controls={`view-${v.id}`}
      tabIndex={selected ? 0 : -1}
      aria-keyshortcuts={v.digit}
      aria-label={n ? `${v.title}, ${n} ${v.countWord}` : v.title}
      title={`${v.title} (${v.digit})`}
      onClick={onPick}
    >
      <Icon name={v.icon} />
      <span className="vtab-t">
        {v.short && v.title.startsWith(v.short) ? (
          <>
            {v.short}
            <span className="vtab-long">{v.title.slice(v.short.length)}</span>
          </>
        ) : (
          v.title
        )}
      </span>

      {n ? (
        <span className="vtab-n num" data-hot={v.hot ? "" : undefined}>
          <Tick n={n} />
        </span>
      ) : null}
    </button>
  );
}

const TAB_STEP: Readonly<Record<string, (i: number, n: number) => number>> = {
  ArrowRight: (i, n) => (i + 1) % n,
  ArrowLeft: (i, n) => (i - 1 + n) % n,
  Home: () => 0,
  End: (_i, n) => n - 1,
};

export function ViewTabs({ view, onPick, dispatch }: { view: ViewId; dispatch?: ReactNode; onPick: (id: ViewId) => boolean }) {
  const key = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = TAB_STEP[e.key];
    if (!step || e.ctrlKey || e.metaKey || e.altKey) return;
    const from = (e.target as HTMLElement).closest<HTMLElement>("[role=tab]")?.dataset.view ?? view;
    const i = VIEWS.findIndex((v) => v.id === from);
    const to = VIEWS[step(i, VIEWS.length)];
    if (!to) return;
    e.preventDefault();
    if (onPick(to.id)) e.currentTarget.querySelector<HTMLElement>(`#vtab-${to.id}`)?.focus();
  };
  return (
    <div className="views" role="tablist" aria-label="Board views" onKeyDown={key}>
      {dispatch}
      {VIEWS.map((v) => v.id === "dispatch" && dispatch ? null : (
        <ViewTab
          key={v.id}
          v={v}
          selected={v.id === view}
          onPick={(e) => {
            if (!onPick(v.id)) e.currentTarget.parentElement?.querySelector<HTMLElement>(`#vtab-${view}`)?.focus();
          }}
        />
      ))}
    </div>
  );
}

export function SoloPane({ spec }: { spec: PaneSpec }) {
  const summary = spec.useSummary();
  const { Body } = spec;
  return (
    <div className="solo">
      <section className="pane solo-pane" data-pane={spec.id} aria-labelledby={`pane-${spec.id}-title`}>
        <header className="pane-bar">
          <h2 className="pane-title" id={`pane-${spec.id}-title`}>
            <Icon name={spec.icon} />
            <span className="pane-title-text">{spec.title}</span>
          </h2>
          <SummaryView summary={summary} />
        </header>
        <div className="pane-body" id={`pane-${spec.id}-body`}>
          <Body />
        </div>
      </section>
    </div>
  );
}

function PairPane({ spec }: { spec: PaneSpec }) {
  const summary = spec.useSummary();
  const { Body, Tools } = spec;
  return (
    <section className="pane pair-pane" data-pane={spec.id} aria-labelledby={`pane-${spec.id}-title`}>
      <header className="pane-bar">
        <h2 className="pane-title" id={`pane-${spec.id}-title`}>
          <Icon name={spec.icon} />
          <span className="pane-title-text">{spec.title}</span>
        </h2>
        <SummaryView summary={summary} />
        {Tools ? <Tools /> : null}
      </header>
      <div className="pane-body" id={`pane-${spec.id}-body`}>
        <Body />
      </div>
    </section>
  );
}

export function PanePair({ panes }: { panes: readonly PaneSpec[] }) {
  return (
    <div className="pair">
      {panes.map((p) => (
        <PairPane key={p.id} spec={p} />
      ))}
    </div>
  );
}

function StackPane({ spec }: { spec: PaneSpec }) {
  const shown = spec.useShown?.() ?? true;
  const summary = spec.useSummary();
  if (!shown) return null;
  const { Body, Tools } = spec;
  return (
    <section className="pane stack-pane" data-pane={spec.id} aria-labelledby={`pane-${spec.id}-title`}>
      <header className="pane-bar">
        <h2 className="pane-title" id={`pane-${spec.id}-title`}>
          <Icon name={spec.icon} />
          <span className="pane-title-text">{spec.title}</span>
        </h2>
        <SummaryView summary={summary} />
        {Tools ? <Tools /> : null}
      </header>
      <div className="pane-body" id={`pane-${spec.id}-body`}>
        <Body />
      </div>
    </section>
  );
}

export function PaneStack({ panes, lead: Lead }: { panes: readonly PaneSpec[]; lead?: ComponentType | undefined }) {
  const [first, ...rest] = panes;
  return (
    <div className="stack">
      <div className="stack-first">
        {Lead ? <Lead /> : null}
        {first ? <StackPane spec={first} /> : null}
      </div>
      {rest.map((p) => (
        <StackPane key={p.id} spec={p} />
      ))}
    </div>
  );
}
