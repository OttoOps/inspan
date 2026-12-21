import { act, render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { vi } from "vitest";
import type { BoardApi } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { ContextBody } from "../api/generated/ContextBody";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { LayoutClient } from "../api/layouts";
import { FullProvider } from "../panes/FullMessage";
import { InspectProvider, type InspectTarget } from "../panes/inspect";
import { PaneMemoryProvider } from "../panes/memory";
import type { Ticket, TreePr, TreeWorker } from "../panes/tickets";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { fakeEventSources } from "./fakeEventSource";
import { boardLayouts, flowView, usageStats } from "./fixtures";
import { composerFakes, settingsFakes } from "./apiFakes";

export const NOW = Date.parse("2026-12-01T10:30:00Z");
export const minsAgo = (m: number) => new Date(NOW - m * 60000).toISOString();

export function pr(number: number, overrides: Partial<TreePr> = {}): TreePr {
  return { url: `https://github.com/acme/widgets/pull/${number}`, number, state: "open", verdict: "review", ...overrides };
}

export function worker(thread: string, overrides: Partial<TreeWorker> = {}): TreeWorker {
  return { thread, label: `${thread} label`, status: "idle", done: false, upAt: minsAgo(10), lastUp: "03:20", ...overrides };
}

export function ticket(n: number, overrides: Partial<Ticket> = {}): JsonValue {
  const t: Ticket = {
    thread: `th-${n}`,
    label: `widgets#${n}`,
    issue: `acme/widgets#${n}`,
    repo: "acme/widgets",
    title: `Ticket ${n}`,
    status: "idle",
    done: false,
    workers: [],
    upAt: minsAgo(10),
    lastProgressAt: minsAgo(10),
    activeSlots: 1,
    ...overrides,
  };
  return t as unknown as JsonValue;
}

export function rollup(id: string, overrides: Partial<InitiativeRollup> = {}): InitiativeRollup {
  return {
    id,
    name: `Initiative ${id}`,
    kind: "epic_run",
    repo: "acme/widgets",
    runId: id,
    epicId: "acme/widgets#100",
    progress: { done: 2, total: 5, running: 1, blocked: 0, failed: 0, needsYou: 0, idle: 0, paused: 0, waiting: 0, ready: 2, skipped: 0, graphWaiting: [], graphReady: ["acme/widgets#30", "acme/widgets#31"], graphDone: ["acme/widgets#1", "acme/widgets#2"], graphSkipped: [] },
    slots: { used: 1, activeWork: 1, activeWorkers: 1, includesWatcher: false },
    health: { state: "advancing", reason: "" },
    ...overrides,
  };
}

export function node(n: number, initiativeId: string | null, overrides: Partial<GraphNode> = {}): GraphNode {
  return {
    id: `acme/widgets#${n}`,
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Issue ${n}`,
    state: "open",
    tracked: true,
    labels: [],
    priority: null,
    milestone: null,
    track: "",
    trackBy: "",
    parent: null,
    subIssues: [],
    moreSubIssues: false,
    blockedBy: [],
    moreBlockers: false,
    unlocks: [],
    flowList: null,
    ready: false,
    external: false,
    ticket: { thread: `th-${n}`, link: null, status: "running" },
    warnings: [],
    initiativeId,
    ...overrides,
  };
}

export function flowWith(initiatives: InitiativeRollup[], nodes: GraphNode[], overrides: Partial<FlowView> = {}): FlowView {
  return flowView({ initiatives, graph: { nodes, edges: [], warnings: [] }, syncedAt: minsAgo(5), ...overrides });
}

export async function mountPane(ui: ReactNode, state: BoardState, opts: { flow?: FlowView; api?: Partial<BoardApi> } = {}) {
  const sources = fakeEventSources();
  const api: BoardApi = {
    state: vi.fn(() => new Promise<never>(() => {})),
    flow: vi.fn(async () => opts.flow ?? flowView({ enabled: false })),
    usageStats: vi.fn(async () => usageStats()),
    models: vi.fn(async () => ({ instanceLabels: {} })),
    runAction: vi.fn(async () => ({})),
    startTriage: vi.fn(async () => null),
    applyTriage: vi.fn(async () => ({ ok: true })),
    dismissTriage: vi.fn(async () => ({ dismissed: true })),
    syncLinks: vi.fn(async () => ({ ok: true })),
    editEdge: vi.fn(async () => ({ ok: true })),
    editIssue: vi.fn(async () => ({ ok: true })),
    optIn: vi.fn(async () => ({ ok: true })),
    bulkFlow: vi.fn(async () => ({ ok: true, action: "addToFlow", results: [], flow: null })),
    runPreview: vi.fn(async () => ({ slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] })),
    runStart: vi.fn(async () => ({})),
    closeEmptyOffer: vi.fn(async () => ({ closed: true })),
    answerCard: vi.fn(async () => ({ ok: true })),
    discussCard: vi.fn(async () => ({ ok: true, asked: true })),
    dismissCard: vi.fn(async () => ({ ok: true })),
    snoozeCard: vi.fn(async () => ({ ok: true })),
    wakeCard: vi.fn(async () => ({ woke: true })),
    message: vi.fn(async () => ({ body: "" })),
    cardContext: vi.fn(async () => ({})),
    plan: vi.fn(async () => { throw new Error("no split plan"); }),
    openLink: vi.fn(async () => ({ opened: true })),
    pauseLink: vi.fn(async () => ({ ok: true })),
    closeTicket: vi.fn(async () => ({ ok: true })),
    settleTicket: vi.fn(async () => ({ ok: true })),
    settleAsk: vi.fn(async () => ({ ok: true })),
    settleDone: vi.fn(async () => ({ ok: true })),
    pendingLaunch: vi.fn(async () => ({})),
    newIssue: vi.fn(async () => ({})),
    putContext: vi.fn(async (id: string, body: ContextBody) => ({ context: { id, name: body.name ?? id, spec: body.spec ?? {}, createdAt: "", updatedAt: "" }, rev: 2 })),
    deleteContext: vi.fn(async (id: string) => ({ deleted: id, rev: 2 })),
    ...composerFakes(),
    ...settingsFakes(),
    ...opts.api,
  };
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  const inspected: InspectTarget[] = [];
  const user = userEvent.setup({ delay: null, advanceTimers: (ms) => vi.advanceTimersByTime(ms) });
  render(
    <BoardStoreProvider store={store}>
      <InspectProvider onInspect={(t) => inspected.push(t)}>
        <FullProvider>
          <PaneMemoryProvider>{ui}</PaneMemoryProvider>
        </FullProvider>
      </InspectProvider>
    </BoardStoreProvider>,
  );
  const emit = (next: BoardState) =>
    act(async () => {
      sources.last().emit("state", next);
      await vi.advanceTimersByTimeAsync(0);
    });
  const push = (next: BoardState) => sources.last().emit("state", next);
  await emit(state);
  return { api, store, user, emit, push, inspected, sources };
}
