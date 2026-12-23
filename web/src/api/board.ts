import type { BoardState } from "./generated/BoardState";
import type { BulkFlowArgs } from "./generated/BulkFlowArgs";
import type { BulkFlowResponse } from "./generated/BulkFlowResponse";
import type { SplitPlan } from "./generated/SplitPlan";
import type { ContextBody } from "./generated/ContextBody";
import type { ContextDeleted } from "./generated/ContextDeleted";
import type { ContextSaved } from "./generated/ContextSaved";
import type { FlowView } from "./generated/FlowView";
import type { LaunchOverrides } from "./generated/LaunchOverrides";
import type { MapPreview } from "./generated/MapPreview";
import type { NewIssueView } from "./generated/NewIssueView";
import type { PlacedCard } from "./generated/PlacedCard";
import type { RestartView } from "./generated/RestartView";
import type { Saved } from "./generated/Saved";
import type { SettingsBody } from "./generated/SettingsBody";
import type { SettingsView } from "./generated/SettingsView";
import type { TypesafeKeyStatus } from "./generated/TypesafeKeyStatus";
import type { TypesafeKeyTest } from "./generated/TypesafeKeyTest";
import type { Components } from "./generated/Components";
import type { DrawbarReview } from "./generated/DrawbarReview";
import type { UnriddenStatus } from "./generated/UnriddenStatus";
import type { UnriddenTest } from "./generated/UnriddenTest";
import type { UnriddenWorker } from "./generated/UnriddenWorker";
import type { RunEntry } from "./generated/RunEntry";
import type { RunIssue } from "./generated/RunIssue";
import type { RunTarget } from "./generated/RunTarget";
import type { UpdateStarted } from "./generated/UpdateStarted";
import type { UsageStats } from "./generated/UsageStats";
import type { VoiceStatus } from "./generated/VoiceStatus";
import type { JsonValue } from "./generated/serde_json/JsonValue";
import type { HttpClient, RequestOptions } from "./http";

export const OPEN_TIMEOUT_MS = 3000;
export const SNOOZE_TIMEOUT_MS = 15_000;

export type UsageWindow = "1h" | "24h" | "7d" | "all";

export interface CardReply {
  text: string;
  decision?: boolean;
  check?: string;
}

export function cardInstance(card: Pick<PlacedCard, "at" | "ticket" | "handle" | "token">): string {
  return [card.at, card.ticket ?? "", card.handle ?? "", card.token].join("|");
}

export const decisionOf = (token: string) => token.split(".")[0];

export function cardMovedNote(was: Pick<PlacedCard, "id" | "at" | "ticket" | "token"> | undefined, now: Pick<PlacedCard, "at" | "ticket" | "token"> | undefined): string | null {
  if (!was || !now || now.at !== was.at || now.ticket === was.ticket || decisionOf(now.token) !== decisionOf(was.token)) return null;
  return `${was.id} moved to another ticket before it was sent. Nothing was sent.`;
}

export interface CardMessage {
  body: string;
  from?: string;
  planText?: string;
}

export interface CardContext {
  handle?: string | null;
  thread?: string | null;
  message?: string | null;
}

export function cardKey(card: Pick<PlacedCard, "id" | "at" | "ticket" | "handle" | "token">): string {
  return `${card.id}\u0000${cardInstance(card)}`;
}

export function cardThread(card: Pick<PlacedCard, "ticket" | "exception">): string | null {
  return card.exception?.ticket ?? card.exception?.thread ?? card.ticket;
}

export function heldThread(card: PlacedCard): string | null {
  if (card.resolved) return null;
  return card.kind === "gate" || card.kind === "blocker" || card.kind === "exception" ? cardThread(card) : null;
}

export type LaunchStep = "retry" | "drop";

export interface LaunchReply {
  dropped?: unknown;
  launch?: { ok?: boolean; error?: string | null } | null;
}

export function launchAgainFailed(label: string, r: LaunchReply | null): string | null {
  if (!r?.launch || r.launch.ok !== false) return null;
  const why = r.launch.error || "no reason given";
  return r.dropped ? `Dropped ${label}, but launching it again failed: ${why}` : `Could not launch ${label} again: ${why}`;
}

export type IssueStep = "launch" | "dismiss" | "restore";

