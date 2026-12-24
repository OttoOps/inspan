import {
  cardInstance,
  cardKey,
  cardMovedNote,
  heldThread,
  issueLaunchIdentity,
  type AskReply,
  type BoardApi,
  type CardContext,
  type CardMessage,
  type EdgeEdit,
  type EdgeReply,
  type ExceptionChoice,
  type ExceptionResult,
  type FlowReply,
  type IssueEdit,
  type IssueEditReply,
  type IssueLaunchConfirm,
  type IssueStep,
  type LaunchItem,
  type LaunchReply,
  type LaunchResults,
  type ModelOverrides,
  type ModelSettingBody,
  type ModelSlot,
  type ModelsView,
  type PoolsReply,
  type OptInReply,
  type FlowRunPreview,
  type RunAct,
  type RunAsk,
  type RunReply,
  type RunStartReply,
  type SyncReply,
  type TriageApplyReply,
  type TriageDismissReply,
  type TriagePick,
  type UsageWindow,
  type VoiceText,
  type VoiceTicket,
  type WorkflowSlot,
} from "../api/board";
import { ApiError, isApiError } from "../api/errors";
import type { BoardLayouts } from "../api/generated/BoardLayouts";
import type { BoardState } from "../api/generated/BoardState";
import type { BulkFlowArgs } from "../api/generated/BulkFlowArgs";
import type { BulkFlowResponse } from "../api/generated/BulkFlowResponse";
import type { ContextBody } from "../api/generated/ContextBody";
import type { ContextDeleted } from "../api/generated/ContextDeleted";
import type { ContextSaved } from "../api/generated/ContextSaved";
import type { FlowView } from "../api/generated/FlowView";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { RestartView } from "../api/generated/RestartView";
import type { RunView } from "../api/generated/RunView";
import type { Saved } from "../api/generated/Saved";
import type { SettingsBody } from "../api/generated/SettingsBody";
import type { SettingsView } from "../api/generated/SettingsView";
import type { TypesafeKeyStatus } from "../api/generated/TypesafeKeyStatus";
import type { TypesafeKeyTest } from "../api/generated/TypesafeKeyTest";
import type { Components } from "../api/generated/Components";
import type { DrawbarReview } from "../api/generated/DrawbarReview";
import type { DrawbarRequest } from "../api/board";
import type { UnriddenStatus } from "../api/generated/UnriddenStatus";
import type { UnriddenTest } from "../api/generated/UnriddenTest";
import type { UnriddenWorker } from "../api/generated/UnriddenWorker";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { SplitPlan } from "../api/generated/SplitPlan";
import type { UpdateStarted } from "../api/generated/UpdateStarted";
import type { UsageStats } from "../api/generated/UsageStats";
import type { VoiceStatus } from "../api/generated/VoiceStatus";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { LayoutClient } from "../api/layouts";
import { plain } from "../panes/markdown";
import { DEFAULT_UNDO_SECS, UndoQueue, type UndoEntry, type UndoOutcome } from "../api/undo";
import type { EventSourceFactory, EventSourceLike } from "./eventSource";
import { plainFields } from "./plainFields";

export const EVENTS_PATH = "/api/events";
export const BACKOFF_START_MS = 1000;
export const BACKOFF_MAX_MS = 30000;
export const PROBE_TIMEOUT_MS = 5000;
export const STREAM_SILENCE_MS = 55000;
export const ISSUE_LAND_MS = 5000;
export const LAYOUTS_RETRY_MS = 5000;
export const DONE_NOTICE_MS = 5000;
export const DONE_NOTICES_SHOWN = 3;
export const LAYOUTS_RETRIES = 4;
export const FLOW_POLL_MS = 60000;
export const FLOW_TIMEOUT_MS = 45_000;
export const MODELS_RETRY_MS = 30000;
const T3_THREAD = /^https:\/\/app\.t3\.codes\/threads\/[A-Za-z0-9._~%-]+\/[A-Za-z0-9._~%-]+$/;

export type Connection = "connecting" | "live" | "offline" | "auth";

export type SendKind = "answer" | "discuss" | "dismiss";
export type DraftMode = "reply" | "discuss";
export type SendPhase = "waiting" | "sending" | "sent" | "failed";

export interface CardSend {
  readonly key: string;
  readonly id: string;
  readonly inst: string;
  readonly kind: SendKind;
  readonly text: string;
  readonly phase: SendPhase;
  readonly ms: number;
  readonly until: number;
  readonly error: string | null;
}

export interface CardClarify {
  readonly key: string;
  readonly id: string;
  readonly inst: string;
  readonly text: string;
  readonly kind: string;
  readonly prompt: string;
  readonly suggest: string | null;
  readonly discuss: boolean;
  readonly check: string;
}

export interface Snapshot<T> {
  readonly data: T | null;
  readonly at: number | null;
  readonly error: ApiError | null;
  readonly loading: boolean;
}

export interface BoardStoreState {
  readonly connection: Connection;
  readonly board: BoardState | null;
  readonly boardAt: number | null;
  readonly offlineSince: number | null;
  readonly retryAt: number | null;
  readonly flow: Snapshot<FlowView>;
  readonly usage: Snapshot<UsageStats>;
  readonly models: Snapshot<ModelsView>;
  readonly layouts: Snapshot<BoardLayouts>;
  readonly triage: JsonValue | undefined;
  readonly usageWindow: UsageWindow;
  readonly auth: ApiError | null;
  readonly pending: readonly UndoEntry[];
  readonly sends: readonly CardSend[];
  readonly clarify: readonly CardClarify[];
  readonly notices: readonly Notice[];
  readonly issueBusy: readonly string[];
  readonly swipedIssues: ReadonlySet<string>;
  readonly swipes: readonly (UndoEntry | { key: string; error: string })[];
  readonly liveNewIssues: readonly string[];
  readonly snoozeBusy: readonly string[];
  readonly flowBusy: boolean;
  readonly flowEdits: number;
  readonly flowAck: number;
  readonly flowSeen: number;
}

export interface KeptDraft {
  key: string;
  id: string;
  text: string;
  about: string;
}

export interface Notice {
  readonly id: number;
  readonly tone: "fail" | "done";
  readonly text: string;
  readonly lead?: string;
  readonly seq?: number;
  readonly said?: string;
  readonly times?: number;
}

const empty = <T>(): Snapshot<T> => ({ data: null, at: null, error: null, loading: false });

export function initialState(): BoardStoreState {
  return {
    connection: "connecting",
    board: null,
    boardAt: null,
    offlineSince: null,
    retryAt: null,
    flow: empty(),
    usage: empty(),
    models: empty(),
    layouts: empty(),
    triage: undefined,
    usageWindow: "24h",
    auth: null,
    pending: [],
    sends: [],
    clarify: [],
    notices: [],
    issueBusy: [],
    swipedIssues: new Set(),
    swipes: [],
    liveNewIssues: [],
    snoozeBusy: [],
    flowBusy: false,
    flowEdits: 0,
    flowAck: 0,
    flowSeen: 0,
  };
}

export function isStale(state: BoardStoreState): boolean {
  if (state.board === null) return false;
  if (state.connection !== "live") return true;
  return state.board.flow && (state.flow.error !== null || state.flow.data?.stale === true);
}

export type FlowReadKind = "first" | "failed" | "partial" | "stale" | "unconfigured" | "disabled" | "manual" | "empty" | "ready";

export interface FlowRead {
  readonly kind: FlowReadKind;
  readonly view: FlowView | null;
  readonly refreshing: boolean;
  readonly live: boolean;
  readonly syncedAt: number | null;
  readonly error: ApiError | null;
}

export type FlowReadSource = Pick<BoardStoreState, "board" | "flow">;

function flowKind(state: FlowReadSource, v: FlowView | null): FlowReadKind {
  if (!state.board) return "first";
  if (!state.board.flow) return "unconfigured";
  if (!v) return state.flow.error ? "failed" : "first";
  if (state.flow.error) return "partial";
  if (v.stale) return "stale";
  if (!v.enabled) return "disabled";
  if (v.launch === "off") return "manual";
  const open = (v.runs ?? []).some((r) => r.state === "active" || r.state === "paused");
  return v.queue.length || v.blocked.length || v.skipped.length || open ? "ready" : "empty";
}

