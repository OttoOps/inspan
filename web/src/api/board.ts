import type { BoardState } from "./generated/BoardState";
import type { ContextBody } from "./generated/ContextBody";
import type { ContextDeleted } from "./generated/ContextDeleted";
import type { ContextSaved } from "./generated/ContextSaved";
import type { FlowView } from "./generated/FlowView";
import type { PlacedCard } from "./generated/PlacedCard";
import type { UsageStats } from "./generated/UsageStats";
import type { JsonValue } from "./generated/serde_json/JsonValue";
import type { HttpClient, RequestOptions } from "./http";

export const OPEN_TIMEOUT_MS = 3000;

export type UsageWindow = "1h" | "24h" | "7d" | "all";

export interface CardReply {
  text: string;
}

export function cardInstance(card: Pick<PlacedCard, "at" | "ticket" | "handle" | "token">): string {
  return [card.at, card.ticket ?? "", card.handle ?? "", card.token].join("|");
}

export interface CardMessage {
  body: string;
  from?: string;
}

export interface CardContext {
  thread?: string | null;
  message?: string | null;
}

export function cardKey(card: Pick<PlacedCard, "id" | "at" | "ticket" | "handle" | "token">): string {
  return `${card.id}\u0000${cardInstance(card)}`;
}

export type LaunchStep = "retry" | "drop";

export interface LaunchReply {
  launch?: { ok?: boolean; error?: string | null } | null;
}

export type IssueStep = "launch" | "dismiss" | "restore";

export interface IssueReply {
  ok?: boolean;
  error?: string | null;
  card?: string | null;
}

export type RunAct = "pause" | "resume" | "cancel";

export interface RunOptOut {
  issue: string;
  status: string;
  error?: string | null;
}

export interface RunReply {
  run?: { id?: string; state?: string } | null;
  optOut?: RunOptOut[] | null;
}

export interface TriagePick {
  changeIds?: string[];
  all?: boolean;
  replaceParent?: boolean;
}

export interface TriageApplyReply {
  ok?: boolean;
  applied?: number;
  alreadySet?: number;
  failed?: number;
  triage?: JsonValue;
  flow?: FlowView | null;
  refreshError?: string | null;
}

export interface TriageDismissReply {
  dismissed?: boolean;
  triage?: JsonValue;
}

export interface ModelsView {
  modelsRev?: number;
  instanceLabels?: Record<string, string> | null;
  sharedInstanceNames?: string[] | null;
  capabilitiesError?: string | null;
}

export interface BoardApi {
  state(options?: RequestOptions): Promise<BoardState>;
  flow(options?: RequestOptions): Promise<FlowView>;
  usageStats(window?: UsageWindow, options?: RequestOptions): Promise<UsageStats>;
  models(options?: RequestOptions): Promise<ModelsView>;
  runAction(id: string, act: RunAct): Promise<RunReply>;
  startTriage(): Promise<JsonValue>;
  applyTriage(id: string, pick: TriagePick): Promise<TriageApplyReply>;
  dismissTriage(id: string, pick: TriagePick): Promise<TriageDismissReply>;
  answerCard(card: PlacedCard, reply: CardReply): Promise<unknown>;
  dismissCard(card: PlacedCard): Promise<unknown>;
  message(handle: string, options?: RequestOptions): Promise<CardMessage>;
  cardContext(id: string, options?: RequestOptions): Promise<CardContext>;
  openLink(link: string): Promise<{ opened?: boolean }>;
  pauseLink(thread: string, paused: boolean): Promise<unknown>;
  closeTicket(thread: string): Promise<unknown>;
  settleTicket(thread: string, settled: boolean): Promise<unknown>;
  pendingLaunch(label: string, step: LaunchStep, launchId: string): Promise<LaunchReply>;
  newIssue(id: string, step: IssueStep): Promise<IssueReply>;
  putContext(id: string, body: ContextBody): Promise<ContextSaved>;
  deleteContext(id: string): Promise<ContextDeleted>;
}

export function createBoardApi(http: HttpClient): BoardApi {
  const cardPath = (id: string, action: "answer" | "dismiss") => `/api/cards/${encodeURIComponent(id)}/${action}`;
  const contextPath = (id: string) => `/api/contexts/${encodeURIComponent(id)}`;
  return {
    state: (options) => http.get<BoardState>("/api/state", options),
    flow: (options) => http.get<FlowView>("/api/flow", options),
    usageStats: (window = "24h", options) =>
      http.get<UsageStats>(`/api/usage-stats?window=${encodeURIComponent(window)}`, options),
    models: (options) => http.get<ModelsView>("/api/models", options),
    runAction: (id, act) => http.request<RunReply>("POST", `/api/flow/runs/${encodeURIComponent(id)}/${act}`, { body: {} }),
    startTriage: () => http.request<JsonValue>("POST", "/api/flow/triage", { body: {} }),
    applyTriage: (id, pick) => http.request<TriageApplyReply>("POST", `/api/flow/triage/${encodeURIComponent(id)}/apply`, { body: pick }),
    dismissTriage: (id, pick) => http.request<TriageDismissReply>("POST", `/api/flow/triage/${encodeURIComponent(id)}/dismiss`, { body: pick }),
    answerCard: (card, reply) =>
      http.request("POST", cardPath(card.id, "answer"), { body: { text: reply.text, at: card.at, token: card.token } }),
    dismissCard: (card) => http.request("POST", cardPath(card.id, "dismiss"), { body: { at: card.at, token: card.token } }),
    message: (handle, options) => http.get<CardMessage>(`/api/msg/${encodeURIComponent(handle)}`, options),
    cardContext: (id, options) => http.get<CardContext>(`/api/cards/${encodeURIComponent(id)}/context`, options),
    openLink: (link) => http.request("POST", "/api/open", { body: { link }, signal: AbortSignal.timeout(OPEN_TIMEOUT_MS) }),
    pauseLink: (thread, paused) => http.request("POST", `/api/links/${encodeURIComponent(thread)}/${paused ? "pause" : "resume"}`, { body: {} }),
    closeTicket: (thread) => http.request("POST", `/api/tickets/${encodeURIComponent(thread)}/close`, { body: {} }),
    settleTicket: (thread, settled) => http.request("POST", `/api/tickets/${encodeURIComponent(thread)}/${settled ? "settle" : "restore"}`, { body: {} }),
    pendingLaunch: (label, step, launchId) =>
      http.request("POST", `/api/pending/${encodeURIComponent(label)}/${step}`, { body: { launchId } }),
    newIssue: (id, step) => http.request<IssueReply>("POST", `/api/new-issues/${encodeURIComponent(id)}/${step}`, { body: {} }),
    putContext: (id, body) => http.request<ContextSaved>("PUT", contextPath(id), { body }),
    deleteContext: (id) => http.request<ContextDeleted>("DELETE", contextPath(id)),
  };
}