export interface IssueLaunchConfirm {
  target?: string;
  nodeId?: string | null;
  relaunch?: boolean;
}

export function issueLaunchIdentity(i: NewIssueView) {
  const target = i.github?.repo != null && i.github.number != null ? i.github : i;
  return { target: `${target.repo}#${target.number}`, nodeId: i.github?.nodeId ?? null };
}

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

export interface FlowReply {
  ok?: boolean;
  flow?: FlowView | null;
  refreshError?: string | null;
}

export interface SyncLinkError {
  from: string;
  to: string;
  kind?: string;
  message: string;
  permission?: boolean;
  conflict?: boolean;
  existingParent?: string | null;
}

export interface SyncReply extends FlowReply {
  total?: number;
  synced?: number;
  alreadyLinked?: number;
  failed?: number;
  errors?: SyncLinkError[];
}

export interface EdgeEdit {
  action: "add" | "confirm" | "remove" | "dismiss" | "restore";
  from: string;
  to: string;
  kind: string;
  replaceParent?: boolean;
}

export interface EdgeReply extends FlowReply {
  action?: string;
  kind?: string;
  error?: string | null;
  permission?: boolean;
  conflict?: boolean;
  existingParent?: string | null;
}

export interface IssueEdit {
  issue: string;
  track?: string | null;
  priority?: string | null;
}

export interface IssueEditReply extends FlowReply {
  track?: string | null;
  priority?: string | null;
  errors?: { message?: string }[];
}

export interface OptInReply extends FlowReply {
  label?: string;
  status?: string;
  error?: string | null;
  permission?: boolean;
}

export type RunAsk = (
  | { lane: string }
  | { epic: string; membership?: string; project?: string; card?: string; at?: string; token?: string }
) & { slots: number };

export type GraphRunTarget = Exclude<RunTarget, { kind: "map" }>;

export interface RunPreview {
  target?: RunTarget;
  slots: number;
  free: number;
  optIn: RunIssue[];
  start: RunEntry[];
  wait: RunEntry[];
  skipped: RunEntry[];
}

export type FlowRunPreview = RunPreview | MapPreview;

export function isMapPreview(p: FlowRunPreview): p is MapPreview {
  return p.target?.kind === "jiraMap" || "membership" in p;
}

export interface RunStartReply {
  run?: { id?: string; members?: unknown[]; jira?: unknown[] } | null;
  optIn?: { issue?: string; status?: string; error?: string | null }[] | null;
  preview?: FlowRunPreview | null;
  pick?: unknown;
  reused?: boolean;
}

export interface PoolHealth {
  instanceId: string;
  model?: string | null;
  effort?: string | null;
  status?: string | null;
  reason?: string | null;
  reserve?: number | null;
  usageLeft?: number | null;
  usageResetsAt?: string | null;
  usageResetsAtLocal?: string | null;
  limitedUntil?: string | null;
  limitedUntilLocal?: string | null;
}

export interface ModelChoice {
  mode?: string | null;
  pool?: string | null;
  mixed?: boolean | null;
  instanceId?: string | null;
  provider?: string | null;
  model?: string | null;
  effort?: string | null;
  source?: string | null;
  error?: string | null;
  status?: string | null;
  usageLeft?: number | null;
  usageResetsAt?: string | null;
  usageResetsAtLocal?: string | null;
  limitedUntil?: string | null;
  limitedUntilLocal?: string | null;
  members?: PoolHealth[] | null;
  reserve?: number | null;
}

export interface RepoOverride extends ModelChoice {
  projectId: string;
  title: string;
  repo?: string | null;
}

export interface ProjectRemote {
  host?: string | null;
  path?: string | null;
  port?: number | null;
}

export interface T3Project {
  id: string;
  title?: string | null;
  remote?: ProjectRemote | null;
  githubRepo?: string | null;
}

export interface Trackers {
  jira?: Record<string, string> | null;
  jiraSites?: Record<string, string> | null;
  hosts?: Record<string, string> | null;
}

export interface ModelsView {
  modelsRev?: number;
  modelsSession?: string | null;
  instanceLabels?: Record<string, string> | null;
  sharedInstanceNames?: string[] | null;
  capabilitiesError?: string | null;
  ticket?: ModelChoice | null;
  worker?: ModelChoice | null;
  ask?: ModelChoice | null;
  askLocal?: boolean;
  repoOverrides?: RepoOverride[] | null;
  workerRepoOverrides?: RepoOverride[] | null;
  projects?: T3Project[] | null;
  projectsError?: string | null;
  trackers?: Trackers | null;
  launchOverrides?: LaunchOverrides | null;
}

