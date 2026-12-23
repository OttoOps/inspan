import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cardKey, type BoardApi, type IssueReply, type ModelsView } from "../api/board";
import { ApiError } from "../api/errors";
import type { ContextBody } from "../api/generated/ContextBody";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { FlowView } from "../api/generated/FlowView";
import type { LayoutClient } from "../api/layouts";
import { boardLayouts, boardState, card, exceptionCard, flowView, newIssue as fixtureIssue, usageStats } from "../test/fixtures";
import { fakeEventSources } from "../test/fakeEventSource";
import { run } from "../test/flow";
import { activeTriage, BACKOFF_MAX_MS, flowRead, BACKOFF_START_MS, createBoardStore, EVENTS_PATH, FLOW_POLL_MS, FLOW_TIMEOUT_MS, isStale, MODELS_RETRY_MS, ISSUE_LAND_MS, LAYOUTS_RETRIES, LAYOUTS_RETRY_MS, STREAM_SILENCE_MS } from "./store";
import { composerFakes, settingsFakes } from "../test/apiFakes";
import type { FakeEventSource } from "../test/fakeEventSource";

const KEEPALIVE_MS = 25000;

async function pinging(source: FakeEventSource, ms: number): Promise<void> {
  for (let left = ms; left > 0; left -= KEEPALIVE_MS) {
    await vi.advanceTimersByTimeAsync(Math.min(left, KEEPALIVE_MS));
    source.emit("ping", "ping");
  }
}

function fakeApi(overrides: Partial<BoardApi> = {}): BoardApi {
  return {
    state: vi.fn(async () => boardState()),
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
    answerCard: vi.fn(async () => ({ ok: true })),
    discussCard: vi.fn(async () => ({ ok: true, asked: true })),
    dismissCard: vi.fn(async () => ({ ok: true })),
    snoozeCard: vi.fn(async () => ({ ok: true })),
    wakeCard: vi.fn(async () => ({ woke: true })),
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
    putContext: vi.fn(async (id: string, body: ContextBody) => ({ context: { id, name: body.name ?? id, spec: body.spec ?? {}, createdAt: "", updatedAt: "" }, rev: 2 })),
    deleteContext: vi.fn(async (id: string) => ({ deleted: id, rev: 2 })),
    ...composerFakes(),
    ...settingsFakes(),
    ...overrides,
  };
}

function fakeLayouts(overrides: Partial<LayoutClient> = {}): LayoutClient {
  return {
    list: vi.fn(async () => boardLayouts()),
    saveBucket: vi.fn(),
    savePreset: vi.fn(),
    remove: vi.fn(),
    ...overrides,
  };
}

function setup(opts: { loopback?: boolean; api?: Partial<BoardApi>; layouts?: Partial<LayoutClient> } = {}) {
  const sources = fakeEventSources();
  const api = fakeApi(opts.api);
  const layouts = fakeLayouts(opts.layouts);
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: opts.loopback ?? true });
  return { store, api, layouts, sources };
}

