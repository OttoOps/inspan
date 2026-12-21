import { act, render } from "@testing-library/react";
import type { ReactNode } from "react";
import { vi } from "vitest";
import type { BoardApi } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { ContextBody } from "../api/generated/ContextBody";
import type { FlowView } from "../api/generated/FlowView";
import type { LayoutClient } from "../api/layouts";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { composerFakes, settingsFakes } from "../test/apiFakes";
import { boardLayouts, boardState, flowView, usageStats } from "../test/fixtures";
import { fakeEventSources } from "../test/fakeEventSource";
import type { PrefStorage } from "../theme/prefs";

export function fakeApi(overrides: Partial<BoardApi> = {}): BoardApi {
  return {
    state: vi.fn(() => new Promise<never>(() => {})),
    flow: vi.fn(async () => flowView()),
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
    answerCard: vi.fn(),
    discussCard: vi.fn(),
    dismissCard: vi.fn(),
    snoozeCard: vi.fn(),
    wakeCard: vi.fn(),
    message: vi.fn(async () => ({ body: "" })),
    cardContext: vi.fn(async () => ({ message: "" })),
    plan: vi.fn(async () => { throw new Error("no split plan"); }),
    openLink: vi.fn(async () => ({ opened: true })),
    pauseLink: vi.fn(async () => ({ ok: true })),
    closeTicket: vi.fn(async () => ({ ok: true })),
    settleTicket: vi.fn(async () => ({ ok: true })),
    settleAsk: vi.fn(async () => ({ ok: true })),
    settleDone: vi.fn(async () => ({ ok: true })),
    pendingLaunch: vi.fn(async () => ({})),
    newIssue: vi.fn(async () => ({})),
    putContext: vi.fn(async (id: string, body: ContextBody) => ({
      context: { id, name: body.name ?? id, spec: body.spec ?? {}, createdAt: "", updatedAt: "" },
      rev: 2,
    })),
    deleteContext: vi.fn(async (id: string) => ({ deleted: id, rev: 2 })),
    ...composerFakes(),
    ...settingsFakes(),
    ...overrides,
  };
}

export function memoryStorage(entries: Record<string, string> = {}): PrefStorage & { data: Map<string, string> } {
  const data = new Map(Object.entries(entries));
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
}

export function renderWithStore(ui: ReactNode, opts: { flow?: FlowView; api?: Partial<BoardApi> } = {}) {
  const sources = fakeEventSources();
  const api = fakeApi({ ...(opts.flow ? { flow: vi.fn(async () => opts.flow as FlowView) } : {}), ...opts.api });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  const view = render(<BoardStoreProvider store={store}>{ui}</BoardStoreProvider>);
  const emit = (overrides: Partial<BoardState> = {}) => act(async () => sources.last().emit("state", boardState(overrides)));
  return { store, sources, view, emit };
}