export type ModelSlot = "ticket" | "worker" | "ask";

export type LaunchOverrideRole = "ticket" | "worker";

export interface ModelSettingBody {
  mode: "model" | "pool";
  provider?: string;
  model?: string;
  effort?: string;
  pool?: string;
}

export const WORKFLOW_SLOTS = ["review", "reviewer", "reviewArgs", "passes", "credentials", "delivery"] as const;
export type WorkflowSlot = (typeof WORKFLOW_SLOTS)[number];

export interface PoolsReply {
  pools: JsonValue;
}

export type LaunchModel = { mode: "inherit" } | { mode: "pool"; pool: string } | { mode: "model"; provider: string; model: string; effort?: string };

export interface ModelOverrides {
  ticket?: LaunchModel;
  worker?: LaunchModel;
}

export type LaunchItem = string | { issue: string; project?: string; answer?: string; suggestion?: string; modelOverrides?: ModelOverrides };

export interface LaunchOption {
  issue: string;
  project: string;
  title?: string | null;
}

export interface Launched {
  ok?: boolean;
  issue?: string;
  label?: string | null;
  link?: string | null;
  error?: string | null;
  card?: string | null;
  model?: string | null;
  effort?: string | null;
  instanceId?: string | null;
  modelSource?: string | null;
  pool?: string | null;
  resolved?: string | null;
  resolution?: string | null;
  clientRequestId?: string | null;
  epicRun?: { card?: string | null; preview?: unknown; run?: string | null; unread?: string | null } | null;
  issueStatus?: { set?: boolean; reason?: string; message?: string; status?: string | null } | null;
}

export interface LaunchResult extends Launched {
  issue: string;
  pending?: boolean;
  resolve?: string | null;
  slot?: number | null;
  question?: string | null;
  options?: LaunchOption[] | null;
  suggested?: string | null;
  suggestion?: string | null;
  launches?: Launched[] | null;
}

export interface LaunchResults {
  results: LaunchResult[];
}

export interface AskReply {
  id?: string;
}

export interface VoiceTicket {
  ticket: string;
  expiresAt?: string;
}

export interface VoiceText {
  text?: string | null;
}

export type ExceptionChoice = "approve" | "deny" | "push";
export interface ExceptionResult {
  request: string;
  status: "approved" | "denied" | "pushed" | "unchanged" | "rejected" | "stopped" | "unconfirmed";
  detail?: string | null;
}

export type DrawbarRequest =
  | { operation: "preview"; version: string }
  | { operation: "apply" | "cancel"; id: string }
  | { operation: "automatic"; enabled: boolean };