export function flowRead(state: FlowReadSource): FlowRead {
  const v = state.flow.data;
  const synced = Date.parse(v?.syncedAt ?? "");
  return {
    kind: flowKind(state, v),
    view: v,
    refreshing: state.flow.loading && v !== null,
    live: v !== null && state.flow.error === null && v.stale !== true,
    syncedAt: !v ? null : Number.isFinite(synced) ? synced : v.stale ? null : state.flow.at,
    error: state.flow.error,
  };
}

export function activeTriage(state: BoardStoreState): JsonValue {
  return state.triage !== undefined ? state.triage : (state.board?.flowTriage ?? null);
}

function flowSig(b: BoardState): string {
  const open = b.tree
    .map((t) => (t && typeof t === "object" && !Array.isArray(t) ? t : null))
    .filter((t) => t && !t.done)
    .map((t) => `${String(t!.label ?? "")}\0${String(t!.thread ?? "")}`)
    .sort();
  const offers = b.cards.filter((c) => c.flow).map((c) => c.id).sort();
  const held = [...new Set(b.cards.map(heldThread).filter(Boolean))].sort();
  return JSON.stringify([b.flow, open, offers, held]);
}

function triageId(t: JsonValue | undefined): string | null {
  const id = t !== null && typeof t === "object" && !Array.isArray(t) ? t.id : null;
  return typeof id === "string" ? id : null;
}

function triageSeq(t: JsonValue | undefined): number {
  const n = Number(/^t(\d+)$/.exec(triageId(t) ?? "")?.[1]);
  return Number.isFinite(n) ? n : -1;
}

export type TicketAction =
  | { kind: "pause" | "resume"; thread: string }
  | { kind: "close"; thread: string }
  | { kind: "settle" | "restore"; thread: string }
  | { kind: "retry" | "drop"; label: string; launchId: string };

export type ArchiveAction = { kind: "settleAsk" | "restoreAsk"; id: string } | { kind: "settleDone" };

export interface IssueAction {
  kind: IssueStep;
  id: string;
  confirm?: IssueLaunchConfirm;
}

export interface BoardStoreOptions {
  api: BoardApi;
  layouts: LayoutClient;
  eventSource: EventSourceFactory;
  loopback: boolean;
  now?: () => number;
  visible?: () => boolean;
}

type SnapshotKey = "flow" | "usage" | "models" | "layouts";

const sessionOf = (d: ModelsView | null) => (d as { modelsSession?: string | null } | null)?.modelsSession ?? null;

export interface FlowRefresh {
  force?: boolean;
}

export interface BoardStore {
  getState(): BoardStoreState;
  subscribe(listener: () => void): () => void;
  start(): void;
  stop(): void;
  reconnect(): void;
  networkLost(): void;
  refreshFlow(options?: FlowRefresh): Promise<void>;
  refreshUsage(window?: UsageWindow): Promise<void>;
  refreshModels(): Promise<void>;
  modelsSettled(): Promise<void>;
  acceptModels(data: ModelsView): void;
  watchFlow(): () => void;
  runAction(id: string, act: RunAct): Promise<RunReply>;
  startTriage(): Promise<JsonValue>;
  applyTriage(id: string, pick: TriagePick): Promise<TriageApplyReply>;
  dismissTriage(id: string, pick: TriagePick): Promise<TriageDismissReply>;
  syncLinks(): Promise<SyncReply>;
  editEdge(edit: EdgeEdit): Promise<EdgeReply | null>;
  editIssue(edit: IssueEdit): Promise<IssueEditReply | null>;
  optIn(issue: string, on: boolean): Promise<OptInReply | null>;
  bulkFlow(args: BulkFlowArgs): Promise<BulkFlowResponse | null>;
  runPreview(ask: RunAsk): Promise<FlowRunPreview>;
  runStart(ask: RunAsk): Promise<RunStartReply>;
  closeEmptyOffer: BoardApi["closeEmptyOffer"];
  refreshLayouts(): Promise<void>;
  decideException(card: PlacedCard, decision: ExceptionChoice): Promise<string>;
  answerCard(card: PlacedCard, text: string, confirm?: string): Promise<UndoOutcome> | null;
  discussCard(card: PlacedCard, text: string, confirm?: string): Promise<UndoOutcome> | null;
  dismissCard(card: PlacedCard): Promise<UndoOutcome> | null;
  snoozeCard(card: PlacedCard, until: number, readyWhen?: string): Promise<boolean>;
  wakeCard(card: PlacedCard): Promise<"woke" | "awake" | null>;
  undo(key: string): boolean;
  dismissNotice(id: number): void;
  holdNotice(id: number, held: boolean): void;
  draft(key: string): string;
  setDraft(key: string, value: string, about?: string, mode?: DraftMode): void;
  draftMode(key: string): DraftMode;
  askedHere(key: string): ReadonlySet<string>;
  keptDrafts(): KeptDraft[];
  hasDrafts(): boolean;
  openThread(href: string): boolean;
  readMessage(handle: string): Promise<CardMessage>;
  readCardContext(id: string): Promise<CardContext | null>;
  readPlan(id: string): Promise<SplitPlan>;
  ticketAction(action: TicketAction): Promise<LaunchReply | null>;
  issueAction(action: IssueAction): Promise<void>;
  swipeIssue(issue: NewIssueView, kind: IssueStep): Promise<UndoOutcome> | null;
  cancelSwipe(id: string): boolean;
  archiveAction(action: ArchiveAction): Promise<unknown>;
  putContext(id: string, body: ContextBody): Promise<ContextSaved>;
  deleteContext(id: string): Promise<ContextDeleted>;
  launch(issues: LaunchItem[], modelOverrides?: ModelOverrides): Promise<LaunchResults>;
  launchStatus(id: string): Promise<LaunchResults>;
  ask(question: string): Promise<AskReply>;
  readonly voice: VoiceApi;
  readonly settings: SettingsApi;
  readonly layoutClient: LayoutClient;
}

export interface SettingsApi extends Pick<BoardApi, "putRepoModel" | "clearRepoModel" | "putProjectModel" | "clearProjectModel"> {
  putModel(which: ModelSlot, body: ModelSettingBody): Promise<JsonValue>;
  clearModel(which: "worker"): Promise<JsonValue>;
  get(signal?: AbortSignal): Promise<SettingsView>;
  save(body: SettingsBody): Promise<Saved>;
  pools(signal?: AbortSignal): Promise<PoolsReply>;
  workflow(signal?: AbortSignal): Promise<JsonValue>;
  putWorkflowSlot(slot: WorkflowSlot, value: JsonValue): Promise<JsonValue>;
  clearWorkflowSlot(slot: WorkflowSlot): Promise<JsonValue>;
  checkUpdate(): Promise<unknown>;
  startUpdate(): Promise<UpdateStarted>;
  dismissUpdateOffer(): Promise<unknown>;
  updateRestart(signal?: AbortSignal): Promise<RestartView>;
  putRepoOverride(slot: WorkflowSlot, repo: string, value: JsonValue, rev: number, session: string | null): Promise<JsonValue>;
  clearRepoOverride(slot: WorkflowSlot, repo: string, rev: number, session: string | null): Promise<JsonValue>;
  putWorkflowTier(tier: string, value: JsonValue, rev: number, session: string | null): Promise<JsonValue>;
  clearWorkflowTier(tier: string, rev: number, session: string | null): Promise<JsonValue>;
  putRepoRole(repo: string, role: string, value: JsonValue, rev: number, session: string | null): Promise<JsonValue>;
  clearRepoRole(repo: string, role: string, rev: number, session: string | null): Promise<JsonValue>;
  typesafeKey(signal?: AbortSignal): Promise<TypesafeKeyStatus>;
  putTypesafeKey(key: string): Promise<TypesafeKeyStatus>;
  clearTypesafeKey(): Promise<TypesafeKeyStatus>;
  testTypesafeKey(): Promise<TypesafeKeyTest>;
  components(signal?: AbortSignal): Promise<Components>;
  checkComponents(signal?: AbortSignal): Promise<Components>;
  manageDrawbar(request: DrawbarRequest): Promise<DrawbarReview | null>;
  updateInspan(version: string, windowStart?: string): Promise<UpdateStarted>;
  cancelInspan(id: string): Promise<unknown>;
  unridden(signal?: AbortSignal): Promise<UnriddenStatus>;
  installUnridden(model: string, quant?: string): Promise<UnriddenStatus>;
  cancelUnridden(job: string): Promise<UnriddenStatus>;
  activateUnridden(model: string): Promise<UnriddenStatus>;
  removeUnriddenModel(model: string): Promise<UnriddenStatus>;
  removeUnridden(): Promise<UnriddenStatus>;
  unriddenWorker(signal?: AbortSignal): Promise<UnriddenWorker>;
  unriddenWorkerAct(act: "start" | "stop" | "unload"): Promise<UnriddenWorker>;
  testUnridden(): Promise<UnriddenTest>;
}