describe("board store", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("holds one snooze per card until its request settles, then lets it be tried again", async () => {
    const snoozeCard = vi.fn().mockRejectedValueOnce(new ApiError("network", "The board could not reach inspan.", 0, null)).mockResolvedValue({ ok: true });
    const { store } = setup({ api: { snoozeCard } });
    const c = card();
    const first = store.snoozeCard(c, Date.now() + 3600_000);
    expect(store.getState().snoozeBusy).toHaveLength(1);
    expect(await store.snoozeCard(c, Date.now() + 7200_000)).toBe(false);
    expect(await first).toBe(false);
    expect(store.getState().snoozeBusy).toEqual([]);
    expect(await store.snoozeCard(c, Date.now() + 7200_000)).toBe(true);
    expect(snoozeCard).toHaveBeenCalledTimes(2);
  });

  it("opens the event stream and goes live on the first state event", async () => {
    const { store, sources, api, layouts } = setup();
    store.start();
    expect(store.getState().connection).toBe("connecting");
    expect(sources.last().url).toBe(EVENTS_PATH);
    sources.last().emit("state", boardState({ rev: 3 }));
    expect(store.getState().connection).toBe("live");
    expect(store.getState().board?.rev).toBe(3);
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(1);
    expect(api.usageStats).toHaveBeenCalledWith("24h");
    expect(layouts.list).toHaveBeenCalledTimes(1);
    expect(store.getState().flow.data?.enabled).toBe(true);
    expect(store.getState().usage.data?.window).toBe("24h");
    expect(store.getState().layouts.data?.defaultPreset).toBe("stacked-dispatch");
  });

  it("asks for the saved layouts again a few times when reading them fails", async () => {
    const list = vi.fn().mockRejectedValue(new ApiError("http", "unavailable", 503, null));
    const { store, sources } = setup({ layouts: { list } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().layouts.error).not.toBeNull();
    list.mockResolvedValueOnce(boardLayouts());
    await vi.advanceTimersByTimeAsync(LAYOUTS_RETRY_MS);
    expect(store.getState().layouts.data?.defaultPreset).toBe("stacked-dispatch");
    const calls = list.mock.calls.length;
    await vi.advanceTimersByTimeAsync(LAYOUTS_RETRY_MS * 20);
    expect(list).toHaveBeenCalledTimes(calls);
  });

  it("leaves no layouts retry behind after stop when reads overlap", async () => {
    const replies: ((fail: boolean) => void)[] = [];
    const list = vi.fn(
      () =>
        new Promise<ReturnType<typeof boardLayouts>>((resolve, reject) => {
          replies.push((fail) => (fail ? reject(new ApiError("http", "unavailable", 503, null)) : resolve(boardLayouts())));
        }),
    );
    const { store } = setup({ layouts: { list } });
    store.start();
    void store.refreshLayouts();
    expect(list).toHaveBeenCalledTimes(2);
    replies[1]?.(true);
    await vi.advanceTimersByTimeAsync(0);
    replies[0]?.(true);
    await vi.advanceTimersByTimeAsync(0);
    store.stop();
    await vi.advanceTimersByTimeAsync(LAYOUTS_RETRY_MS * 100);
    expect(list).toHaveBeenCalledTimes(2);
  });

  it("stops asking for the saved layouts after a bounded number of failures", async () => {
    const list = vi.fn().mockRejectedValue(new ApiError("http", "unavailable", 503, null));
    const { store, layouts } = setup({ layouts: { list } });
    store.start();
    await vi.advanceTimersByTimeAsync(LAYOUTS_RETRY_MS * 100);
    expect(layouts.list).toHaveBeenCalledTimes(LAYOUTS_RETRIES + 1);
  });

  it("paints the /api/state snapshot and the saved layouts while the stream is silent", async () => {
    const { store, layouts } = setup();
    store.start();
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().board?.rev).toBe(1);
    expect(layouts.list).toHaveBeenCalledTimes(1);
    expect(store.getState().layouts.data?.defaultPreset).toBe("stacked-dispatch");
    expect(store.getState().connection).toBe("connecting");
    expect(isStale(store.getState())).toBe(true);
  });

  it("keeps the stream's snapshot over a slower /api/state reply", async () => {
    let reply: (b: ReturnType<typeof boardState>) => void = () => {};
    const state = vi.fn(() => new Promise<ReturnType<typeof boardState>>((r) => (reply = r)));
    const { store, sources } = setup({ api: { state } });
    store.start();
    sources.last().emit("state", boardState({ rev: 5 }));
    reply(boardState({ rev: 4 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().board?.rev).toBe(5);
  });

  it("notifies subscribers on each change", () => {
    const { store, sources } = setup();
    const listener = vi.fn();
    store.subscribe(listener);
    store.start();
    listener.mockClear();
    sources.last().emit("state", boardState());
    expect(listener).toHaveBeenCalled();
  });

  it("ignores a state event that is not JSON", () => {
    const { store, sources } = setup({ api: { state: vi.fn(() => new Promise<never>(() => {})) } });
    store.start();
    sources.last().emit("state", "{not json");
    expect(store.getState().board).toBeNull();
    expect(store.getState().connection).toBe("connecting");
  });

  it("reloads the flow snapshot when a new revision arrives with flow on", async () => {
    const { store, sources, api } = setup();
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(1);
    sources.last().emit("state", boardState({ rev: 2, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(2);
  });

  it("reads instance labels on connect and when the models revision or session moves", async () => {
    const models = vi.fn(async () => ({ instanceLabels: { "claude-a": "Claude A" } }));
    const { store, sources } = setup({ api: { models } });
    store.start();
    const service = boardState().service;
    sources.last().emit("state", boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(1);
    expect(store.getState().models.data?.instanceLabels).toEqual({ "claude-a": "Claude A" });
    sources.last().emit("state", boardState({ rev: 2 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(1);
    sources.last().emit("state", boardState({ rev: 3, service: { ...service, modelsRev: 1 } }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(2);
    sources.last().emit("state", boardState({ rev: 4, service: { ...service, modelsRev: 1, modelsSession: "s2" } }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(3);
    sources.last().emit("state", boardState({ rev: 5, service: { ...service, modelsRev: 1, modelsSession: "s2", t3: { connected: false, lastError: "gone" } } }));
    await vi.advanceTimersByTimeAsync(0);
    sources.last().emit("state", boardState({ rev: 6, service: { ...service, modelsRev: 1, modelsSession: "s2", t3: { connected: true, lastError: null } } }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(5);
  });

  it("shows a triage reply until the next state event replaces it", async () => {
    const applyTriage = vi.fn(async () => ({ ok: true, applied: 1, triage: { id: "t1", status: "ready", changes: [] }, flow: flowView({ free: 0 }) }));
    const dismissTriage = vi.fn(async () => ({ dismissed: true }));
    const { store, sources, api } = setup({ api: { applyTriage, dismissTriage } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true, flowTriage: { id: "t1", status: "ready", changes: [{ id: "c1" }] } }));
    await vi.advanceTimersByTimeAsync(0);
    const reads = vi.mocked(api.flow).mock.calls.length;
    await store.applyTriage("t1", { changeIds: ["c1"] });
    await vi.advanceTimersByTimeAsync(0);
    expect(activeTriage(store.getState())).toEqual({ id: "t1", status: "ready", changes: [] });
    expect(store.getState().flow.data?.free).toBe(0);
    expect(api.flow).toHaveBeenCalledTimes(reads);
    await store.dismissTriage("t1", { all: true });
    expect(activeTriage(store.getState())).toBeNull();
    sources.last().emit("state", boardState({ rev: 2, flow: true, flowTriage: { id: "t2", status: "running" } }));
    expect(activeTriage(store.getState())).toEqual({ id: "t2", status: "running" });
  });

  it("ignores triage replies that a newer triage has overtaken", async () => {
    const startTriage = vi.fn(async () => ({ id: "t1", status: "running" }));
    const dismissTriage = vi.fn(async () => ({ dismissed: true }));
    const { store, sources } = setup({ api: { startTriage, dismissTriage } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true, flowTriage: { id: "t2", status: "ready", changes: [] } }));
    await store.startTriage();
    expect(activeTriage(store.getState())).toEqual({ id: "t2", status: "ready", changes: [] });
    await store.dismissTriage("t1", { all: true });
    expect(activeTriage(store.getState())).toEqual({ id: "t2", status: "ready", changes: [] });
  });

  it("names an unread board and a flow with no queue configured", async () => {
    const pending: Array<{ ok: (v: FlowView) => void; fail: (e: unknown) => void }> = [];
    const flow = vi.fn(() => new Promise<FlowView>((ok, fail) => pending.push({ ok, fail })));
    const { store, sources } = setup({ api: { flow } });
    const read = () => flowRead(store.getState());
    const answer = async (v: FlowView | Error) => {
      while (pending.length) {
        const p = pending.shift()!;
        if (v instanceof Error) p.fail(v);
        else p.ok(v);
        await vi.advanceTimersByTimeAsync(0);
      }
      return read();
    };
    const down = new ApiError("http", "down", 502, null);
    expect(read().kind).toBe("first");
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: false }));
    await vi.advanceTimersByTimeAsync(0);
    expect(read().kind).toBe("unconfigured");
    await answer(flowView({ enabled: false }));
    expect(read()).toMatchObject({ kind: "unconfigured", live: true });
    sources.last().emit("state", boardState({ rev: 2, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(read()).toMatchObject({ kind: "disabled", refreshing: true });
    expect(await answer(down)).toMatchObject({ kind: "partial", live: false });
  });

  it("tells a first read from a failed one and a refresh from a stale or partial result", async () => {
    const issue = { repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "One", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] };
    const pending: Array<{ ok: (v: FlowView) => void; fail: (e: unknown) => void }> = [];
    const flow = vi.fn(() => new Promise<FlowView>((ok, fail) => pending.push({ ok, fail })));
    const { store, sources } = setup({ api: { flow } });
    const read = () => flowRead(store.getState());
    const answer = async (v: FlowView | Error) => {
      while (pending.length) {
        const p = pending.shift()!;
        if (v instanceof Error) p.fail(v);
        else p.ok(v);
        await vi.advanceTimersByTimeAsync(0);
      }
      return read();
    };
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(read()).toMatchObject({ kind: "first", view: null, refreshing: false, live: false, syncedAt: null });
    expect(await answer(new ApiError("http", "down", 502, null))).toMatchObject({ kind: "failed", view: null, live: false });

    void store.refreshFlow({ force: true });
    expect(await answer(flowView({ queue: [issue], syncedAt: "2026-12-16T10:02:00Z" }))).toMatchObject({
      kind: "ready",
      refreshing: false,
      live: true,
      syncedAt: Date.parse("2026-12-16T10:02:00Z"),
      error: null,
    });

    void store.refreshFlow();
    expect(read()).toMatchObject({ kind: "ready", refreshing: true, live: true });
    const partial = await answer(new ApiError("http", "down", 502, null));
    expect(partial).toMatchObject({ kind: "partial", refreshing: false, live: false });
    expect(partial.view?.queue).toHaveLength(1);

    const next = async (v: FlowView) => {
      void store.refreshFlow();
      return answer(v);
    };
    expect(await next(flowView({ queue: [issue], stale: true }))).toMatchObject({ kind: "stale", live: false, syncedAt: null });
    expect((await next(flowView({ enabled: false }))).kind).toBe("disabled");
    expect((await next(flowView({ queue: [issue], launch: "off" }))).kind).toBe("manual");
    expect((await next(flowView({ runs: [run("r1", "done")] }))).kind).toBe("empty");
    expect((await next(flowView({ runs: [run("r1", "paused")] }))).kind).toBe("ready");
  });

  it("ends a stalled flow read at its deadline even when the API ignores the signal", async () => {
    const flow = vi.fn<BoardApi["flow"]>().mockImplementationOnce(() => new Promise(() => {})).mockResolvedValue(flowView());
    const { store } = setup({ api: { flow } });
    const read = store.refreshFlow();
    const signal = flow.mock.calls[0]?.[0]?.signal;
    expect(signal?.aborted).toBe(false);
    await vi.advanceTimersByTimeAsync(FLOW_TIMEOUT_MS);
    expect(signal?.aborted).toBe(true);
    await read;
    expect(store.getState().flow).toMatchObject({ loading: false, error: { kind: "network" } });
    await store.refreshFlow();
    expect(store.getState().flow).toMatchObject({ loading: false, error: null, data: flowView() });
  });

  it.each(["AbortError", "TimeoutError"])("keeps the last flow on %s and allows retry", async (name) => {
    const flow = vi.fn<BoardApi["flow"]>().mockResolvedValue(flowView({ free: 3 }));
    const { store } = setup({ api: { flow } });
    await store.refreshFlow();
    flow.mockRejectedValueOnce(new DOMException("stopped", name));
    await store.refreshFlow({ force: true });
    expect(store.getState().flow).toMatchObject({ loading: false, data: { free: 3 }, error: { kind: "network" } });
    await store.refreshFlow();
    expect(store.getState().flow.error).toBeNull();
  });

  it("ignores a replaced forced read's error without clearing the replacement or draining its queue", async () => {
    let fail!: (error: Error) => void;
    let finish!: (view: FlowView) => void;
    const flow = vi.fn<BoardApi["flow"]>()
      .mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)))
      .mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)))
      .mockResolvedValue(flowView());
    const { store } = setup({ api: { flow } });
    const first = store.refreshFlow({ force: true });
    await vi.advanceTimersByTimeAsync(FLOW_TIMEOUT_MS - 1);
    const second = store.refreshFlow({ force: true });
    expect(flow).toHaveBeenCalledTimes(2);
    expect(flow.mock.calls[0]?.[0]?.signal?.aborted).toBe(true);
    void store.refreshFlow();
    await first;
    fail(new ApiError("auth", "denied", 401));
    await vi.advanceTimersByTimeAsync(1);
    expect(flow.mock.calls[1]?.[0]?.signal?.aborted).toBe(false);
    expect(store.getState().connection).not.toBe("auth");
    expect(store.getState().flow).toMatchObject({ loading: true, error: null });
    expect(flow).toHaveBeenCalledTimes(2);
    finish(flowView());
    await second;
    await vi.advanceTimersByTimeAsync(0);
    expect(flow).toHaveBeenCalledTimes(3);
    expect(store.getState().flow.loading).toBe(false);
  });

  it("shows the saved run state when the flow re-read fails", async () => {
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const flow = vi.fn(async () => flowView({ runs: [run("r1", "active")] }));
    const { store, sources } = setup({ api: { runAction, flow } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("active");
    flow.mockRejectedValue(new ApiError("http", "down", 503, null));
    await store.runAction("r1", "pause");
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("paused");
  });

  it("keeps a saved run state over a stale flow read", async () => {
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const flow = vi.fn(async () => flowView({ runs: [run("r1", "active")] }));
    const { store, sources } = setup({ api: { runAction, flow } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockResolvedValue(flowView({ runs: [run("r1", "active")], stale: true }));
    await store.runAction("r1", "pause");
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("paused");
    flow.mockResolvedValue(flowView({ runs: [run("r1", "active")] }));
    await store.refreshFlow();
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("active");
  });

  it("ignores a start reply for a triage the stream already showed and cleared", async () => {
    let reply: (v: JsonValue) => void = () => {};
    const startTriage = vi.fn(() => new Promise<JsonValue>((r) => (reply = r)));
    const { store, sources } = setup({ api: { startTriage } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    const started = store.startTriage();
    sources.last().emit("state", boardState({ rev: 2, flow: true, flowTriage: { id: "t2", status: "running" } }));
    sources.last().emit("state", boardState({ rev: 3, flow: true, flowTriage: null }));
    reply({ id: "t2", status: "running" });
    await started;
    expect(activeTriage(store.getState())).toBeNull();
  });

  it("replaces a passive read immediately and drops its late reply", async () => {
    let late!: (view: FlowView) => void;
    const flow = vi.fn<BoardApi["flow"]>()
      .mockImplementationOnce(() => new Promise((resolve) => (late = resolve)))
      .mockResolvedValue(flowView({ free: 5 }));
    const { store } = setup({ api: { flow } });
    const passive = store.refreshFlow();
    void store.refreshFlow();
    const forced = store.refreshFlow({ force: true });
    expect(flow).toHaveBeenCalledTimes(2);
    expect(flow.mock.calls[0]?.[0]?.signal?.aborted).toBe(true);
    expect(flow.mock.calls[1]?.[1]).toBe(true);
    await Promise.all([passive, forced]);
    expect(store.getState().flow.data?.free).toBe(5);
    late(flowView({ free: 1 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow).toMatchObject({ data: { free: 5 }, error: null, loading: false });
    expect(flow).toHaveBeenCalledTimes(2);
    await store.refreshFlow();
    expect(flow.mock.calls[2]?.[1]).toBeFalsy();
  });

  it("keeps a saved run state when an older fresh read lands after the action", async () => {
    let late: (v: FlowView) => void = () => {};
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const flow = vi.fn<BoardApi["flow"]>(async () => flowView({ runs: [run("r1", "active")] }));
    const { store, sources } = setup({ api: { runAction, flow } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockImplementationOnce(() => new Promise<FlowView>((r) => (late = r)));
    const inFlight = store.refreshFlow();
    flow.mockResolvedValue(flowView({ runs: [run("r1", "active")], stale: true }));
    await store.runAction("r1", "pause");
    late(flowView({ runs: [run("r1", "active")] }));
    await inFlight;
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("paused");
  });

  it("ignores a late start reply after reconnecting to the same service", async () => {
    let reply: (v: JsonValue) => void = () => {};
    const startTriage = vi.fn(() => new Promise<JsonValue>((r) => (reply = r)));
    const { store, sources } = setup({ api: { startTriage } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    const started = store.startTriage();
    sources.last().emit("state", boardState({ rev: 2, flow: true, flowTriage: { id: "t2", status: "running" } }));
    sources.last().emit("state", boardState({ rev: 3, flow: true, flowTriage: null }));
    sources.last().fail();
    await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
    sources.last().emit("state", boardState({ rev: 3, flow: true, flowTriage: null }));
    reply({ id: "t2", status: "running" });
    await started;
    expect(activeTriage(store.getState())).toBeNull();
  });

  it("re-reads the flow for a watcher only when flow-relevant state moves", async () => {
    const { store, sources, api } = setup();
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: false }));
    await vi.advanceTimersByTimeAsync(0);
    store.watchFlow();
    await vi.advanceTimersByTimeAsync(0);
    const base = vi.mocked(api.flow).mock.calls.length;
    sources.last().emit("state", boardState({ rev: 2, flow: false }));
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(base);
    sources.last().emit("state", boardState({ rev: 3, flow: false, cards: [card({ id: "c9", ticket: "th-9", kind: "gate" })] }));
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(base + 1);
  });

  it("refreshes a watched run when an exception starts or stops holding its ticket", async () => {
    const { store, sources, api } = setup();
    store.start();
    const emit = async (rev: number, cards: ReturnType<typeof card>[]) => {
      sources.last().emit("state", boardState({ rev, flow: false, cards }));
      await vi.advanceTimersByTimeAsync(0);
    };
    await emit(1, []);
    store.watchFlow();
    await vi.advanceTimersByTimeAsync(0);
    const base = vi.mocked(api.flow).mock.calls.length;
    const ask = exceptionCard("th-4");
    await emit(2, [ask]);
    expect(api.flow).toHaveBeenCalledTimes(base + 1);
    await emit(3, [ask, card({ id: "g4", ticket: "th-4" })]);
    expect(api.flow).toHaveBeenCalledTimes(base + 1);
    await emit(4, [{ ...ask, resolved: "2026-12-01 03:00" }]);
    expect(api.flow).toHaveBeenCalledTimes(base + 2);
  });

  it("runs one timed models retry at a time", async () => {
    let slow: (v: { instanceLabels: Record<string, string> }) => void = () => {};
    const models = vi.fn<BoardApi["models"]>(async () => {
      throw new ApiError("network", "offline");
    });
    const { store, sources } = setup({ api: { models } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(MODELS_RETRY_MS);
    models.mockImplementationOnce(() => new Promise((r) => (slow = r)));
    sources.last().emit("state", boardState({ rev: 2 }));
    const calls = models.mock.calls.length;
    await vi.advanceTimersByTimeAsync(MODELS_RETRY_MS);
    sources.last().emit("state", boardState({ rev: 3 }));
    expect(models).toHaveBeenCalledTimes(calls);
    slow({ instanceLabels: { "claude-a": "Claude A" } });
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().models.data?.instanceLabels).toEqual({ "claude-a": "Claude A" });
  });

  it("polls the flow while a pane watches it with the flow off", async () => {
    const { store, sources, api } = setup();
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: false }));
    await vi.advanceTimersByTimeAsync(0);
    const base = vi.mocked(api.flow).mock.calls.length;
    await pinging(sources.last(), FLOW_POLL_MS);
    expect(api.flow).toHaveBeenCalledTimes(base);
    const unwatch = store.watchFlow();
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(base + 1);
    await pinging(sources.last(), FLOW_POLL_MS);
    expect(api.flow).toHaveBeenCalledTimes(base + 2);
    unwatch();
    await pinging(sources.last(), FLOW_POLL_MS);
    expect(api.flow).toHaveBeenCalledTimes(base + 2);
  });

  it("keeps known instance labels through a capabilities failure and retries a failed read", async () => {
    const models = vi.fn<BoardApi["models"]>(async () => ({ instanceLabels: { "claude-a": "Claude A" } }));
    const { store, sources } = setup({ api: { models } });
    store.start();
    const service = boardState().service;
    sources.last().emit("state", boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(0);
    models.mockResolvedValue({ instanceLabels: {}, capabilitiesError: "T3 is down" });
    sources.last().emit("state", boardState({ rev: 2, service: { ...service, t3: { connected: false, lastError: "gone" } } }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().models.data?.instanceLabels).toEqual({ "claude-a": "Claude A" });
    models.mockRejectedValue(new ApiError("network", "offline"));
    sources.last().emit("state", boardState({ rev: 3 }));
    await vi.advanceTimersByTimeAsync(0);
    const calls = models.mock.calls.length;
    models.mockResolvedValue({ instanceLabels: { "claude-a": "Claude Max" } });
    sources.last().emit("state", boardState({ rev: 4 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(calls);
    await vi.advanceTimersByTimeAsync(MODELS_RETRY_MS);
    sources.last().emit("state", boardState({ rev: 5 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(models).toHaveBeenCalledTimes(calls + 1);
    expect(store.getState().models.data?.instanceLabels).toEqual({ "claude-a": "Claude Max" });
  });

  it("keeps the board's rollups over an edit reply's flow", async () => {
    const flow = vi.fn(async () => flowView({ enabled: true, initiatives: [] }));
    const editEdge = vi.fn(async () => ({ ok: true, flow: flowView({ enabled: true, free: 7 }) }));
    const { store, sources } = setup({ api: { flow, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    const reads = flow.mock.calls.length;
    flow.mockImplementation(() => new Promise(() => {}));
    await store.editEdge({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" });
    expect(store.getState().flow.data).toMatchObject({ free: 7, initiatives: [] });
    expect(store.getState().flowEdits).toBe(1);
    expect(flow).toHaveBeenCalledTimes(reads);
  });

  it("re-reads the flow and releases the graph when an edit reply has no flow", async () => {
    const flow = vi.fn(async () => flowView({ enabled: true }));
    const editEdge = vi.fn(async () => ({ ok: true, flow: null }));
    const { store, sources } = setup({ api: { flow, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    const reads = flow.mock.calls.length;
    flow.mockImplementation(async () => flowView({ enabled: true, free: 5 }));
    await store.editEdge({ action: "remove", from: "acme/widgets#2", to: "acme/widgets#1", kind: "parent" });
    await vi.advanceTimersByTimeAsync(0);
    expect(flow).toHaveBeenCalledTimes(reads + 1);
    expect(store.getState().flow.data?.free).toBe(5);
    expect(store.getState().flowEdits).toBe(1);
  });

  it("shows the flow a triage apply returns before the re-read lands", async () => {
    const flow = vi.fn(async () => flowView({ enabled: true }));
    const applyTriage = vi.fn(async () => ({ ok: true, flow: flowView({ enabled: true, free: 9 }) }));
    const { store, sources } = setup({ api: { flow, applyTriage } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockImplementation(() => new Promise(() => {}));
    await store.applyTriage("t1", { changeIds: ["c1"] });
    expect(store.getState().flow.data?.free).toBe(9);
  });

  it("waits for a fresh read before releasing the graph after an edit with no flow", async () => {
    const flow = vi.fn(async () => flowView({ enabled: true }));
    const editEdge = vi.fn(async () => ({ ok: true, flow: null }));
    const { store, sources } = setup({ api: { flow, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockImplementation(async () => flowView({ enabled: true, free: 4, stale: true }));
    await store.editEdge({ action: "remove", from: "acme/widgets#2", to: "acme/widgets#1", kind: "parent" });
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flowEdits).toBe(0);
    flow.mockImplementation(async () => flowView({ enabled: true, free: 5 }));
    await store.refreshFlow();
    expect(store.getState().flowEdits).toBe(1);
  });

  it("refuses a graph edit while a triage apply is saving", async () => {
    let finish: (v: { ok: boolean; flow: ReturnType<typeof flowView> }) => void = () => {};
    const applyTriage = vi.fn(() => new Promise<{ ok: boolean; flow: ReturnType<typeof flowView> }>((res) => (finish = res)));
    const editEdge = vi.fn(async () => ({ ok: true, flow: flowView({ enabled: true, free: 3 }) }));
    const { store, sources } = setup({ api: { applyTriage, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    const applying = store.applyTriage("t1", { changeIds: ["c1"] });
    expect(await store.editEdge({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" })).toBeNull();
    await expect(store.applyTriage("t1", { changeIds: ["c2"] })).rejects.toThrow("Another graph change is still saving.");
    finish({ ok: true, flow: flowView({ enabled: true, free: 8 }) });
    await applying;
    expect(editEdge).not.toHaveBeenCalled();
    expect(applyTriage).toHaveBeenCalledTimes(1);
    expect(store.getState().flow.data?.free).toBe(8);
  });

  it("aborts a stalled read for a write and keeps a forced retry through reconciliation", async () => {
    const flow = vi.fn<BoardApi["flow"]>().mockImplementation(() => new Promise(() => {}));
    const editEdge = vi.fn(async () => ({ ok: true, flow: null }));
    const { store } = setup({ api: { flow, editEdge } });
    const early = store.refreshFlow();
    const saving = store.editEdge({ action: "remove", from: "acme/widgets#2", to: "acme/widgets#1", kind: "parent" });
    void store.refreshFlow({ force: true });
    void store.refreshFlow();
    expect(flow.mock.calls[0]?.[0]?.signal?.aborted).toBe(true);
    expect(flow).toHaveBeenCalledTimes(1);
    await Promise.all([early, saving]);
    expect(flow).toHaveBeenCalledTimes(2);
    expect(flow.mock.calls[1]?.[1]).toBe(true);
    await vi.advanceTimersByTimeAsync(FLOW_TIMEOUT_MS);
    expect(store.getState()).toMatchObject({ flowBusy: false, flowEdits: 0, flow: { loading: false, error: { kind: "network" } } });
    flow.mockResolvedValueOnce(flowView());
    await store.refreshFlow();
    expect(store.getState().flowEdits).toBe(1);
  });

  it("releases the graph only on a read started after an edit with no flow", async () => {
    let first: (v: ReturnType<typeof flowView>) => void = () => {};
    const flow = vi.fn(async () => flowView({ enabled: true }));
    const editEdge = vi.fn(async () => ({ ok: true, flow: null }));
    const { store, sources } = setup({ api: { flow, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockImplementationOnce(() => new Promise((res) => (first = res)));
    const early = store.refreshFlow();
    flow.mockImplementation(async () => flowView({ enabled: true, free: 5 }));
    await store.editEdge({ action: "remove", from: "acme/widgets#2", to: "acme/widgets#1", kind: "parent" });
    first(flowView({ enabled: true, free: 1 }));
    await early;
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.data?.free).toBe(5);
    expect(store.getState().flowEdits).toBe(1);
  });

  it("keeps a confirmed run state over an older triage reply", async () => {
    const active = { id: "r1", state: "active" } as const;
    let finish: (v: { ok: boolean; flow: ReturnType<typeof flowView> }) => void = () => {};
    const applyTriage = vi.fn(() => new Promise<{ ok: boolean; flow: ReturnType<typeof flowView> }>((res) => (finish = res)));
    const flow = vi.fn(async () => flowView({ enabled: true, runs: [active] as never }));
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const { store, sources } = setup({ api: { flow, applyTriage, runAction } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    const applying = store.applyTriage("t1", { changeIds: ["c1"] });
    flow.mockImplementation(async () => flowView({ enabled: true, runs: [{ ...active, state: "paused" }] as never }));
    await store.runAction("r1", "pause");
    await vi.advanceTimersByTimeAsync(0);
    finish({ ok: true, flow: flowView({ enabled: true, runs: [active] as never }) });
    await applying;
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("paused");
  });

  it("keeps a run state saved while a triage apply was in flight", async () => {
    const run = { id: "r1", state: "active" } as const;
    let finish: (v: { ok: boolean; flow: ReturnType<typeof flowView> }) => void = () => {};
    const applyTriage = vi.fn(() => new Promise<{ ok: boolean; flow: ReturnType<typeof flowView> }>((res) => (finish = res)));
    const flow = vi.fn(async () => flowView({ enabled: true, runs: [run] as never }));
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const { store, sources } = setup({ api: { flow, applyTriage, runAction } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    const applying = store.applyTriage("t1", { changeIds: ["c1"] });
    flow.mockImplementation(() => new Promise(() => {}));
    await store.runAction("r1", "pause");
    finish({ ok: true, flow: flowView({ enabled: true, runs: [run] as never }) });
    await applying;
    expect(store.getState().flow.data?.runs?.[0]?.state).toBe("paused");
  });

  it("keeps a saved run state when a write discards the read in flight", async () => {
    const active = { id: "r1", state: "active" } as const;
    let late: (v: ReturnType<typeof flowView>) => void = () => {};
    const flow = vi.fn(async () => flowView({ enabled: true, runs: [active] as never }));
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const editEdge = vi.fn(async () => ({ ok: true, flow: flowView({ enabled: true, runs: [active, { id: "r2", state: "active" }] as never }) }));
    const { store, sources } = setup({ api: { flow, runAction, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockImplementationOnce(() => new Promise((res) => (late = res)));
    await store.runAction("r1", "pause");
    const editing = store.editEdge({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" });
    late(flowView({ enabled: true, runs: [active] as never }));
    await editing;
    expect(store.getState().flow.data?.runs?.map((r) => [r.id, r.state])).toEqual([
      ["r1", "paused"],
      ["r2", "active"],
    ]);
  });

  it("stays loading after a write until the read it queued lands", async () => {
    let late: (v: ReturnType<typeof flowView>) => void = () => {};
    let next: (v: ReturnType<typeof flowView>) => void = () => {};
    const flow = vi.fn(async () => flowView({ enabled: true }));
    const editEdge = vi.fn(async () => ({ ok: true, flow: flowView({ enabled: true }) }));
    const { store, sources } = setup({ api: { flow, editEdge } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    flow.mockImplementationOnce(() => new Promise((res) => (late = res)));
    flow.mockImplementationOnce(() => new Promise((res) => (next = res)));
    void store.refreshFlow();
    await store.editEdge({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" });
    expect(store.getState().flow.loading).toBe(true);
    late(flowView({ enabled: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.loading).toBe(true);
    next(flowView({ enabled: true, runs: [{ id: "r9", state: "active" }] as never }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().flow.loading).toBe(false);
    expect(store.getState().flow.data?.runs?.map((r) => r.id)).toEqual(["r9"]);
  });

  it("re-reads the flow after a run action", async () => {
    const runAction = vi.fn(async () => ({ run: { id: "r1", state: "paused" } }));
    const { store, sources, api } = setup({ api: { runAction } });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    const reads = vi.mocked(api.flow).mock.calls.length;
    await store.runAction("r1", "pause");
    await vi.advanceTimersByTimeAsync(0);
    expect(runAction).toHaveBeenCalledWith("r1", "pause");
    expect(api.flow).toHaveBeenCalledTimes(reads + 1);
  });

  it("polls the flow snapshot every minute while live, visible and flow is on", async () => {
    let shown = true;
    const sources = fakeEventSources();
    const api = fakeApi();
    const store = createBoardStore({ api, layouts: fakeLayouts(), eventSource: sources.factory, loopback: true, visible: () => shown });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(1);
    await pinging(sources.last(), FLOW_POLL_MS);
    expect(api.flow).toHaveBeenCalledTimes(2);
    shown = false;
    await pinging(sources.last(), FLOW_POLL_MS);
    expect(api.flow).toHaveBeenCalledTimes(2);
    shown = true;
    sources.last().emit("state", boardState({ rev: 1, flow: false }));
    await pinging(sources.last(), FLOW_POLL_MS);
    expect(api.flow).toHaveBeenCalledTimes(2);
    store.stop();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(FLOW_POLL_MS * 2);
    expect(api.flow).toHaveBeenCalledTimes(2);
  });

  it("skips a poll tick while a flow read is still in flight", async () => {
    let shown = true;
    let release: (() => void) | null = null;
    const flow = vi.fn(() => new Promise<ReturnType<typeof flowView>>((resolve) => (release = () => resolve(flowView()))));
    const sources = fakeEventSources();
    const store = createBoardStore({ api: fakeApi({ flow }), layouts: fakeLayouts(), eventSource: sources.factory, loopback: true, visible: () => shown });
    store.start();
    sources.last().emit("state", boardState({ rev: 1, flow: true }));
    await vi.advanceTimersByTimeAsync(FLOW_POLL_MS);
    expect(flow).toHaveBeenCalledTimes(1);
    shown = false;
    release!();
    await vi.advanceTimersByTimeAsync(0);
    expect(flow).toHaveBeenCalledTimes(1);
    store.stop();
  });

  it("goes offline, keeps the last board as stale, and reconnects with backoff", async () => {
    const { store, sources } = setup();
    store.start();
    sources.last().emit("state", boardState({ rev: 1 }));
    expect(isStale(store.getState())).toBe(false);

    sources.last().fail();
    expect(sources.last().closed).toBe(true);
    expect(store.getState().connection).toBe("offline");
    expect(store.getState().board?.rev).toBe(1);
    expect(isStale(store.getState())).toBe(true);
    expect(store.getState().offlineSince).not.toBeNull();

    await vi.advanceTimersByTimeAsync(BACKOFF_START_MS - 1);
    expect(sources.opened).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(sources.opened).toHaveLength(2);

    sources.last().fail();
    await vi.advanceTimersByTimeAsync(BACKOFF_START_MS * 2 - 1);
    expect(sources.opened).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(sources.opened).toHaveLength(3);

    sources.last().emit("state", boardState({ rev: 2 }));
    expect(store.getState().connection).toBe("live");
    expect(store.getState().offlineSince).toBeNull();
    expect(isStale(store.getState())).toBe(false);

    sources.last().fail();
    await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
    expect(sources.opened).toHaveLength(4);
  });

  it("caps the reconnect backoff", async () => {
    const { store, sources } = setup();
    store.start();
    for (let i = 0; i < 10; i++) {
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
    }
    const before = sources.opened.length;
    sources.last().fail();
    await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS - 1);
    expect(sources.opened).toHaveLength(before);
    await vi.advanceTimersByTimeAsync(1);
    expect(sources.opened).toHaveLength(before + 1);
  });

  it("refreshes every snapshot after a reconnect", async () => {
    const { store, sources, api } = setup();
    store.start();
    sources.last().emit("state", boardState());
    await vi.advanceTimersByTimeAsync(0);
    sources.last().fail();
    await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
    sources.last().emit("state", boardState());
    await vi.advanceTimersByTimeAsync(0);
    expect(api.flow).toHaveBeenCalledTimes(2);
    expect(api.usageStats).toHaveBeenCalledTimes(2);
  });

  it("marks the board stale when the flow snapshot is a stale read", async () => {
    const { store, sources } = setup({ api: { flow: vi.fn(async () => flowView({ stale: true })) } });
    store.start();
    sources.last().emit("state", boardState({ flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().connection).toBe("live");
    expect(isStale(store.getState())).toBe(true);
  });

  it("probes /api/state on a remote error before reconnecting", async () => {
    const { store, sources, api } = setup({ loopback: false });
    store.start();
    sources.last().emit("state", boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(0);
    vi.mocked(api.state).mockClear();
    sources.last().fail();
    await vi.advanceTimersByTimeAsync(0);
    expect(api.state).toHaveBeenCalledTimes(1);
    expect(vi.mocked(api.state).mock.calls[0]?.[0]?.signal).toBeInstanceOf(AbortSignal);
    await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
    expect(sources.opened).toHaveLength(2);
  });

  it("drops a remote probe that a newer stream replaced", async () => {
    const replies: ((b: ReturnType<typeof boardState>) => void)[] = [];
    const state = vi.fn(() => new Promise<ReturnType<typeof boardState>>((r) => replies.push(r)));
    const { store, sources } = setup({ loopback: false, api: { state } });
    store.start();
    sources.last().emit("state", boardState({ rev: 2 }));
    sources.last().fail();
    store.reconnect();
    const replacement = sources.last();
    replacement.emit("state", boardState({ rev: 3 }));
    replacement.fail();
    replies[1]?.(boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().board?.rev).toBe(3);
    expect(store.getState().retryAt).toBeNull();
    replies[2]?.(boardState({ rev: 3 }));
    await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
    expect(sources.opened).toHaveLength(3);
    sources.last().emit("state", boardState({ rev: 4 }));
    replies[1]?.(boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
    expect(sources.opened).toHaveLength(3);
    expect(sources.last().closed).toBe(false);
  });

  it("drops a remote probe when a subscriber reconnects as the board goes offline", async () => {
    const replies: ((b: ReturnType<typeof boardState>) => void)[] = [];
    const state = vi.fn(() => new Promise<ReturnType<typeof boardState>>((r) => replies.push(r)));
    const { store, sources } = setup({ loopback: false, api: { state } });
    store.start();
    sources.last().emit("state", boardState({ rev: 2 }));
    store.subscribe(() => {
      if (store.getState().connection === "offline") store.reconnect();
    });
    sources.last().fail();
    expect(sources.opened).toHaveLength(2);
    sources.last().emit("state", boardState({ rev: 3 }));
    for (const reply of replies) reply(boardState({ rev: 1 }));
    await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
    expect(store.getState().board?.rev).toBe(3);
    expect(sources.opened).toHaveLength(2);
    expect(sources.last().closed).toBe(false);
  });

  it("schedules no loopback retry when a subscriber reconnects as the board goes offline", async () => {
    const { store, sources } = setup();
    store.start();
    sources.last().emit("state", boardState({ rev: 2 }));
    store.subscribe(() => {
      if (store.getState().connection === "offline") store.reconnect();
    });
    sources.last().fail();
    sources.last().emit("state", boardState({ rev: 3 }));
    await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
    expect(sources.opened).toHaveLength(2);
    expect(sources.last().closed).toBe(false);
  });

  it("ignores a startup /api/state refusal once the stream has delivered", async () => {
    let refuse: (e: unknown) => void = () => {};
    let signal: AbortSignal | undefined;
    const state = vi.fn((opts?: { signal?: AbortSignal }) => {
      signal = opts?.signal;
      return new Promise<never>((_, reject) => (refuse = reject));
    });
    const { store, sources } = setup({ loopback: false, api: { state } });
    store.start();
    sources.last().emit("state", boardState({ rev: 7 }));
    refuse(new ApiError("auth", "pair this device", 401));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().connection).toBe("live");
    expect(sources.last().closed).toBe(false);
    expect(signal?.aborted).toBe(true);
  });

  it("stops reconnecting and shows the sign-in when a remote probe is refused", async () => {
    const refusal = new ApiError("auth", "pair this device", 401, { auth: { kind: "pairing" } });
    const { store, sources } = setup({ loopback: false, api: { state: vi.fn(async () => Promise.reject(refusal)) } });
    store.start();
    sources.last().fail();
    await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS * 2);
    expect(store.getState().connection).toBe("auth");
    expect(store.getState().auth).toBe(refusal);
    expect(sources.opened).toHaveLength(1);
  });

  it("marks the board stale when a flow refresh fails while flow is on", async () => {
    let fail = false;
    const flow = vi.fn(async () => {
      if (fail) throw new ApiError("http", "GitHub is down", 502);
      return flowView();
    });
    const { store, sources } = setup({ api: { flow } });
    store.start();
    sources.last().emit("state", boardState({ flow: true }));
    await vi.advanceTimersByTimeAsync(0);
    expect(isStale(store.getState())).toBe(false);
    fail = true;
    await store.refreshFlow();
    expect(isStale(store.getState())).toBe(true);
    sources.last().emit("state", boardState({ rev: 2, flow: false }));
    expect(isStale(store.getState())).toBe(false);
  });

  it("ignores a read from before stop() that is refused after start()", async () => {
    let refuse: (e: unknown) => void = () => {};
    let held = true;
    const flow = vi.fn(() => (held ? new Promise<never>((_, reject) => (refuse = reject)) : Promise.resolve(flowView())));
    const { store, sources } = setup({ api: { flow } });
    store.start();
    sources.last().emit("state", boardState());
    store.stop();
    expect(store.getState().flow.loading).toBe(false);
    held = false;
    store.start();
    sources.last().emit("state", boardState({ rev: 2 }));
    refuse(new ApiError("auth", "signed out", 401));
    await vi.advanceTimersByTimeAsync(0);
    expect(store.getState().connection).toBe("live");
    expect(sources.last().closed).toBe(false);
  });

  describe("a stream that goes silent", () => {
    it("goes offline with the last board and its data time once the stream says nothing", async () => {
      const { store, sources } = setup();
      store.start();
      sources.last().emit("state", boardState({ rev: 4 }));
      const boardAt = store.getState().boardAt;
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS - 1);
      expect(store.getState().connection).toBe("live");
      await vi.advanceTimersByTimeAsync(1);
      expect(store.getState().connection).toBe("offline");
      expect(sources.last().closed).toBe(true);
      expect(store.getState().board?.rev).toBe(4);
      expect(store.getState().boardAt).toBe(boardAt);
      expect(isStale(store.getState())).toBe(true);
      await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
      expect(sources.opened).toHaveLength(2);
      sources.last().emit("state", boardState({ rev: 5 }));
      expect(store.getState().connection).toBe("live");
    });

    it("stays live while the server keeps pinging", async () => {
      const { store, sources } = setup();
      store.start();
      sources.last().emit("state", boardState({ rev: 1 }));
      await pinging(sources.last(), STREAM_SILENCE_MS * 4);
      expect(store.getState().connection).toBe("live");
      expect(sources.opened).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      expect(store.getState().connection).toBe("offline");
    });

    it("shows offline, not connecting, when the first stream never speaks", async () => {
      const state = vi.fn(() => new Promise<never>(() => {}));
      const { store, sources } = setup({ api: { state } });
      store.start();
      expect(store.getState().connection).toBe("connecting");
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      expect(store.getState().connection).toBe("offline");
      expect(store.getState().board).toBeNull();
      expect(sources.last().closed).toBe(true);
    });

    it("keeps the startup snapshot as offline data when the first stream never speaks", async () => {
      const { store, sources } = setup();
      store.start();
      await vi.advanceTimersByTimeAsync(0);
      const boardAt = store.getState().boardAt;
      expect(boardAt).not.toBeNull();
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      expect(store.getState().connection).toBe("offline");
      expect(store.getState().board?.rev).toBe(1);
      expect(store.getState().boardAt).toBe(boardAt);
      expect(sources.opened[0]?.closed).toBe(true);
    });

    it("reconnects at once when asked, unless the stream spoke within the threshold", async () => {
      const { store, sources } = setup();
      store.start();
      sources.last().emit("state", boardState({ rev: 1 }));
      store.reconnect();
      expect(sources.opened).toHaveLength(1);
      vi.setSystemTime(Date.now() + STREAM_SILENCE_MS);
      store.reconnect();
      expect(sources.opened).toHaveLength(2);
      expect(sources.opened[0]?.closed).toBe(true);
      expect(store.getState().connection).toBe("offline");
      sources.last().emit("state", boardState({ rev: 2 }));
      expect(store.getState().connection).toBe("live");
    });

    it("resets the backoff when asked to reconnect", async () => {
      const { store, sources } = setup();
      store.start();
      for (let i = 0; i < 6; i++) {
        sources.last().fail();
        await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
      }
      sources.last().fail();
      expect(store.getState().retryAt).toBe(Date.now() + BACKOFF_MAX_MS);
      const before = sources.opened.length;
      store.reconnect();
      expect(sources.opened).toHaveLength(before + 1);
      expect(store.getState().retryAt).toBeNull();
      sources.last().fail();
      expect(store.getState().retryAt).toBe(Date.now() + BACKOFF_START_MS);
    });

    it("clears the retry time once a retry starts", async () => {
      const { store, sources } = setup();
      store.start();
      sources.last().emit("state", boardState({ rev: 1 }));
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      expect(store.getState().retryAt).not.toBeNull();
      await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
      expect(sources.opened).toHaveLength(2);
      expect(store.getState().retryAt).toBeNull();
      store.reconnect();
      expect(sources.opened).toHaveLength(3);
      expect(store.getState().retryAt).toBeNull();
    });

    it("ignores a startup refusal that lands after a newer stream opened", async () => {
      let refuse: (e: unknown) => void = () => {};
      const state = vi.fn(() => new Promise<never>((_, reject) => (refuse = reject)));
      const { store, sources } = setup({ loopback: false, api: { state } });
      store.start();
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      store.reconnect();
      const replacement = sources.last();
      refuse(new ApiError("auth", "pair this device", 401, { auth: { kind: "pairing" } }));
      await vi.advanceTimersByTimeAsync(0);
      expect(store.getState().connection).toBe("offline");
      expect(replacement.closed).toBe(false);
      replacement.emit("state", boardState({ rev: 2 }));
      expect(store.getState().connection).toBe("live");
    });

    it("goes offline at once when the network drops", async () => {
      const { store, sources } = setup();
      store.start();
      sources.last().emit("state", boardState({ rev: 1 }));
      store.networkLost();
      expect(store.getState().connection).toBe("offline");
      expect(sources.last().closed).toBe(true);
      store.reconnect();
      expect(sources.opened).toHaveLength(2);
      sources.last().emit("state", boardState({ rev: 2 }));
      expect(store.getState().connection).toBe("live");
    });

    it("drops a remote probe from a silent stream once a newer stream connects", async () => {
      const replies: ((b: ReturnType<typeof boardState>) => void)[] = [];
      const state = vi.fn(() => new Promise<ReturnType<typeof boardState>>((r) => replies.push(r)));
      const { store, sources } = setup({ loopback: false, api: { state } });
      store.start();
      sources.last().emit("state", boardState({ rev: 2 }));
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      expect(store.getState().connection).toBe("offline");
      expect(state).toHaveBeenCalledTimes(2);
      store.reconnect();
      sources.last().emit("state", boardState({ rev: 3 }));
      replies[1]?.(boardState({ rev: 9 }));
      await vi.advanceTimersByTimeAsync(BACKOFF_MAX_MS);
      expect(store.getState().board?.rev).toBe(3);
      expect(store.getState().retryAt).toBeNull();
      expect(sources.opened).toHaveLength(2);
    });

    it("keeps the data time when a snapshot is older than the one shown", async () => {
      const { store, sources } = setup();
      store.start();
      sources.last().emit("state", boardState({ rev: 5 }));
      const boardAt = store.getState().boardAt;
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(BACKOFF_START_MS);
      sources.last().emit("state", boardState({ rev: 4 }));
      expect(store.getState().connection).toBe("live");
      expect(store.getState().board?.rev).toBe(5);
      expect(store.getState().boardAt).toBe(boardAt);
      sources.last().emit("state", boardState({ rev: 3, service: { ...boardState().service, modelsSession: "restarted" } }));
      expect(store.getState().board?.rev).toBe(3);
      expect(store.getState().boardAt).toBe(Date.now());
    });

    it("keeps the data time when a remote probe returns an older snapshot", async () => {
      const state = vi.fn(async () => boardState({ rev: 1 }));
      const { store, sources } = setup({ loopback: false, api: { state } });
      store.start();
      sources.last().emit("state", boardState({ rev: 6 }));
      const boardAt = store.getState().boardAt;
      await vi.advanceTimersByTimeAsync(STREAM_SILENCE_MS);
      expect(store.getState().connection).toBe("offline");
      expect(store.getState().board?.rev).toBe(6);
      expect(store.getState().boardAt).toBe(boardAt);
    });
  });

  it("keeps a snapshot error beside the last good data", async () => {
    let fail = false;
    const flow = vi.fn(async () => {
      if (fail) throw new ApiError("http", "GitHub is down", 502);
      return flowView({ free: 2 });
    });
    const { store, sources } = setup({ api: { flow } });
    store.start();
    sources.last().emit("state", boardState());
    await vi.advanceTimersByTimeAsync(0);
    fail = true;
    await store.refreshFlow();
    expect(store.getState().flow.data?.free).toBe(2);
    expect(store.getState().flow.error?.message).toBe("GitHub is down");
  });

  it("keeps only the newest of overlapping usage reads", async () => {
    const resolvers: ((v: ReturnType<typeof usageStats>) => void)[] = [];
    const usage = vi.fn(() => new Promise<ReturnType<typeof usageStats>>((r) => resolvers.push(r)));
    const { store } = setup({ api: { usageStats: usage } });
    const first = store.refreshUsage("1h");
    const second = store.refreshUsage("7d");
    resolvers[1]?.(usageStats({ window: "7d" }));
    resolvers[0]?.(usageStats({ window: "1h" }));
    await Promise.all([first, second]);
    expect(store.getState().usage.data?.window).toBe("7d");
    expect(store.getState().usageWindow).toBe("7d");
  });

  describe("card replies", () => {
    async function live(api: Partial<BoardApi> = {}) {
      const s = setup({ api });
      const c = card();
      s.store.start();
      s.sources.last().emit("state", boardState({ cards: [c], service: { ...boardState().service, undoSecs: 5 } }));
      await vi.advanceTimersByTimeAsync(0);
      return { ...s, c };
    }

    it("sends an answer after the undo window", async () => {
      const { store, api, c } = await live();
      const done = store.answerCard(c, "merge");
      expect(store.getState().pending.map((p) => p.key)).toEqual([cardKey(c)]);
      await vi.advanceTimersByTimeAsync(5000);
      await expect(done).resolves.toMatchObject({ status: "sent" });
      expect(api.answerCard).toHaveBeenCalledWith(c, { text: "merge" });
      expect(store.getState().pending).toEqual([]);
    });

    it("sends a question to the discuss route and keeps no sent state on the open card", async () => {
      const { store, api, c } = await live();
      store.setDraft(cardKey(c), "Why hold?", "", "discuss");
      expect(store.draftMode(cardKey(c))).toBe("discuss");
      void store.discussCard(c, "Why hold?");
      expect(store.getState().sends).toMatchObject([{ id: c.id, kind: "discuss", text: "Why hold?", phase: "waiting" }]);
      expect(store.getState().pending[0]?.label).toBe("Asking widgets#12 \u201cWhy hold?\u201d");
      await vi.advanceTimersByTimeAsync(5000);
      expect(api.discussCard).toHaveBeenCalledWith(c, { text: "Why hold?" });
      expect(api.answerCard).not.toHaveBeenCalled();
      expect(store.getState().sends).toEqual([]);
      expect(store.draft(cardKey(c))).toBe("");
      expect(store.getState().notices).toMatchObject([{ tone: "done", text: "widgets#12 asked: Why hold?" }]);
      expect(store.draftMode(cardKey(c))).toBe("reply");
    });

    it("keeps no sent state when the service reads a typed reply as a question", async () => {
      const { store } = await live({ answerCard: vi.fn(async () => ({ ok: true, asked: true })) });
      void store.answerCard(store.getState().board!.cards[0]!, "Why hold?");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().sends).toEqual([]);
      expect(store.getState().notices[0]?.text).toMatch(/^widgets#12 stays open: your reply reads as a question/);
    });

    it("keeps the card's actions when a fix click is accepted while its thread prepares", async () => {
      const { store } = await live({ answerCard: vi.fn(async () => ({ card: "c1", launched: true, preparing: true })) });
      void store.answerCard(store.getState().board!.cards[0]!, "Rebase & resolve");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().sends).toEqual([]);
      expect(store.getState().notices[0]?.text).toBe("widgets#12 stays open: its fix thread is still preparing, and inspan links it once ready.");
    });

    it("names a comment the ticket got as a comment, not a question", async () => {
      const { store } = await live({ answerCard: vi.fn(async () => ({ ok: true, asked: true, comment: true })) });
      void store.answerCard(store.getState().board!.cards[0]!, "the canary looked fine to me");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices[0]?.text).toBe("widgets#12 stays open: your reply went to the ticket as a comment, not an answer yet.");
    });

    it("says a comment is queued when the ticket has not taken it yet", async () => {
      const { store } = await live({ answerCard: vi.fn(async () => ({ ok: true, asked: true, comment: true, delivery: "queued" })) });
      void store.answerCard(store.getState().board!.cards[0]!, "the canary looked fine to me");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices[0]?.text).toBe("widgets#12 stays open: your reply is queued for the ticket as a comment, not an answer yet.");
    });

    it.each([
      ["changed", "the canary thing now"],
      ["erased", ""],
    ])("takes the prompt's notice down once the user %s the draft", async (_, edit) => {
      const clarify = { card: "c1", clarify: { kind: "unclear", prompt: "inspan could not tell.", suggest: null, discuss: true, check: "k1" } };
      const { store } = await live({ answerCard: vi.fn(async () => clarify) });
      const card = store.getState().board!.cards[0]!;
      store.setDraft(cardKey(card), "the canary thing");
      await Promise.all([store.answerCard(card, "the canary thing"), vi.advanceTimersByTimeAsync(5000)]);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 stays open: inspan could not tell."]);
      store.setDraft(cardKey(card), edit);
      expect(store.getState().clarify).toEqual([]);
      expect(store.getState().notices).toEqual([]);
    });

    it("replaces a card's earlier prompt notice when a resend brings a new prompt", async () => {
      const prompt = (text: string) => ({ card: "c1", clarify: { kind: "unclear", prompt: text, suggest: null, discuss: true, check: "k1" } });
      const answerCard = vi.fn().mockResolvedValueOnce(prompt("first.")).mockResolvedValueOnce(prompt("second."));
      const { store } = await live({ answerCard });
      const card = store.getState().board!.cards[0]!;
      store.setDraft(cardKey(card), "the canary thing");
      await Promise.all([store.answerCard(card, "the canary thing"), vi.advanceTimersByTimeAsync(5000)]);
      await Promise.all([store.answerCard(card, "the canary thing"), vi.advanceTimersByTimeAsync(5000)]);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 stays open: second."]);
      store.setDraft(cardKey(card), "");
      expect(store.getState().notices).toEqual([]);
    });

    it.each([
      ["changed", "the canary thing now"],
      ["erased", ""],
    ])("never announces a prompt for words the user %s while the check ran", async (_, edit) => {
      let answer: (v: unknown) => void = () => {};
      const clarify = { card: "c1", clarify: { kind: "unclear", prompt: "inspan could not tell.", suggest: null, discuss: true, check: "k1" } };
      const { store } = await live({ answerCard: vi.fn(() => new Promise((r) => (answer = r))) });
      const card = store.getState().board!.cards[0]!;
      store.setDraft(cardKey(card), "the canary thing");
      const sent = store.answerCard(card, "the canary thing");
      await vi.advanceTimersByTimeAsync(5000);
      store.setDraft(cardKey(card), edit);
      answer(clarify);
      await sent;
      expect(store.getState().clarify).toEqual([]);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 stays open: nothing was answered."]);
    });

    it("tracks a reply from waiting to sent until the card resolves", async () => {
      const { store, sources, c } = await live();
      void store.answerCard(c, "merge");
      expect(store.getState().sends).toMatchObject([{ id: c.id, kind: "answer", text: "merge", phase: "waiting", ms: 5000 }]);
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().sends).toMatchObject([{ id: c.id, phase: "sent" }]);
      sources.last().emit("state", boardState({ rev: 2, cards: [] }));
      expect(store.getState().sends).toEqual([]);
    });

    it("keeps a failed send's error until the next try", async () => {
      const { store, c } = await live({ dismissCard: vi.fn(async () => Promise.reject(new ApiError("http", "gone", 409))) });
      void store.dismissCard(c);
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().sends).toMatchObject([{ id: c.id, phase: "failed", error: "gone" }]);
      void store.answerCard(c, "merge");
      expect(store.getState().sends).toMatchObject([{ id: c.id, phase: "waiting", error: null }]);
    });

    it("keeps every refused reply's exact text until it is dismissed", async () => {
      const refused = vi.fn(async () => Promise.reject(new ApiError("http", "closed.", 409)));
      const { store, sources } = await live({ answerCard: refused });
      const cards = Array.from({ length: 5 }, (_, i) => card({ id: `c${i}`, token: `t${i}` }));
      sources.last().emit("state", boardState({ rev: 2, cards }));
      for (const c of cards) void store.answerCard(c, `Deploy v1..v2... #${c.id}`);
      await vi.advanceTimersByTimeAsync(5000);
      const ok = card({ id: "c9", token: "t9" });
      sources.last().emit("state", boardState({ rev: 3, cards: [ok] }));
      vi.mocked(refused).mockImplementation(async () => ({ ok: true }));
      void store.answerCard(ok, "merge");
      await vi.advanceTimersByTimeAsync(5000);
      const fails = store.getState().notices.filter((n) => n.tone === "fail");
      expect(fails).toHaveLength(5);
      expect(fails.map((n) => n.text)).toContain("c0: closed. Your reply was \u201cDeploy v1..v2... #c0\u201d.");
      expect(store.getState().notices.filter((n) => n.tone === "done").map((n) => n.text)).toEqual(["widgets#12 answered: merge"]);
      store.dismissNotice(fails[0]!.id);
      expect(store.getState().notices.filter((n) => n.tone === "fail")).toHaveLength(4);
    });

    it("stacks done notices newest first and keeps the newest three", async () => {
      const { store, sources } = await live();
      const cards = Array.from({ length: 4 }, (_, i) => card({ id: `c${i}`, token: `t${i}` }));
      sources.last().emit("state", boardState({ rev: 2, cards }));
      for (const [i, c] of cards.entries()) {
        void store.answerCard(c, `step ${i}`);
        await vi.advanceTimersByTimeAsync(1100);
      }
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 answered: step 3", "widgets#12 answered: step 2", "widgets#12 answered: step 1"]);
    });

    it("counts a repeat only against the newest notice still shown", async () => {
      const { store, sources } = await live();
      const cards = Array.from({ length: 3 }, (_, i) => card({ id: `c${i}`, token: `t${i}` }));
      sources.last().emit("state", boardState({ rev: 2, cards }));
      void store.answerCard(cards[0]!, "merge");
      await vi.advanceTimersByTimeAsync(5000);
      const [merge] = store.getState().notices;
      store.holdNotice(merge!.id, true);
      void store.answerCard(cards[1]!, "hold");
      await vi.advanceTimersByTimeAsync(5000);
      store.dismissNotice(store.getState().notices[0]!.id);
      void store.answerCard(cards[2]!, "hold");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 answered: hold", "widgets#12 answered: merge"]);
    });

    it("counts a repeat of a held notice once the notice above it is dismissed", async () => {
      const { store, sources } = await live();
      const cards = Array.from({ length: 3 }, (_, i) => card({ id: `c${i}`, token: `t${i}` }));
      sources.last().emit("state", boardState({ rev: 2, cards }));
      void store.answerCard(cards[0]!, "merge");
      await vi.advanceTimersByTimeAsync(5000);
      store.holdNotice(store.getState().notices[0]!.id, true);
      void store.answerCard(cards[1]!, "hold");
      await vi.advanceTimersByTimeAsync(5000);
      store.dismissNotice(store.getState().notices[0]!.id);
      void store.answerCard(cards[2]!, "merge");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 answered: merge (2)"]);
    });

    it("keeps a held done notice when a fourth one arrives and drops the oldest free one", async () => {
      const { store, sources } = await live();
      const cards = Array.from({ length: 4 }, (_, i) => card({ id: `c${i}`, token: `t${i}` }));
      sources.last().emit("state", boardState({ rev: 2, cards }));
      void store.answerCard(cards[0]!, "step 0");
      await vi.advanceTimersByTimeAsync(5000);
      store.holdNotice(store.getState().notices[0]!.id, true);
      for (const [i, c] of cards.slice(1).entries()) {
        void store.answerCard(c, `step ${i + 1}`);
        await vi.advanceTimersByTimeAsync(1100);
      }
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 answered: step 3", "widgets#12 answered: step 2", "widgets#12 answered: step 0"]);
    });

    it("keeps the latest success notice when a failure follows it", async () => {
      const answer = vi.fn<BoardApi["answerCard"]>(async () => ({ ok: true }));
      const { store, sources } = await live({ answerCard: answer });
      const [a, b] = [card({ id: "c1", token: "t1" }), card({ id: "c2", token: "t2" })];
      sources.last().emit("state", boardState({ rev: 2, cards: [a, b] }));
      answer.mockResolvedValueOnce({ ok: true }).mockRejectedValueOnce(new ApiError("http", "closed", 409));
      void store.answerCard(a, "merge");
      void store.answerCard(b, "hold");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["c2: closed. Your reply was \u201chold\u201d.", "widgets#12 answered: merge"]);
    });

    it("keeps each card's prompt notice when two cards of one ticket ask the same thing", async () => {
      const clarify = (id: string) => ({ card: id, clarify: { kind: "unclear", prompt: "inspan could not tell.", suggest: null, discuss: true, check: "k1" } });
      const answer = vi.fn<BoardApi["answerCard"]>(async (c) => clarify(c.id));
      const { store, sources } = await live({ answerCard: answer });
      const [a, b] = [card({ id: "c1", token: "t1" }), card({ id: "c2", token: "t2" })];
      sources.last().emit("state", boardState({ rev: 2, cards: [a, b] }));
      store.setDraft(cardKey(a), "the canary thing");
      store.setDraft(cardKey(b), "the canary thing");
      void store.answerCard(a, "the canary thing");
      void store.answerCard(b, "the canary thing");
      await vi.advanceTimersByTimeAsync(5000);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 stays open: inspan could not tell.", "widgets#12 stays open: inspan could not tell."]);
      store.setDraft(cardKey(a), "");
      expect(store.getState().clarify.map((c) => c.id)).toEqual(["c2"]);
      expect(store.getState().notices.map((n) => n.text)).toEqual(["widgets#12 stays open: inspan could not tell."]);
    });

    it("cancels a queued confirmation once the draft changes under it", async () => {
      const clarify = { card: "c1", clarify: { kind: "unclear", prompt: "inspan could not tell.", suggest: null, discuss: true, check: "k1" } };
      const answer = vi.fn<BoardApi["answerCard"]>(async () => clarify);
      const { store, c } = await live({ answerCard: answer });
      store.setDraft(cardKey(c), "the canary thing");
      await Promise.all([store.answerCard(c, "the canary thing"), vi.advanceTimersByTimeAsync(5000)]);
      const confirm = store.answerCard(c, "the canary thing", "k1");
      store.setDraft(cardKey(c), "the canary thing, but later");
      await vi.advanceTimersByTimeAsync(5000);
      await expect(confirm).resolves.toMatchObject({ status: "cancelled" });
      expect(answer).toHaveBeenCalledTimes(1);
    });

    it("cancels a prompted question once the draft changes under it", async () => {
      const clarify = { card: "c1", clarify: { kind: "unclear", prompt: "inspan could not tell.", suggest: null, discuss: true, check: "k1" } };
      const discuss = vi.fn<BoardApi["discussCard"]>(async () => ({ ok: true, asked: true }));
      const { store, c } = await live({ answerCard: vi.fn(async () => clarify), discussCard: discuss });
      store.setDraft(cardKey(c), "the canary thing");
      await Promise.all([store.answerCard(c, "the canary thing"), vi.advanceTimersByTimeAsync(5000)]);
      const ask = store.discussCard(c, "the canary thing", "k1");
      store.setDraft(cardKey(c), "the canary thing, but later");
      await vi.advanceTimersByTimeAsync(5000);
      await expect(ask).resolves.toMatchObject({ status: "cancelled" });
      expect(discuss).not.toHaveBeenCalled();
    });

    it("refuses a second send for a card already waiting", async () => {
      const { store, c } = await live();
      expect(store.answerCard(c, "merge")).not.toBeNull();
      expect(store.dismissCard(c)).toBeNull();
    });

    it("reads a card's thread context only on loopback", async () => {
      const remote = setup({ loopback: false });
      await expect(remote.store.readCardContext("c1")).resolves.toBeNull();
      expect(remote.api.cardContext).not.toHaveBeenCalled();
      const local = setup();
      await expect(local.store.readCardContext("c1")).resolves.toEqual({ message: "" });
    });

    it("sends nothing when undone", async () => {
      const { store, api, c } = await live();
      const done = store.dismissCard(c);
      await vi.advanceTimersByTimeAsync(1000);
      expect(store.undo(cardKey(c))).toBe(true);
      await vi.advanceTimersByTimeAsync(10000);
      await expect(done).resolves.toEqual({ status: "cancelled" });
      expect(api.dismissCard).not.toHaveBeenCalled();
    });

    it("skips the send when the card was resolved in the meantime", async () => {
      const { store, api, sources, c } = await live();
      const done = store.answerCard(c, "merge");
      sources.last().emit("state", boardState({ rev: 2, cards: [] }));
      await vi.advanceTimersByTimeAsync(5000);
      await expect(done).resolves.toMatchObject({ status: "skipped" });
      expect(api.answerCard).not.toHaveBeenCalled();
    });

    it("skips the send when the board went offline", async () => {
      const { store, api, sources, c } = await live();
      const done = store.answerCard(c, "merge");
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(5000);
      await expect(done).resolves.toMatchObject({ status: "skipped", reason: expect.stringContaining("offline") });
      expect(api.answerCard).not.toHaveBeenCalled();
    });

    it("uses the service's undo window", async () => {
      const s = setup();
      const c = card();
      s.store.start();
      s.sources.last().emit("state", boardState({ cards: [c], service: { ...boardState().service, undoSecs: 2 } }));
      const done = s.store.answerCard(c, "hold");
      await vi.advanceTimersByTimeAsync(2000);
      await expect(done).resolves.toMatchObject({ status: "sent" });
    });

    it("drops waiting replies when the session is refused", async () => {
      const refusal = new ApiError("auth", "signed out", 401);
      let signedOut = false;
      const flow = vi.fn(async () => (signedOut ? Promise.reject(refusal) : flowView()));
      const { store, api, c } = await live({ flow });
      const done = store.answerCard(c, "merge");
      signedOut = true;
      await store.refreshFlow();
      await expect(done).resolves.toEqual({ status: "cancelled" });
      expect(store.getState().connection).toBe("auth");
      expect(api.answerCard).not.toHaveBeenCalled();
      expect(store.answerCard(c, "merge")).toBeNull();
    });
  });
});

describe("new issue actions", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const open = (rev: number) => boardState({ rev, newIssues: [fixtureIssue("n3")] });
  const off = (rev: number) => boardState({ rev, dismissedIssues: [fixtureIssue("n3", "acme/widgets", 21, { dismissed: true })] });

  async function live(api: Partial<BoardApi>, board: ReturnType<typeof boardState>) {
    const s = setup({ api });
    s.store.start();
    s.sources.last().emit("state", board);
    return s;
  }

  it.each(["dismiss", "restore", "launch"] as const)("lets Undo prevent a swiped %s entirely", async (kind) => {
    const board = kind === "restore" ? off(1) : open(1);
    const { store, api } = await live({}, board);
    const report = [...board.newIssues, ...board.dismissedIssues][0]!;
    const result = store.swipeIssue(report, kind);
    expect(store.getState().swipes).toMatchObject([{ key: "n3", sending: false }]);
    expect(store.getState().swipedIssues.has("n3")).toBe(true);
    await vi.advanceTimersByTimeAsync(4999);
    expect(store.cancelSwipe("n3")).toBe(true);
    expect(store.getState().swipedIssues.size).toBe(0);
    expect(await result).toEqual({ status: "cancelled" });
    await vi.advanceTimersByTimeAsync(6000);
    expect(api.newIssue).not.toHaveBeenCalled();
    expect(store.getState().swipes).toEqual([]);
    expect(store.getState().issueBusy).toEqual([]);
  });

  it.each(["dismiss", "restore", "launch"] as const)("keeps a swiped %s hidden only until its board update arrives", async kind => {
    const before = kind === "restore" ? off : open;
    const after = kind === "restore" ? open : off;
    const board = before(1);
    const { store, sources } = await live({}, board);
    const result = store.swipeIssue([...board.newIssues, ...board.dismissedIssues][0]!, kind);
    await vi.advanceTimersByTimeAsync(5000);
    expect(await result).toMatchObject({ status: "sent" });
    expect(store.getState().swipes).toHaveLength(0);
    expect(store.getState().swipedIssues.has("n3")).toBe(true);
    sources.last().emit("state", before(2));
    expect(store.getState().swipedIssues.has("n3")).toBe(true);
    sources.last().emit("state", after(3));
    expect(store.getState().swipedIssues.size).toBe(0);
  });

  it("puts a failed swipe back while its error stays visible", async () => {
    const board = open(1);
    const { store } = await live({ newIssue: vi.fn(async () => ({ ok: false, error: "No slots" })) }, board);
    const result = store.swipeIssue(board.newIssues[0]!, "launch");
    await vi.advanceTimersByTimeAsync(5000);
    expect((await result)?.status).toBe("failed");
    expect(store.getState().swipes).toMatchObject([{ key: "n3", error: expect.stringContaining("No slots") }]);
    expect(store.getState().swipedIssues.size).toBe(0);
  });

  it("keeps swipes independent, blocks conflicts and sends once after the configured window", async () => {
    const a = fixtureIssue("a");
    const b = fixtureIssue("b", "acme/widgets", 22);
    const { store, api } = await live({}, boardState({ newIssues: [a, b], service: { ...boardState().service, undoSecs: 7 } }));
    const result = store.swipeIssue(a, "launch");
    expect(store.swipeIssue(a, "dismiss")).toBeNull();
    await expect(store.issueAction({ id: a.id, kind: "dismiss" })).rejects.toThrow(/Undo/);
    const other = store.swipeIssue(b, "dismiss");
    expect(store.cancelSwipe("b")).toBe(true);
    expect(await other).toEqual({ status: "cancelled" });
    await vi.advanceTimersByTimeAsync(6999);
    expect(api.newIssue).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(await result).toMatchObject({ status: "sent" });
    expect(api.newIssue).toHaveBeenCalledExactlyOnceWith("a", "launch", { target: "acme/widgets#21", nodeId: null });
    expect(store.getState().issueBusy).toEqual(["launch:a"]);
    expect(store.cancelSwipe("a")).toBe(false);
    expect(store.getState().swipes).toEqual([]);
  });

  it("cancels a launch if GitHub transfers the same issue during Undo", async () => {
    const issue = fixtureIssue("a");
    issue.github = { ...issue.github, state: "open", nodeId: "I_1", repo: issue.repo, number: issue.number };
    const { store, api, sources } = await live({}, boardState({ rev: 1, newIssues: [issue] }));
    const outcome = store.swipeIssue(issue, "launch");
    const moved = { ...issue, github: { ...issue.github, repo: "acme/gadgets", number: 17 } };
    sources.last().emit("state", boardState({ rev: 2, newIssues: [moved] }));
    await vi.advanceTimersByTimeAsync(5100);
    expect(await outcome).toMatchObject({ status: "skipped" });
    expect(api.newIssue).not.toHaveBeenCalled();
  });

  it("pins a previously transferred launch to its current target and node even without a new snapshot", async () => {
    const issue = fixtureIssue("a");
    issue.github = { ...issue.github, state: "open", nodeId: "I_1", repo: "acme/gadgets", number: 17 };
    const { store, api } = await live({}, boardState({ rev: 1, newIssues: [issue] }));
    const outcome = store.swipeIssue(issue, "launch");
    expect(store.getState().swipes).toMatchObject([{ label: "Launching acme/gadgets#17" }]);
    await vi.advanceTimersByTimeAsync(5100);
    expect(api.newIssue).toHaveBeenCalledExactlyOnceWith("a", "launch", { target: "acme/gadgets#17", nodeId: "I_1" });
    expect(await outcome).toMatchObject({ status: "sent" });
  });

  it.each(["routed", "replaced", "offline", "stop"])("never launches when the report or connection changes (%s)", async reason => {
    const board = open(1);
    const { store, sources, api } = await live({}, board);
    const result = store.swipeIssue(board.newIssues[0]!, "launch");
    if (reason === "offline") store.networkLost();
    else if (reason === "stop") store.stop();
    else {
      const changed = reason === "routed" ? fixtureIssue("n3", "acme/widgets", 21, { disposition: "routed", reason: "worker" }) : fixtureIssue("n3", "acme/other", 42);
      sources.last().emit("state", boardState({ rev: 2, newIssues: [changed] }));
    }
    await vi.advanceTimersByTimeAsync(5100);
    expect((await result)?.status).toBe(reason === "stop" ? "cancelled" : "skipped");
    expect(store.getState().swipedIssues.size).toBe(0);
    expect(api.newIssue).not.toHaveBeenCalled();
    expect(store.getState().issueBusy).toEqual([]);
  });

  it("keeps a step busy until a snapshot shows its result", async () => {
    let done: (v: IssueReply) => void = () => {};
    const newIssue = vi.fn(() => new Promise<IssueReply>((r) => (done = r)));
    const { store, sources } = await live({ newIssue }, open(1));
    const run = store.issueAction({ kind: "dismiss", id: "n3" });
    expect(newIssue).toHaveBeenCalledWith("n3", "dismiss");
    expect(store.getState().swipedIssues.size).toBe(0);
    expect(store.getState().issueBusy).toEqual(["dismiss:n3"]);
    await store.issueAction({ kind: "dismiss", id: "n3" });
    expect(newIssue).toHaveBeenCalledTimes(1);
    done({ ok: true });
    await run;
    expect(store.getState().swipedIssues.size).toBe(0);
    expect(store.getState().issueBusy).toEqual(["dismiss:n3"]);
    sources.last().emit("state", open(2));
    expect(store.getState().issueBusy).toEqual(["dismiss:n3"]);
    await store.issueAction({ kind: "dismiss", id: "n3" });
    expect(newIssue).toHaveBeenCalledTimes(1);
    sources.last().emit("state", off(3));
    expect(store.getState().issueBusy).toEqual([]);
  });

  it("frees a step at once when its result landed before the reply", async () => {
    let done: (v: IssueReply) => void = () => {};
    const { store, sources } = await live({ newIssue: vi.fn(() => new Promise<IssueReply>((r) => (done = r))) }, off(1));
    const run = store.issueAction({ kind: "restore", id: "n3" });
    sources.last().emit("state", open(2));
    expect(store.getState().issueBusy).toEqual(["restore:n3"]);
    done({ ok: true });
    await run;
    expect(store.getState().issueBusy).toEqual([]);
  });

  it("frees a launch once a snapshot shows it covered", async () => {
    const { store, sources } = await live({ newIssue: vi.fn(async () => ({ ok: true })) }, open(1));
    await store.issueAction({ kind: "launch", id: "n3" });
    expect(store.getState().issueBusy).toEqual(["launch:n3"]);
    const covered = fixtureIssue("n3", "acme/widgets", 21, { coveredBy: [{ kind: "worker", ticket: "widgets#21", ticketThread: "t1", worker: "w", thread: "w1", link: null, status: null, pr: null }] });
    sources.last().emit("state", boardState({ rev: 2, newIssues: [covered] }));
    expect(store.getState().issueBusy).toEqual([]);
  });

  it("releases a step after a while when no snapshot shows its result", async () => {
    const { store } = await live({ newIssue: vi.fn(async () => ({ ok: true })) }, off(1));
    await store.issueAction({ kind: "restore", id: "n3" });
    expect(store.getState().issueBusy).toEqual(["restore:n3"]);
    vi.advanceTimersByTime(ISSUE_LAND_MS);
    expect(store.getState().issueBusy).toEqual([]);
  });

  it("fails a launch the server refused and clears the busy mark", async () => {
    const { store } = setup({ api: { newIssue: vi.fn(async () => ({ ok: false, error: "no free slot", card: "c4" })) } });
    await expect(store.issueAction({ kind: "launch", id: "n1" })).rejects.toThrow("no free slot (card c4)");
    expect(store.getState().issueBusy).toEqual([]);
  });

  it("passes on a request error", async () => {
    const { store } = setup({ api: { newIssue: vi.fn(async () => Promise.reject(new ApiError("http", "new issue n1 is already dismissed", 400, null))) } });
    await expect(store.issueAction({ kind: "dismiss", id: "n1" })).rejects.toThrow("already dismissed");
  });

  it("settles a models refresh only with the newest read, when reads overlap, even if an older one never answers", async () => {
    const replies: ((v: ModelsView) => void)[] = [];
    const models = vi.fn(() => new Promise<ModelsView>((r) => replies.push(r)));
    const { store } = setup({ api: { models } });
    let done = false;
    const first = store.refreshModels().then(() => (done = true));
    const second = store.refreshModels();
    const third = store.refreshModels();
    replies[0]!({ modelsRev: 1, instanceLabels: {} } as ModelsView);
    for (let i = 0; i < 10; i++) await Promise.resolve();
    expect(done).toBe(false);
    replies[2]!({ modelsRev: 3, instanceLabels: {} } as ModelsView);
    await Promise.all([first, second, third, store.modelsSettled()]);
    expect(store.getState().models.data?.modelsRev).toBe(3);
  });

  it("keeps the last readable provider list beside a reply that could not read T3", async () => {
    const providers = [{ id: "codex-1", launchProblem: "Provider is not authenticated.", models: [] }];
    const replies: ModelsView[] = [
      { modelsRev: 1, providers } as ModelsView,
      { modelsRev: 2, providers: [], capabilitiesError: "T3 down" } as ModelsView,
      { modelsRev: 3, providers: [], capabilitiesError: "still down" } as ModelsView,
      { modelsRev: 4, providers: [] } as ModelsView,
    ];
    const { store } = setup({ api: { models: vi.fn(async () => replies.shift()!) } });
    const known = () => (store.getState().models.data as { knownProviders?: unknown }).knownProviders;
    await store.refreshModels();
    expect(known()).toBeUndefined();
    await store.refreshModels();
    expect(known()).toEqual(providers);
    store.acceptModels({ modelsRev: 3, providers: [], capabilitiesError: "still down" } as ModelsView);
    expect(known()).toEqual(providers);
    await store.refreshModels();
    await store.refreshModels();
    expect(known()).toBeUndefined();
  });

  it("takes a saved models reply unless the snapshot holds a newer revision of the same session", async () => {
    const models = vi.fn(async () => ({ modelsRev: 3, modelsSession: "s1", instanceLabels: {} }) as ModelsView);
    const { store } = setup({ api: { models } });
    await store.refreshModels();
    store.acceptModels({ modelsRev: 2, modelsSession: "s1", worker: { mode: "pool", pool: "old" } } as ModelsView);
    expect(store.getState().models.data?.modelsRev).toBe(3);
    store.acceptModels({ modelsRev: 4, modelsSession: "s1", worker: { mode: "pool", pool: "new" } } as ModelsView);
    expect(store.getState().models.data?.worker?.pool).toBe("new");
    store.acceptModels({ modelsRev: 1, modelsSession: "s2", worker: { mode: "pool", pool: "restarted" } } as ModelsView);
    expect(store.getState().models.data?.worker?.pool).toBe("restarted");
  });
});