export interface BoardApi {
  state(options?: RequestOptions): Promise<BoardState>;
  flow(options?: RequestOptions, refresh?: boolean): Promise<FlowView>;
  usageStats(window?: UsageWindow, options?: RequestOptions): Promise<UsageStats>;
  models(options?: RequestOptions): Promise<ModelsView>;
  runAction(id: string, act: RunAct): Promise<RunReply>;
  startTriage(): Promise<JsonValue>;
  applyTriage(id: string, pick: TriagePick): Promise<TriageApplyReply>;
  dismissTriage(id: string, pick: TriagePick): Promise<TriageDismissReply>;
  syncLinks(): Promise<SyncReply>;
  editEdge(edit: EdgeEdit): Promise<EdgeReply>;
  editIssue(edit: IssueEdit): Promise<IssueEditReply>;
  optIn(issue: string, on: boolean): Promise<OptInReply>;
  bulkFlow(args: BulkFlowArgs): Promise<BulkFlowResponse>;
  runPreview(ask: RunAsk): Promise<FlowRunPreview>;
  runStart(ask: RunAsk): Promise<RunStartReply>;
  closeEmptyOffer(card: Pick<PlacedCard, "id" | "at" | "token">, membership: string): Promise<unknown>;
  answerCard(card: PlacedCard, reply: CardReply): Promise<unknown>;
  decideException(card: PlacedCard, decision: ExceptionChoice): Promise<ExceptionResult>;
  discussCard(card: PlacedCard, reply: CardReply): Promise<unknown>;
  dismissCard(card: PlacedCard): Promise<unknown>;
  snoozeCard(card: PlacedCard, until: string, readyWhen: string | null): Promise<unknown>;
  wakeCard(card: PlacedCard): Promise<{ woke?: boolean }>;
  message(handle: string, options?: RequestOptions): Promise<CardMessage>;
  cardContext(id: string, options?: RequestOptions): Promise<CardContext>;
  plan(id: string, options?: RequestOptions): Promise<SplitPlan>;
  openLink(link: string): Promise<{ opened?: boolean }>;
  pauseLink(thread: string, paused: boolean): Promise<unknown>;
  closeTicket(thread: string): Promise<unknown>;
  settleTicket(thread: string, settled: boolean): Promise<unknown>;
  settleAsk(id: string, settled: boolean): Promise<unknown>;
  settleDone(): Promise<unknown>;
  pendingLaunch(label: string, step: LaunchStep, launchId: string): Promise<LaunchReply>;
  newIssue(id: string, step: IssueStep, confirm?: IssueLaunchConfirm): Promise<IssueReply>;
  putContext(id: string, body: ContextBody): Promise<ContextSaved>;
  deleteContext(id: string): Promise<ContextDeleted>;
  launch(issues: LaunchItem[], modelOverrides?: ModelOverrides): Promise<LaunchResults>;
  launchStatus(id: string, options?: RequestOptions): Promise<LaunchResults>;
  ask(question: string): Promise<AskReply>;
  voiceStatus(options?: RequestOptions): Promise<VoiceStatus>;
  voiceTicket(): Promise<VoiceTicket>;
  voiceTranscribe(body: Uint8Array): Promise<VoiceText>;
  voicePostProcess(body: unknown, options?: RequestOptions): Promise<VoiceText>;
  putModel(which: ModelSlot, body: ModelSettingBody): Promise<JsonValue>;
  clearModel(which: "worker"): Promise<JsonValue>;
  putRepoModel(role: LaunchOverrideRole, repo: string, value: ModelSettingBody, rev: number, session: string | null): Promise<ModelsView>;
  clearRepoModel(role: LaunchOverrideRole, repo: string, rev: number, session: string | null): Promise<ModelsView>;
  putProjectModel(role: LaunchOverrideRole, project: string, value: ModelSettingBody, rev: number, session: string | null): Promise<ModelsView>;
  clearProjectModel(role: LaunchOverrideRole, project: string, rev: number, session: string | null): Promise<ModelsView>;
  settings(options?: RequestOptions): Promise<SettingsView>;
  saveSettings(body: SettingsBody): Promise<Saved>;
  settingsPools(options?: RequestOptions): Promise<PoolsReply>;
  workflow(options?: RequestOptions): Promise<JsonValue>;
  putWorkflowSlot(slot: WorkflowSlot, value: JsonValue): Promise<JsonValue>;
  clearWorkflowSlot(slot: WorkflowSlot): Promise<JsonValue>;
  checkUpdate(): Promise<unknown>;
  startUpdate(): Promise<UpdateStarted>;
  dismissUpdateOffer(): Promise<unknown>;
  updateRestart(options?: RequestOptions): Promise<RestartView>;
  putRepoOverride(slot: WorkflowSlot, repo: string, value: JsonValue, rev: number, session: string | null): Promise<JsonValue>;
  clearRepoOverride(slot: WorkflowSlot, repo: string, rev: number, session: string | null): Promise<JsonValue>;
  putWorkflowTier(tier: string, value: JsonValue, rev: number, session: string | null): Promise<JsonValue>;
  clearWorkflowTier(tier: string, rev: number, session: string | null): Promise<JsonValue>;
  putRepoRole(repo: string, role: string, value: JsonValue, rev: number, session: string | null): Promise<JsonValue>;
  clearRepoRole(repo: string, role: string, rev: number, session: string | null): Promise<JsonValue>;
  typesafeKey(options?: RequestOptions): Promise<TypesafeKeyStatus>;
  putTypesafeKey(key: string): Promise<TypesafeKeyStatus>;
  clearTypesafeKey(): Promise<TypesafeKeyStatus>;
  testTypesafeKey(): Promise<TypesafeKeyTest>;
  components(options?: RequestOptions): Promise<Components>;
  checkComponents(options?: RequestOptions): Promise<Components>;
  manageDrawbar(request: DrawbarRequest): Promise<DrawbarReview | null>;
  updateInspan(version: string, windowStart?: string): Promise<UpdateStarted>;
  cancelInspan(id: string): Promise<unknown>;
  unridden(options?: RequestOptions): Promise<UnriddenStatus>;
  installUnridden(model: string, quant?: string): Promise<UnriddenStatus>;
  cancelUnridden(job: string): Promise<UnriddenStatus>;
  activateUnridden(model: string): Promise<UnriddenStatus>;
  removeUnriddenModel(model: string): Promise<UnriddenStatus>;
  removeUnridden(): Promise<UnriddenStatus>;
  unriddenWorker(options?: RequestOptions): Promise<UnriddenWorker>;
  unriddenWorkerAct(act: "start" | "stop" | "unload"): Promise<UnriddenWorker>;
  testUnridden(): Promise<UnriddenTest>;
}