export interface VoiceApi {
  status(): Promise<VoiceStatus>;
  ticket(): Promise<VoiceTicket>;
  transcribe(body: Uint8Array): Promise<VoiceText>;
  postProcess(body: unknown, signal?: AbortSignal): Promise<VoiceText>;
}

const SWIPE_LABEL = { launch: "Launching", dismiss: "Dismissing", restore: "Restoring" };

function swipeTarget(i: NewIssueView): string {
  return JSON.stringify([
    i.repo, i.number, i.url, i.thread, i.at, i.title, i.dismissed, i.dismissedAt, i.restoredAt,
    i.disposition, i.reason, i.route, i.coveredBy, issueLaunchIdentity(i), i.github?.state, i.github?.stale,
  ]);
}

function issueLanded(a: IssueAction, before: BoardState | null): (b: BoardState) => boolean {
  const covers = before?.newIssues.find((i) => i.id === a.id)?.coveredBy.length ?? 0;
  return (b) => {
    const open = b.newIssues.find((i) => i.id === a.id);
    if (a.kind === "dismiss") return !open;
    if (a.kind === "restore") return !b.dismissedIssues.some((i) => i.id === a.id);
    return !open || open.coveredBy.length > covers;
  };
}

const keptOpen = (reply: unknown): boolean => typeof reply === "object" && reply !== null && (reply as { asked?: unknown }).asked === true;
const commented = (reply: unknown): boolean => typeof reply === "object" && reply !== null && (reply as { comment?: unknown }).comment === true;
const preparing = (reply: unknown): boolean => typeof reply === "object" && reply !== null && (reply as { preparing?: unknown }).preparing === true;
const queued = (reply: unknown): boolean => typeof reply === "object" && reply !== null && (reply as { delivery?: unknown }).delivery === "queued";
const clarifyOf = (reply: unknown): { kind: string; prompt: string; suggest: string | null; discuss: boolean; check: string } | null => {
  const c = typeof reply === "object" && reply !== null ? (reply as { clarify?: unknown }).clarify : null;
  if (typeof c !== "object" || c === null) return null;
  const { kind, prompt, suggest, discuss, check } = c as { kind?: unknown; prompt?: unknown; suggest?: unknown; discuss?: unknown; check?: unknown };
  if (typeof kind !== "string" || typeof prompt !== "string" || typeof check !== "string") return null;
  return { kind, prompt: plain(prompt), suggest: typeof suggest === "string" ? suggest : null, discuss: discuss === true, check };
};
const askOf = (reply: unknown): string | null => {
  const ask = typeof reply === "object" && reply !== null ? (reply as { ask?: unknown }).ask : null;
  return typeof ask === "string" ? ask : null;
};