export function createBoardApi(http: HttpClient): BoardApi {
  const cardPath = (id: string, action: "answer" | "discuss" | "dismiss" | "snooze" | "wake" | "exception" | "close-empty-offer") => `/api/cards/${encodeURIComponent(id)}/${action}`;
  const contextPath = (id: string) => `/api/contexts/${encodeURIComponent(id)}`;
  return {
    state: (options) => http.get<BoardState>("/api/state", options),
    flow: (options, refresh) => http.get<FlowView>(refresh ? "/api/flow?refresh=1" : "/api/flow", options),
    usageStats: (window = "24h", options) =>
      http.get<UsageStats>(`/api/usage-stats?window=${encodeURIComponent(window)}`, options),
    models: (options) => http.get<ModelsView>("/api/models", options),
    runAction: (id, act) => http.request<RunReply>("POST", `/api/flow/runs/${encodeURIComponent(id)}/${act}`, { body: {} }),
    startTriage: () => http.request<JsonValue>("POST", "/api/flow/triage", { body: {} }),
    applyTriage: (id, pick) => http.request<TriageApplyReply>("POST", `/api/flow/triage/${encodeURIComponent(id)}/apply`, { body: pick }),
    dismissTriage: (id, pick) => http.request<TriageDismissReply>("POST", `/api/flow/triage/${encodeURIComponent(id)}/dismiss`, { body: pick }),
    syncLinks: () => http.request<SyncReply>("POST", "/api/flow/sync-links", { body: {} }),
    editEdge: (edit) => http.request<EdgeReply>("POST", "/api/flow/edge", { body: edit }),
    editIssue: (edit) => http.request<IssueEditReply>("POST", "/api/flow/issue", { body: edit }),
    optIn: (issue, on) => http.request<OptInReply>("POST", "/api/flow/opt-in", { body: { issue, on } }),
    bulkFlow: (args) => http.request<BulkFlowResponse>("POST", "/api/flow/bulk", { body: args }),
    runPreview: (ask) => http.request<FlowRunPreview>("POST", "/api/flow/runs/preview", { body: ask }),
    closeEmptyOffer: (card, membership) =>
      http.request("POST", cardPath(card.id, "close-empty-offer"), { body: { at: card.at, token: card.token, membership } }),
    runStart: (ask) => http.request<RunStartReply>("POST", "/api/flow/runs", { body: ask }),
    decideException: (card, decision) =>
      http.request("POST", cardPath(card.id, "exception"), { body: { at: card.at, token: card.token, request: card.exception?.request, decision } }),
    answerCard: (card, reply) =>
      http.request("POST", cardPath(card.id, "answer"), { body: { text: reply.text, ...(reply.decision ? { decision: true, check: reply.check } : {}), at: card.at, token: card.token } }),
    discussCard: (card, reply) =>
      http.request("POST", cardPath(card.id, "discuss"), { body: { text: reply.text, ...(reply.check ? { check: reply.check } : {}), at: card.at, token: card.token } }),
    dismissCard: (card) => http.request("POST", cardPath(card.id, "dismiss"), { body: { at: card.at, token: card.token } }),
    snoozeCard: (card, until, readyWhen) =>
      http.request("POST", cardPath(card.id, "snooze"), { body: { until, ...(readyWhen ? { readyWhen } : {}), at: card.at, token: card.token }, signal: AbortSignal.timeout(SNOOZE_TIMEOUT_MS) }),
    wakeCard: (card) => http.request<{ woke?: boolean }>("POST", cardPath(card.id, "wake"), { body: { at: card.at, token: card.token }, signal: AbortSignal.timeout(SNOOZE_TIMEOUT_MS) }),
    message: (handle, options) => http.get<CardMessage>(`/api/msg/${encodeURIComponent(handle)}`, options),
    cardContext: (id, options) => http.get<CardContext>(`/api/cards/${encodeURIComponent(id)}/context`, options),
    plan: (id, options) => http.get<SplitPlan>(`/api/plans/${encodeURIComponent(id)}`, options),
    openLink: (link) => http.request("POST", "/api/open", { body: { link }, signal: AbortSignal.timeout(OPEN_TIMEOUT_MS) }),
    pauseLink: (thread, paused) => http.request("POST", `/api/links/${encodeURIComponent(thread)}/${paused ? "pause" : "resume"}`, { body: {} }),
    closeTicket: (thread) => http.request("POST", `/api/tickets/${encodeURIComponent(thread)}/close`, { body: {} }),
    settleTicket: (thread, settled) => http.request("POST", `/api/tickets/${encodeURIComponent(thread)}/${settled ? "settle" : "restore"}`, { body: {} }),
    settleAsk: (id, settled) => http.request("POST", `/api/asks/${encodeURIComponent(id)}/${settled ? "settle" : "restore"}`, { body: {} }),
    settleDone: () => http.request("POST", "/api/settle-done", { body: {} }),
    pendingLaunch: (label, step, launchId) =>
      http.request("POST", `/api/pending/${encodeURIComponent(label)}/${step}`, { body: { launchId } }),
    newIssue: (id, step, confirm) => http.request<IssueReply>("POST", `/api/new-issues/${encodeURIComponent(id)}/${step}`, { body: confirm ?? {} }),
    putContext: (id, body) => http.request<ContextSaved>("PUT", contextPath(id), { body }),
    deleteContext: (id) => http.request<ContextDeleted>("DELETE", contextPath(id)),
    launch: (issues, modelOverrides) => http.request<LaunchResults>("POST", "/api/launch", { body: modelOverrides ? { issues, modelOverrides } : { issues } }),
    launchStatus: (id, options) => http.get<LaunchResults>(`/api/launch/${encodeURIComponent(id)}`, options),
    ask: (question) => http.request<AskReply>("POST", "/api/ask", { body: { question } }),
    voiceStatus: (options) => http.get<VoiceStatus>("/api/voice/status", options),
    voiceTicket: () => http.request<VoiceTicket>("POST", "/api/voice/stream-ticket", { body: {} }),
    voiceTranscribe: (body) => http.request<VoiceText>("POST", "/api/voice/transcribe", { bytes: body }),
    voicePostProcess: (body, options) => http.request<VoiceText>("POST", "/api/voice/post-process", { ...options, body }),
    putModel: (which, body) => http.request<JsonValue>("PUT", `/api/models/${which}`, { body }),
    clearModel: (which) => http.request<JsonValue>("DELETE", `/api/models/${which}`),
    putRepoModel: (role, repo, value, rev, session) => http.request<ModelsView>("PUT", `/api/models/repos/${role}`, { body: { repo, value, rev, ...(session === null ? {} : { session }) } }),
    clearRepoModel: (role, repo, rev, session) => http.request<ModelsView>("DELETE", `/api/models/repos/${role}`, { body: { repo, rev, ...(session === null ? {} : { session }) } }),
    putProjectModel: (role, project, value, rev, session) => http.request<ModelsView>("PUT", `/api/models/projects/${role}`, { body: { project, value, rev, ...(session === null ? {} : { session }) } }),
    clearProjectModel: (role, project, rev, session) => http.request<ModelsView>("DELETE", `/api/models/projects/${role}`, { body: { project, rev, ...(session === null ? {} : { session }) } }),
    settings: (options) => http.get<SettingsView>("/api/settings", options),
    saveSettings: (body) => http.request<Saved>("PUT", "/api/settings", { body }),
    settingsPools: (options) => http.get<PoolsReply>("/api/settings/pools", options),
    workflow: (options) => http.get<JsonValue>("/api/settings/workflow", options),
    putWorkflowSlot: (slot, value) => http.request<JsonValue>("PUT", `/api/settings/workflow/${slot}`, { body: { value } }),
    clearWorkflowSlot: (slot) => http.request<JsonValue>("DELETE", `/api/settings/workflow/${slot}`),
    checkUpdate: () => http.request("POST", "/api/update/check", { body: {} }),
    startUpdate: () => http.request<UpdateStarted>("POST", "/api/update", { body: {} }),
    dismissUpdateOffer: () => http.request("POST", "/api/update/offer/dismiss", { body: {} }),
    updateRestart: (options) => http.get<RestartView>("/api/update/restart", options),
    putRepoOverride: (slot, repo, value, rev, session) => http.request<JsonValue>("PUT", `/api/settings/workflow/repos/${slot}`, { body: { repo, value, rev, ...(session === null ? {} : { session }) } }),
    clearRepoOverride: (slot, repo, rev, session) => http.request<JsonValue>("DELETE", `/api/settings/workflow/repos/${slot}`, { body: { repo, rev, ...(session === null ? {} : { session }) } }),
    putWorkflowTier: (tier, value, rev, session) => http.request<JsonValue>("PUT", "/api/settings/workflow/tiers", { body: { tier, value, rev, ...(session === null ? {} : { session }) } }),
    clearWorkflowTier: (tier, rev, session) => http.request<JsonValue>("DELETE", "/api/settings/workflow/tiers", { body: { tier, rev, ...(session === null ? {} : { session }) } }),
    putRepoRole: (repo, role, value, rev, session) => http.request<JsonValue>("PUT", "/api/settings/workflow/repos/roles", { body: { repo, role, value, rev, ...(session === null ? {} : { session }) } }),
    clearRepoRole: (repo, role, rev, session) => http.request<JsonValue>("DELETE", "/api/settings/workflow/repos/roles", { body: { repo, role, rev, ...(session === null ? {} : { session }) } }),
    typesafeKey: (options) => http.get<TypesafeKeyStatus>("/api/settings/typesafe-key", options),
    putTypesafeKey: (key) => http.request<TypesafeKeyStatus>("PUT", "/api/settings/typesafe-key", { body: { key } }),
    clearTypesafeKey: () => http.request<TypesafeKeyStatus>("DELETE", "/api/settings/typesafe-key"),
    testTypesafeKey: () => http.request<TypesafeKeyTest>("POST", "/api/settings/typesafe-key/test"),
    components: (options) => http.get<Components>("/api/settings/components", options),
    checkComponents: (options) => http.request<Components>("POST", "/api/settings/components/check", { ...options, body: {} }),
    manageDrawbar: (body) => http.request<DrawbarReview | null>("POST", "/api/settings/components/drawbar", { body }),
    updateInspan: (version, windowStart) => http.request<UpdateStarted>("POST", "/api/settings/components/inspan", { body: { version, windowStart } }),
    cancelInspan: (id) => http.request("POST", "/api/settings/components/inspan/cancel", { body: { id } }),
    unridden: (options) => http.get<UnriddenStatus>("/api/settings/unridden", options),
    installUnridden: (model, quant) => http.request<UnriddenStatus>("POST", "/api/settings/unridden/install", { body: { model, quant } }),
    cancelUnridden: (job) => http.request<UnriddenStatus>("POST", "/api/settings/unridden/cancel", { body: { job } }),
    activateUnridden: (model) => http.request<UnriddenStatus>("PUT", "/api/settings/unridden/active", { body: { model } }),
    removeUnriddenModel: (model) => http.request<UnriddenStatus>("DELETE", `/api/settings/unridden/models/${encodeURIComponent(model)}`),
    removeUnridden: () => http.request<UnriddenStatus>("DELETE", "/api/settings/unridden"),
    unriddenWorker: (options) => http.get<UnriddenWorker>("/api/settings/unridden/worker", options),
    unriddenWorkerAct: (act) => http.request<UnriddenWorker>("POST", `/api/settings/unridden/worker/${act}`, { body: {} }),
    testUnridden: () => http.request<UnriddenTest>("POST", "/api/settings/unridden/test", { body: {} }),
  };
}