export function createBoardStore(options: BoardStoreOptions): BoardStore {
  const now = options.now ?? Date.now;
  const listeners = new Set<() => void>();
  let state = initialState();
  let es: EventSourceLike | null = null;
  let silence: ReturnType<typeof setTimeout> | null = null;
  let heardAt = 0;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let backoff = BACKOFF_START_MS;
  let running = false;
  let generation = 0;
  let session = 0;
  let startup: AbortController | null = null;
  const seq: Record<SnapshotKey, number> = { flow: 0, usage: 0, models: 0, layouts: 0 };
  let modelsSeen = "";
  let modelsRetryAt: number | null = null;
  let flowWatchers = 0;
  let triageTop = -1;
  let triageSvc: string | null = null;
  let flowSigSeen = "";
  let ackSeq = 0;
  const runAcks = new Map<string, { state: RunView["state"]; n: number }>();
  let flowLoad: { controller: AbortController; force: boolean } | null = null;
  let queuedFlow: FlowRefresh | null = null;
  let releaseOnFreshFlow = false;
  let layoutsRetry: ReturnType<typeof setTimeout> | null = null;
  let flowPoll: ReturnType<typeof setInterval> | null = null;
  const visible = options.visible ?? (() => true);
  let layoutsFailures = 0;
  let layoutsRead = 0;

  const undo = new UndoQueue({
    windowMs: () => (state.board?.service.undoSecs || DEFAULT_UNDO_SECS) * 1000,
  });

  const swipes = new UndoQueue({ windowMs: () => Math.max(5, state.board?.service.undoSecs || DEFAULT_UNDO_SECS) * 1000 });
  const swipeErrors = new Map<string, string>();
  const landing = new Map<string, { timer: ReturnType<typeof setTimeout>; landed: (b: BoardState) => boolean; swipe?: string }>();
  function swipedIssues() {
    const ids = new Set(swipes.entries().map(entry => entry.key));
    for (const { swipe } of landing.values()) if (swipe !== undefined) ids.add(swipe);
    return ids;
  }
  const showSwipes = () => set({
    swipes: [...swipes.entries(), ...Array.from(swipeErrors, ([key, error]) => ({ key, error }))],
    swipedIssues: swipedIssues(),
  });
  swipes.subscribe(showSwipes);

  function clearSwipes() {
    swipeErrors.clear();
    swipes.clear();
    showSwipes();
  }

  let knownNewIssues: Set<string> | null = null;
  const liveNewSet = new Set<string>();

  function trackNewIssues(board: BoardState): Partial<BoardStoreState> {
    const ids = [...board.newIssues, ...board.dismissedIssues].map((i) => i.id);
    if (!knownNewIssues) {
      knownNewIssues = new Set(ids);
      return {};
    }
    let added = false;
    for (const id of ids) {
      if (!knownNewIssues.has(id)) {
        knownNewIssues.add(id);
        liveNewSet.add(id);
        added = true;
      }
    }
    return added ? { liveNewIssues: [...liveNewSet] } : {};
  }

  function unbusy(keys: readonly string[]): Partial<BoardStoreState> {
    if (!keys.length) return {};
    for (const k of keys) {
      clearTimeout(landing.get(k)?.timer);
      landing.delete(k);
    }
    return { issueBusy: state.issueBusy.filter((k) => !keys.includes(k)), swipedIssues: swipedIssues() };
  }

  function landedIn(board: BoardState): string[] {
    return [...landing].filter(([, l]) => l.landed(board)).map(([k]) => k);
  }

  function set(patch: Partial<BoardStoreState>): void {
    state = { ...state, ...patch };
    for (const listener of [...listeners]) listener();
  }

  const waiting = new Map<string, { id: string; inst: string; kind: SendKind; text: string; edited?: boolean; confirm?: boolean }>();
  const clarifyNotices = new Map<string, number>();
  const settled = new Map<string, CardSend>();
  const drafts = new Map<string, string>();
  const draftAbout = new Map<string, string>();
  const draftModes = new Map<string, DraftMode>();
  const asksHere = new Map<string, Set<string>>();
  let noticeSeq = 0;
  const fading = new Map<number, ReturnType<typeof setTimeout>>();
  const holding = new Set<number>();

  function sendsNow(): CardSend[] {
    const live = undo.entries().flatMap((entry): CardSend[] => {
      const meta = waiting.get(entry.key);
      if (!meta) return [];
      const phase: SendPhase = entry.sending ? "sending" : "waiting";
      return [{ key: entry.key, ...meta, phase, ms: entry.ms, until: entry.until, error: null }];
    });
    return [...live, ...[...settled.values()].filter((s) => !waiting.has(s.key))];
  }

  function notify(tone: Notice["tone"], text: string, lead = text, own = false): number {
    if (tone === "fail") {
      const id = ++noticeSeq;
      set({ notices: [{ id, tone, text }, ...state.notices] });
      return id;
    }
    const newest = state.notices.find((n) => n.tone === "done");
    const again = !own && newest !== undefined && newest.said === text && ![...clarifyNotices.values()].includes(newest.id);
    const id = again ? newest.id : ++noticeSeq;
    const times = again ? (newest.times ?? 1) + 1 : 1;
    const shown = times > 1 ? `${text} (${times})` : text;
    const done = [{ id, tone, text: shown, lead, seq: ++noticeSeq, said: text, times }, ...state.notices.filter((n) => n.tone === "done" && n.id !== id)];
    while (done.length > DONE_NOTICES_SHOWN) {
      const free = done.findLastIndex((n) => !holding.has(n.id));
      const [old] = done.splice(free < 0 ? -1 : free, 1);
      stopFade(old!.id);
      holding.delete(old!.id);
    }
    set({ notices: [...done, ...state.notices.filter((n) => n.tone === "fail")] });
    if (!holding.has(id)) fadeLater(id);
    return id;
  }

  function stopFade(id: number): void {
    clearTimeout(fading.get(id));
    fading.delete(id);
  }

  function fadeLater(id: number): void {
    stopFade(id);
    fading.set(
      id,
      setTimeout(() => {
        fading.delete(id);
        dropNotice(id);
      }, DONE_NOTICE_MS),
    );
  }

  function dropNotice(id: number): void {
    stopFade(id);
    holding.delete(id);
    if (state.notices.some((n) => n.id === id)) set({ notices: state.notices.filter((n) => n.id !== id) });
  }

  function dropSuperseded(board: BoardState): void {
    for (const [key, meta] of waiting) {
      if (board.cards.some((c) => cardKey(c) === key)) continue;
      const replaced = board.cards.find((c) => c.id === meta.id);
      const moved = cardMovedNote(state.board?.cards.find((c) => cardKey(c) === key), replaced);
      undo.drop(key, moved ?? (replaced ? `${meta.id} was already resolved. Nothing was sent.` : `${meta.id} was resolved elsewhere. Nothing was sent.`));
    }
  }

  function pruneClarify(board: BoardState): readonly CardClarify[] | null {
    const kept = state.clarify.filter((c) => board.cards.some((card) => cardKey(card) === c.key && cardInstance(card) === c.inst));
    return kept.length === state.clarify.length ? null : kept;
  }

  function dropClarify(key: string): void {
    if (state.clarify.some((c) => c.key === key)) set({ clarify: state.clarify.filter((c) => c.key !== key) });
    dropClarifyNotice(key);
  }

  function dropClarifyNotice(key: string): void {
    const id = clarifyNotices.get(key);
    clarifyNotices.delete(key);
    if (id !== undefined && state.notices.some((n) => n.id === id)) dropNotice(id);
  }

  function pruneSettled(board: BoardState): boolean {
    let changed = false;
    for (const key of settled.keys()) {
      if (board.cards.some((c) => cardKey(c) === key)) continue;
      settled.delete(key);
      changed = true;
    }
    return changed;
  }

  undo.subscribe(() => {
    if (undo.entries() !== state.pending) set({ pending: undo.entries(), sends: sendsNow() });
  });

  function blockAuth(error: ApiError): void {
    running = false;
    generation += 1;
    cancelStartup();
    closeStream();
    clearRetry();
    stopFlowPoll();
    cancelFlow();
    seq.flow += 1;
    settled.clear();
    undo.clear();
    clearSwipes();
    for (const id of [...fading.keys()]) stopFade(id);
    holding.clear();
    set({ connection: "auth", flow: { ...state.flow, loading: false }, auth: error, retryAt: null, notices: [] });
  }

  function handleError(error: unknown): ApiError | null {
    if (!isApiError(error)) return null;
    if (error.kind === "auth") blockAuth(error);
    return error;
  }

  function closeStream(): void {
    clearSilence();
    if (es) {
      es.onerror = null;
      es.close();
      es = null;
    }
  }

  function clearSilence(): void {
    if (silence !== null) {
      clearTimeout(silence);
      silence = null;
    }
  }

  function heard(source: EventSourceLike): void {
    if (!running || es !== source) return;
    heardAt = now();
    clearSilence();
    silence = setTimeout(() => {
      silence = null;
      drop(source);
    }, STREAM_SILENCE_MS);
  }

  function drop(source: EventSourceLike): void {
    if (es !== source) return;
    closeStream();
    if (!running) return;
    const mine = generation;
    goOffline();
    if (mine !== generation) return;
    if (options.loopback) scheduleReconnect();
    else void probe(mine);
  }

  function olderThanShown(board: BoardState): boolean {
    const shown = state.board;
    return shown !== null && shown.service?.modelsSession === board.service?.modelsSession && board.rev < shown.rev;
  }

  function stopFlowPoll(): void {
    if (flowPoll !== null) {
      clearInterval(flowPoll);
      flowPoll = null;
    }
  }

  function clearRetry(): void {
    if (retryTimer !== null) {
      clearTimeout(retryTimer);
      retryTimer = null;
    }
  }

  function scheduleReconnect(): void {
    if (!running || retryTimer !== null) return;
    const wait = backoff;
    backoff = Math.min(backoff * 2, BACKOFF_MAX_MS);
    set({ retryAt: now() + wait });
    retryTimer = setTimeout(() => {
      retryTimer = null;
      connect();
    }, wait);
  }

  function goOffline(): void {
    set({ connection: "offline", offlineSince: state.offlineSince ?? now() });
    for (const entry of swipes.entries()) swipes.drop(entry.key, "Disconnected before sending.");
  }

  async function probe(mine: number): Promise<void> {
    try {
      const board = plainFields(await options.api.state({ signal: AbortSignal.timeout(PROBE_TIMEOUT_MS) }));
      if (mine !== generation) return;
      if (running && !olderThanShown(board)) set({ board, boardAt: now(), ...trackNewIssues(board) });
    } catch (error) {
      if (mine !== generation) return;
      handleError(error);
    }
    if (mine === generation) scheduleReconnect();
  }

  function cancelStartup(): void {
    startup?.abort();
    startup = null;
  }

  async function firstSnapshot(): Promise<void> {
    const attempt = generation;
    const mine = new AbortController();
    startup = mine;
    try {
      const board = plainFields(await options.api.state({ signal: mine.signal }));
      if (startup === mine && running && state.board === null) set({ board, boardAt: now(), ...trackNewIssues(board) });
    } catch (error) {
      if (startup === mine && attempt === generation) handleError(error);
    } finally {
      if (startup === mine) startup = null;
    }
  }

  function onState(source: EventSourceLike, event: MessageEvent<string>): void {
    if (!running || es !== source) return;
    heard(source);
    let board: BoardState;
    try {
      board = plainFields(JSON.parse(event.data) as BoardState);
    } catch {
      return;
    }
    cancelStartup();
    backoff = BACKOFF_START_MS;
    const wasLive = state.connection === "live";
    if (olderThanShown(board)) {
      set({ connection: "live", offlineSince: null, retryAt: null });
      if (!wasLive) refreshAll();
      return;
    }
    const revChanged = state.board?.rev !== board.rev;
    const modelsKey = `${board.service?.modelsSession ?? ""}|${board.service?.modelsRev ?? ""}|${board.service?.t3?.connected === true}`;
    const modelsMoved = modelsKey !== modelsSeen;
    modelsSeen = modelsKey;
    const modelsDue = modelsRetryAt !== null && now() >= modelsRetryAt && board.service?.t3?.connected === true && !state.models.loading;
    const svc = board.service?.modelsSession ?? "";
    if (svc !== triageSvc) {
      triageSvc = svc;
      triageTop = triageSeq(board.flowTriage);
    } else triageTop = Math.max(triageTop, triageSeq(board.flowTriage));
    const sig = flowSig(board);
    const sigMoved = sig !== flowSigSeen;
    flowSigSeen = sig;
    dropSuperseded(board);
    const pruned = pruneSettled(board);
    const clarify = pruneClarify(board);
    if (clarify) for (const key of [...clarifyNotices.keys()]) if (!clarify.some((c) => c.key === key)) dropClarifyNotice(key);
    set({
      ...(clarify ? { clarify } : {}),
      connection: "live",
      board,
      boardAt: now(),
      ...trackNewIssues(board),
      offlineSince: null,
      retryAt: null,
      ...(pruned ? { sends: sendsNow() } : {}),
      ...(landing.size ? unbusy(landedIn(board)) : {}),
      triage: undefined,
    });
    if (wasLive && (modelsMoved || modelsDue)) void refreshModels();
    if (!wasLive) {
      refreshAll();
    } else if (board.flow ? revChanged : flowWatchers > 0 && sigMoved) {
      void refreshFlow();
    }
  }

  function refreshAll(): void {
    void refreshModels();
    void refreshFlow();
    void refreshUsage();
    if (!state.layouts.loading) void refreshLayouts();
  }

  function connect(): void {
    if (!running) return;
    generation += 1;
    clearRetry();
    closeStream();
    const source = options.eventSource(EVENTS_PATH);
    es = source;
    source.addEventListener("state", (event) => onState(source, event));
    source.addEventListener("ping", () => heard(source));
    source.onerror = () => drop(source);
    heard(source);
    if (state.retryAt !== null) set({ retryAt: null });
  }

  async function load<K extends SnapshotKey>(
    key: K,
    fetcher: () => Promise<NonNullable<BoardStoreState[K]["data"]>>,
    shape: (data: NonNullable<BoardStoreState[K]["data"]>) => NonNullable<BoardStoreState[K]["data"]> = (data) => data,
  ): Promise<boolean> {
    const mine = ++seq[key];
    const life = session;
    const current = () => mine === seq[key] && life === session;
    set({ [key]: { ...state[key], loading: true } } as Partial<BoardStoreState>);
    try {
      const data = await fetcher();
      if (!current()) return false;
      set({ [key]: { data: shape(data), at: now(), error: null, loading: false } } as Partial<BoardStoreState>);
      return true;
    } catch (error) {
      if (!current()) return false;
      const apiError = handleError(error);
      if (state.connection === "auth") return false;
      set({ [key]: { ...state[key], error: apiError ?? new ApiError("network", String(error)), loading: false } } as Partial<BoardStoreState>);
      return false;
    }
  }

  function cancelFlow(): void {
    flowLoad?.controller.abort();
    flowLoad = null;
    queuedFlow = null;
  }

  async function refreshFlow({ force = false }: FlowRefresh = {}): Promise<void> {
    if (state.connection === "auth") return;
    if (state.flowBusy || (flowLoad && !force)) {
      if (!queuedFlow?.force) queuedFlow = { force };
      return;
    }
    flowLoad?.controller.abort();
    const controller = new AbortController();
    const { signal } = controller;
    flowLoad = { controller, force };
    queuedFlow = null;
    const timer = setTimeout(() => controller.abort(new DOMException("The flow read timed out.", "TimeoutError")), FLOW_TIMEOUT_MS);
    try {
      const from = ackSeq;
      const armed = releaseOnFreshFlow;
      const fetchFlow = () => {
        signal.throwIfAborted();
        const request = options.api.flow({ signal }, force);
        const stopped = new Promise<never>((_, reject) => {
          signal.addEventListener("abort", () => reject(signal.reason), { once: true });
        });
        return Promise.race([request, stopped]).then(plainFields);
      };
      const fresh = await load("flow", fetchFlow, (v) => withAcks(v, v.stale ? -1 : from));
      if (flowLoad?.controller !== controller) return;
      if (fresh && !state.flow.data?.stale) {
        for (const [id, a] of runAcks) if (a.n <= from) runAcks.delete(id);
        if (from > state.flowSeen) set({ flowSeen: from });
        if (armed) {
          releaseOnFreshFlow = false;
          set({ flowEdits: state.flowEdits + 1 });
        }
      }
    } finally {
      clearTimeout(timer);
      if (flowLoad?.controller === controller) {
        flowLoad = null;
        if (queuedFlow) void refreshFlow(queuedFlow);
      }
    }
  }

  async function flowWrite<T extends FlowReply>(job: () => Promise<T>): Promise<T | null> {
    if (state.flowBusy) return null;
    set({ flowBusy: true });
    seq.flow += 1;
    if (flowLoad) {
      queuedFlow = { force: flowLoad.force || !!queuedFlow?.force };
      flowLoad.controller.abort();
      flowLoad = null;
    }
    try {
      const r = plainFields(await read(job));
      if (r?.flow) applyWrite(r.flow);
      else reconcile();
      return r;
    } catch (error) {
      reconcile();
      throw error;
    } finally {
      set({ flowBusy: false });
      if (queuedFlow) void refreshFlow(queuedFlow);
    }
  }

  function reconcile(): void {
    queuedFlow ??= {};
    releaseOnFreshFlow = true;
  }

  function applyWrite(f: FlowView): void {
    const old = state.flow.data;
    const kept = old ? { initiatives: old.initiatives, topBottleneck: old.topBottleneck, waitingByCause: old.waitingByCause } : {};
    set({ flow: { data: withAcks({ ...f, ...kept }, -1), at: now(), error: null, loading: !!queuedFlow }, flowEdits: state.flowEdits + 1 });
  }

  function refreshUsage(window: UsageWindow = state.usageWindow): Promise<void> {
    if (window !== state.usageWindow) set({ usageWindow: window });
    return load("usage", () => options.api.usageStats(window)).then(() => undefined);
  }

  function withAcks(v: FlowView, from: number): FlowView {
    const kept = [...runAcks].filter(([, a]) => a.n > from);
    if (!kept.length || !v.runs) return v;
    const by = new Map(kept);
    return { ...v, runs: v.runs.map((r) => (by.has(r.id) ? { ...r, state: by.get(r.id)!.state } : r)) };
  }


  let modelsLatest = 0;
  let modelsIdle: Promise<void> | null = null;
  let modelsWake: () => void = () => {};

  function refreshModels(): Promise<void> {
    const mine = ++modelsLatest;
    if (!modelsIdle) modelsIdle = new Promise((r) => (modelsWake = r));
    const idle = modelsIdle;
    void readModels().finally(() => {
      if (mine !== modelsLatest) return;
      modelsIdle = null;
      modelsWake();
    });
    return idle;
  }

  function modelsSettled(): Promise<void> {
    return modelsIdle ?? Promise.resolve();
  }

  function withKnown(data: ModelsView): ModelsView {
    const cur = state.models.data;
    if (!data.capabilitiesError || !cur) return data;
    const lists = cur as ModelsView & { providers?: unknown; knownProviders?: unknown };
    const known = lists.capabilitiesError ? lists.knownProviders : lists.providers;
    return Array.isArray(known) ? ({ ...data, knownProviders: known } as ModelsView) : data;
  }

  async function readModels(): Promise<void> {
    modelsRetryAt = null;
    const kept = state.models.data?.instanceLabels;
    await load("models", () =>
      options.api.models().then(plainFields).then((m) => withKnown(m.capabilitiesError && !Object.keys(m.instanceLabels ?? {}).length && kept ? { ...m, instanceLabels: kept } : m)),
    );
    const failed = state.models.error !== null || !!state.models.data?.capabilitiesError;
    modelsRetryAt = failed ? now() + MODELS_RETRY_MS : null;
  }

  function acceptModels(data: ModelsView): void {
    const cur = state.models.data;
    const older = cur && sessionOf(cur) === sessionOf(data) && typeof cur.modelsRev === "number" && typeof data.modelsRev === "number" && cur.modelsRev > data.modelsRev;
    if (!older) set({ models: { data: withKnown(data), at: now(), error: null, loading: false } });
  }

  function clearLayoutsRetry(): void {
    if (layoutsRetry !== null) clearTimeout(layoutsRetry);
    layoutsRetry = null;
  }

  async function refreshLayouts(): Promise<void> {
    clearLayoutsRetry();
    const mine = ++layoutsRead;
    const life = session;
    await load("layouts", () => options.layouts.list());
    if (mine !== layoutsRead || life !== session) return;
    if (state.layouts.error === null) {
      layoutsFailures = 0;
      return;
    }
    if (!running || state.connection === "auth" || state.layouts.data !== null || layoutsFailures >= LAYOUTS_RETRIES) return;
    layoutsFailures += 1;
    layoutsRetry = setTimeout(() => {
      layoutsRetry = null;
      if (running && life === session) void refreshLayouts();
    }, LAYOUTS_RETRY_MS * layoutsFailures);
  }

  function cardGuard(card: PlacedCard): () => string | null {
    const want = cardInstance(card);
    return () => {
      if (state.connection !== "live") return `${card.id} was not sent because the board is offline. Send it again after it reconnects.`;
      const current = state.board?.cards.find((c) => c.id === card.id);
      if (!current || cardInstance(current) !== want) return cardMovedNote(card, current) ?? `${card.id} was already resolved. Nothing was sent.`;
      return null;
    };
  }

  function sendLater(card: PlacedCard, kind: SendKind, text: string, run: () => Promise<unknown>, confirm = false): Promise<UndoOutcome> | null {
    const key = cardKey(card);
    if (state.connection === "auth" || undo.has(key)) return null;
    const who = card.label ?? card.id;
    const label = kind === "dismiss" ? `Dismissing ${card.id}` : kind === "discuss" ? `Asking ${who} \u201c${text}\u201d` : `Sending \u201c${text}\u201d to ${who}`;
    settled.delete(key);
    waiting.set(key, { id: card.id, inst: cardInstance(card), kind, text, confirm });
    const outcome = undo.schedule({ key, label, guard: cardGuard(card), run });
    if (!outcome) {
      waiting.delete(key);
      return null;
    }
    return outcome.then((o) => {
      const meta = waiting.get(key);
      waiting.delete(key);
      if (o.status === "failed") handleError(o.error);
      if (meta && state.connection !== "auth") settle(key, meta, o, noticeName(card));
      set({ sends: sendsNow() });
      return o;
    });
  }

  function noticeName(card: PlacedCard): string {
    return (card.ticket && card.label) || card.id;
  }

  function settle(key: string, meta: { id: string; inst: string; kind: SendKind; text: string; edited?: boolean }, o: UndoOutcome, name: string): void {
    const reply = meta.kind === "answer" ? ` Your reply was \u201c${meta.text}\u201d.` : meta.kind === "discuss" ? ` Your question was \u201c${meta.text}\u201d.` : "";
    const present = state.board?.cards.some((c) => cardKey(c) === key) ?? false;
    const clarify = o.status === "sent" && meta.kind === "answer" ? clarifyOf(o.value) : null;
    const draft = drafts.get(key);
    if (clarify) {
      const kept = present && !meta.edited && (draft === undefined || draft.trim() === meta.text);
      if (kept) set({ clarify: [...state.clarify.filter((c) => c.key !== key), { key, id: meta.id, inst: meta.inst, text: meta.text, ...clarify }] });
      if (kept) {
        dropClarifyNotice(key);
        clarifyNotices.set(key, notify("done", `${name} stays open: ${clarify.prompt}`, `${name} stays open:`, true));
      }
      else notify("done", `${name} stays open: nothing was answered.`, `${name} stays open:`);
    } else if (o.status === "sent") {
      dropClarify(key);
      const asked = meta.kind === "discuss" || keptOpen(o.value);
      const launching = !asked && preparing(o.value);
      if (present && !asked && !launching) settled.set(key, { key, ...meta, phase: "sent", ms: 0, until: 0, error: null });
      const ask = askOf(o.value);
      if (ask) asksHere.set(key, new Set(asksHere.get(key)).add(ask));
      if (meta.kind !== "dismiss" && drafts.get(key)?.trim() === meta.text) {
        drafts.delete(key);
        draftAbout.delete(key);
        draftModes.delete(key);
      }
      if (meta.kind === "dismiss") notify("done", `${name} dismissed.`);
      else if (meta.kind === "discuss") notify("done", `${name} asked: ${meta.text}`, `${name} asked:`);
      else if (asked && commented(o.value)) {
        const how = queued(o.value) ? "is queued for the ticket" : "went to the ticket";
        notify("done", `${name} stays open: your reply ${how} as a comment, not an answer yet.`, `${name} stays open:`);
      }
      else if (asked) notify("done", `${name} stays open: your reply reads as a question, so the ticket answers on the card.`, `${name} stays open:`);
      else if (launching) notify("done", `${name} stays open: its fix thread is still preparing, and inspan links it once ready.`, `${name} stays open:`);
      else notify("done", `${name} answered: ${meta.text}`, `${name} answered:`);
    } else if (o.status === "failed") {
      const error = isApiError(o.error) ? o.error.message : String(o.error);
      if (present) settled.set(key, { key, ...meta, phase: "failed", ms: 0, until: 0, error });
      notify("fail", `${meta.id}: ${error.replace(/\.+$/, "")}.${reply}`);
    } else if (o.status === "skipped") {
      notify("fail", `${o.reason}${reply}`);
    }
  }

  async function read<T>(fetcher: () => Promise<T>): Promise<T> {
    try {
      return await fetcher();
    } catch (error) {
      handleError(error);
      throw error;
    }
  }

  const readPlain = <T>(fetcher: () => Promise<T>): Promise<T> => read(() => fetcher().then(plainFields));

  async function cardCall(card: PlacedCard, what: string, call: () => Promise<unknown>): Promise<boolean> {
    try {
      await read(call);
      return true;
    } catch (error) {
      const why = isApiError(error) ? error.message : String(error);
      notify("fail", `${card.id}: could not ${what} it: ${why.replace(/\.+$/, "")}.`);
      return false;
    }
  }

  async function owner<T>(fetcher: () => Promise<T>): Promise<T> {
    try {
      return await fetcher();
    } catch (error) {
      if (isApiError(error) && error.kind === "auth" && sessionRefused(error)) blockAuth(error);
      throw error;
    }
  }

  async function sendIssue(a: IssueAction): Promise<void> {
    const key = `${a.kind}:${a.id}`;
    if (state.issueBusy.includes(key)) return;
    set({ issueBusy: [...state.issueBusy, key] });
    const landed = issueLanded(a, state.board);
    try {
      await read(async () => {
        const r = a.confirm ? await options.api.newIssue(a.id, a.kind, a.confirm) : await options.api.newIssue(a.id, a.kind);
        if (a.kind === "launch" && r?.ok === false) throw new Error(`${r.error || "The launch failed"}${r.card ? ` (card ${r.card})` : ""}`);
      });
    } catch (error) {
      set(unbusy([key]));
      throw error;
    }
    if (!running || (state.board && landed(state.board))) return set(unbusy([key]));
    landing.set(key, {
      timer: setTimeout(() => set(unbusy([key])), ISSUE_LAND_MS),
      landed,
      swipe: swipes.has(a.id) ? a.id : undefined,
    });
  }

  const signalOf = (signal?: AbortSignal) => (signal ? { signal } : undefined);

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    start() {
      if (running || state.connection === "auth") return;
      running = true;
      set({ connection: state.board ? "offline" : "connecting" });
      connect();
      flowPoll ??= setInterval(() => {
        if (state.connection === "live" && (state.board?.flow || flowWatchers > 0) && visible() && !flowLoad) void refreshFlow();
      }, FLOW_POLL_MS);
      if (state.board === null) void firstSnapshot();
      if (state.layouts.data === null) void refreshLayouts();
    },
    stop() {
      running = false;
      generation += 1;
      session += 1;
      cancelFlow();
      for (const key of Object.keys(seq) as SnapshotKey[]) {
        if (state[key].loading) set({ [key]: { ...state[key], loading: false } } as Partial<BoardStoreState>);
      }
      cancelStartup();
      closeStream();
      clearRetry();
      clearLayoutsRetry();
      stopFlowPoll();
      if (landing.size) set(unbusy([...landing.keys()]));
      settled.clear();
      undo.clear();
      clearSwipes();
    },
    reconnect() {
      if (!running) return;
      if (es && state.connection === "live" && now() - heardAt < STREAM_SILENCE_MS) return;
      backoff = BACKOFF_START_MS;
      const mine = generation;
      if (state.connection === "live") goOffline();
      if (mine === generation) connect();
    },
    networkLost() {
      if (es) drop(es);
    },
    refreshFlow,
    refreshUsage,
    refreshModels,
    modelsSettled,
    acceptModels,
    watchFlow() {
      flowWatchers += 1;
      if (flowWatchers === 1 && state.connection === "live" && !state.board?.flow) void refreshFlow();
      let on = true;
      return () => {
        if (on) flowWatchers -= 1;
        on = false;
      };
    },
    async runAction(id, act) {
      const r = await readPlain(() => options.api.runAction(id, act));
      const saved = r?.run?.state;
      const flow = state.flow.data;
      const n = ++ackSeq;
      if (saved === "active" || saved === "paused" || saved === "cancelled" || saved === "done") {
        runAcks.set(id, { state: saved, n });
        if (flow?.runs) set({ flow: { ...state.flow, data: { ...flow, runs: flow.runs.map((x) => (x.id === id ? { ...x, state: saved } : x)) } } });
      }
      set({ flowAck: n });
      void refreshFlow();
      return r;
    },
    async startTriage() {
      const svc = triageSvc;
      const r = await readPlain(() => options.api.startTriage());
      const n = triageSeq(r);
      if (svc === triageSvc && n > triageTop) {
        triageTop = n;
        set({ triage: r });
      }
      return r;
    },
    async applyTriage(id, pick) {
      const r = await flowWrite(() => options.api.applyTriage(id, pick));
      if (!r) throw new Error("Another graph change is still saving.");
      if (r.triage !== undefined && triageId(activeTriage(state)) === id) set({ triage: r.triage });
      return r;
    },
    async dismissTriage(id, pick) {
      const r = await readPlain(() => options.api.dismissTriage(id, pick));
      if (triageId(activeTriage(state)) === id) set({ triage: r?.dismissed ? null : (r?.triage ?? null) });
      return r;
    },
    async syncLinks() {
      const r = await flowWrite(() => options.api.syncLinks());
      if (!r) throw new Error("Another graph change is still saving.");
      return r;
    },
    editEdge: (edit) => flowWrite(() => options.api.editEdge(edit)),
    editIssue: (edit) => flowWrite(() => options.api.editIssue(edit)),
    optIn: (issue, on) => flowWrite(() => options.api.optIn(issue, on)),
    bulkFlow: (args) => flowWrite(() => options.api.bulkFlow(args)),
    runPreview: (ask) => readPlain(() => options.api.runPreview(ask)),
    closeEmptyOffer: (card, membership) => read(() => options.api.closeEmptyOffer(card, membership)),
    async runStart(ask) {
      try {
        return await readPlain(() => options.api.runStart(ask));
      } finally {
        void refreshFlow();
      }
    },
    refreshLayouts,
    async decideException(card, decision) {
      const live = state.board?.cards.find((c) => cardKey(c) === cardKey(card));
      if (state.connection !== "live" || !card.exception || live?.exception?.request !== card.exception.request) {
        throw new Error("This request is no longer current. Check the board again.");
      }
      const uncertain = () => {
        const message = decision === "push"
          ? "GitHub push unconfirmed. Check the remote branch before continuing."
          : "Decision unconfirmed. Check the requesting thread before trying again.";
        notify("fail", message);
        return message;
      };
      let result: ExceptionResult;
      try {
        result = await owner(() => options.api.decideException(card, decision));
      } catch (error) {
        if (isApiError(error) && (error.kind === "network" || error.kind === "parse" || error.status >= 500)) return uncertain();
        throw error;
      }
      if (result?.request !== card.exception.request || result.status === "unconfirmed") return uncertain();
      const expected = { approved: "approve", denied: "deny", pushed: "push", unchanged: "push", rejected: "push", stopped: "push" };
      if (expected[result.status] !== decision) return uncertain();
      const messages = {
        approved: "Approved once.",
        denied: "Exception denied.",
        pushed: "GitHub push confirmed.",
        unchanged: "The branch already pointed to the reviewed commit. Inspan made no update.",
        rejected: `Push rejected. ${result.detail ?? "Check the remote branch and repository rules."}`,
        stopped: `Push stopped before sending. ${result.detail ?? "Check the branch and login."}`,
      };
      const message = messages[result.status];
      notify(result.status === "stopped" || result.status === "rejected" ? "fail" : "done", message);
      return message;
    },
    answerCard: (card, text, confirm) =>
      sendLater(card, "answer", text, () => options.api.answerCard(card, confirm === undefined ? { text } : { text, decision: true, check: confirm }), confirm !== undefined),
    discussCard: (card, text, confirm) =>
      sendLater(card, "discuss", text, () => options.api.discussCard(card, confirm === undefined ? { text } : { text, check: confirm }), confirm !== undefined),
    dismissCard: (card) => sendLater(card, "dismiss", "", () => options.api.dismissCard(card)),
    async snoozeCard(card, until, readyWhen) {
      const key = cardKey(card);
      if (state.snoozeBusy.includes(key)) return false;
      set({ snoozeBusy: [...state.snoozeBusy, key] });
      try {
        return await cardCall(card, "snooze", () => options.api.snoozeCard(card, new Date(until).toISOString(), readyWhen?.trim() || null));
      } finally {
        set({ snoozeBusy: state.snoozeBusy.filter((k) => k !== key) });
      }
    },
    async wakeCard(card) {
      let woke = true;
      const ok = await cardCall(card, "wake", async () => (woke = (await options.api.wakeCard(card))?.woke !== false));
      return ok ? (woke ? "woke" : "awake") : null;
    },
    undo: (key) => undo.cancel(key),
    dismissNotice: dropNotice,
    holdNotice(id, held) {
      if (held) {
        holding.add(id);
        stopFade(id);
        return;
      }
      holding.delete(id);
      if (state.notices.some((n) => n.id === id && n.tone === "done")) fadeLater(id);
    },
    draft: (key) => drafts.get(key) ?? "",
    setDraft(key, value, about, mode) {
      if (state.clarify.some((c) => c.key === key && c.text !== value.trim())) dropClarify(key);
      const pending = waiting.get(key);
      if (pending && pending.text !== value.trim()) {
        pending.edited = true;
        if (pending.confirm) undo.cancel(key);
      }
      if (about) draftAbout.set(key, about);
      if (mode) draftModes.set(key, mode);
      if (value) drafts.set(key, value);
      else {
        drafts.delete(key);
        draftAbout.delete(key);
        draftModes.delete(key);
      }
    },
    draftMode: (key) => draftModes.get(key) ?? "reply",
    askedHere: (key) => asksHere.get(key) ?? new Set(),
    hasDrafts: () => drafts.size > 0,
    keptDrafts() {
      const live = new Set(state.board?.cards.map(cardKey) ?? []);
      return [...drafts]
        .filter(([key]) => !live.has(key))
        .map(([key, text]) => ({ key, id: key.split("\u0000")[0] ?? key, text, about: draftAbout.get(key) ?? "" }));
    },
    openThread(href) {
      if (!options.loopback || state.board?.service.openLinks === "tab" || !T3_THREAD.test(href)) return false;
      void options.api.openLink(href).then(
        (r) => r.opened === true,
        () => false,
      ).then((opened) => {
        if (!opened) window.open(href, "_blank", "noopener,noreferrer");
      });
      return true;
    },
    readMessage: (handle) => read(() => options.api.message(handle)),
    readPlan: (id) => read(() => options.api.plan(id)),
    putContext: (id, body) => read(() => options.api.putContext(id, body)),
    deleteContext: (id) => read(() => options.api.deleteContext(id)),
    ticketAction: (a) =>
      read(async (): Promise<LaunchReply | null> => {
        switch (a.kind) {
          case "retry":
          case "drop":
            return plainFields(await options.api.pendingLaunch(a.label, a.kind, a.launchId));
          case "close":
            await options.api.closeTicket(a.thread);
            return null;
          case "settle":
          case "restore":
            await options.api.settleTicket(a.thread, a.kind === "settle");
            return null;
          default:
            await options.api.pauseLink(a.thread, a.kind === "pause");
            return null;
        }
      }),
    archiveAction: (a) =>
      read(() => (a.kind === "settleDone" ? options.api.settleDone() : options.api.settleAsk(a.id, a.kind === "settleAsk"))),
    async issueAction(a) {
      if (swipes.has(a.id)) throw new Error("A swipe is pending for this report. Use Undo or wait for it to finish.");
      return sendIssue(a);
    },
    swipeIssue(issue, kind) {
      const { id } = issue;
      if (swipes.has(id) || ["launch", "dismiss", "restore"].some(k => state.issueBusy.includes(k + ":" + id))) return null;
      const target = swipeTarget(issue);
      const confirm = kind === "launch" ? issueLaunchIdentity(issue) : undefined;
      const label = confirm && confirm.target.toLowerCase() !== `${issue.repo}#${issue.number}`.toLowerCase() ? confirm.target : issue.label;
      const guard = () => {
        if (state.connection !== "live" || !visible()) return "The board is no longer live and visible.";
        const rows = kind === "restore" ? state.board?.dismissedIssues : state.board?.newIssues;
        const row = rows?.find(i => i.id === id);
        if (!row || swipeTarget(row) !== target) return "The report changed. Check it again.";
        return null;
      };
      swipeErrors.delete(id);
      const result = swipes.schedule({ key: id, label: SWIPE_LABEL[kind] + " " + label, guard, run: () => sendIssue({ kind, id, confirm }) });
      return result?.then(outcome => {
        if (running && (outcome.status === "failed" || outcome.status === "skipped")) {
          const reason = outcome.status === "skipped" ? outcome.reason : outcome.error instanceof Error ? outcome.error.message : String(outcome.error);
          swipeErrors.set(id, label + " · " + reason);
          showSwipes();
        }
        return outcome;
      }) ?? null;
    },
    cancelSwipe(id) {
      if (!swipeErrors.delete(id)) return swipes.cancel(id);
      showSwipes();
      return true;
    },
    readCardContext: (id) => (options.loopback ? read(() => options.api.cardContext(id)) : Promise.resolve(null)),
    launch: (issues, modelOverrides) => readPlain(() => (modelOverrides ? options.api.launch(issues, modelOverrides) : options.api.launch(issues))),
    launchStatus: (id) => readPlain(() => options.api.launchStatus(id)),
    ask: (question) => read(() => options.api.ask(question)),
    voice: {
      status: () => read(() => options.api.voiceStatus()),
      ticket: () => read(() => options.api.voiceTicket()),
      transcribe: (body) => read(() => options.api.voiceTranscribe(body)),
      postProcess: (body, signal) => read(() => options.api.voicePostProcess(body, signal ? { signal } : undefined)),
    },
    settings: {
      putModel: (which, body) => readPlain(() => options.api.putModel(which, body)),
      clearModel: (which) => readPlain(() => options.api.clearModel(which)),
      putRepoModel: (...args) => owner(() => options.api.putRepoModel(...args).then(plainFields)),
      clearRepoModel: (...args) => owner(() => options.api.clearRepoModel(...args).then(plainFields)),
      putProjectModel: (...args) => owner(() => options.api.putProjectModel(...args).then(plainFields)),
      clearProjectModel: (...args) => owner(() => options.api.clearProjectModel(...args).then(plainFields)),
      get: (signal) => owner(() => options.api.settings(signalOf(signal))),
      save: (body) => owner(() => options.api.saveSettings(body)),
      pools: (signal) => owner(() => options.api.settingsPools(signalOf(signal))),
      workflow: (signal) => owner(() => options.api.workflow(signalOf(signal))),
      putWorkflowSlot: (slot, value) => owner(() => options.api.putWorkflowSlot(slot, value)),
      clearWorkflowSlot: (slot) => owner(() => options.api.clearWorkflowSlot(slot)),
      checkUpdate: () => owner(() => options.api.checkUpdate()),
      startUpdate: () => owner(() => options.api.startUpdate().then(plainFields)),
      dismissUpdateOffer: () => owner(() => options.api.dismissUpdateOffer()),
      updateRestart: (signal) => owner(() => options.api.updateRestart(signalOf(signal))),
      putRepoOverride: (slot, repo, value, rev, session) => owner(() => options.api.putRepoOverride(slot, repo, value, rev, session)),
      clearRepoOverride: (slot, repo, rev, session) => owner(() => options.api.clearRepoOverride(slot, repo, rev, session)),
      putWorkflowTier: (tier, value, rev, session) => owner(() => options.api.putWorkflowTier(tier, value, rev, session)),
      clearWorkflowTier: (tier, rev, session) => owner(() => options.api.clearWorkflowTier(tier, rev, session)),
      putRepoRole: (repo, role, value, rev, session) => owner(() => options.api.putRepoRole(repo, role, value, rev, session)),
      clearRepoRole: (repo, role, rev, session) => owner(() => options.api.clearRepoRole(repo, role, rev, session)),
      typesafeKey: (signal) => owner(() => options.api.typesafeKey(signalOf(signal))),
      putTypesafeKey: (key) => owner(() => options.api.putTypesafeKey(key)),
      clearTypesafeKey: () => owner(() => options.api.clearTypesafeKey()),
      testTypesafeKey: () => owner(() => options.api.testTypesafeKey()),
      components: (signal) => owner(() => options.api.components(signalOf(signal))),
      checkComponents: (signal) => owner(() => options.api.checkComponents(signalOf(signal))),
      manageDrawbar: (body) => owner(() => options.api.manageDrawbar(body)),
      updateInspan: (version, windowStart) => owner(() => options.api.updateInspan(version, windowStart).then(plainFields)),
      cancelInspan: (id) => owner(() => options.api.cancelInspan(id)),
      unridden: (signal) => owner(() => options.api.unridden(signalOf(signal))),
      installUnridden: (model, quant) => owner(() => options.api.installUnridden(model, quant)),
      cancelUnridden: (job) => owner(() => options.api.cancelUnridden(job)),
      activateUnridden: (model) => owner(() => options.api.activateUnridden(model)),
      removeUnriddenModel: (model) => owner(() => options.api.removeUnriddenModel(model)),
      removeUnridden: () => owner(() => options.api.removeUnridden()),
      unriddenWorker: (signal) => owner(() => options.api.unriddenWorker(signalOf(signal))),
      unriddenWorkerAct: (act) => owner(() => options.api.unriddenWorkerAct(act)),
      testUnridden: () => owner(() => options.api.testUnridden()),
    },
    layoutClient: options.layouts,
  };
}

function sessionRefused(error: ApiError): boolean {
  if (error.status === 401) return true;
  const data = error.data;
  return data !== null && typeof data === "object" && typeof (data as { auth?: unknown }).auth === "object" && (data as { auth?: unknown }).auth !== null;
}
