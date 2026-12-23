import { vi } from "vitest";
import type { BoardApi } from "../api/board";

export function composerFakes(): Pick<BoardApi, "launch" | "launchStatus" | "ask" | "voiceStatus" | "voiceTicket" | "voiceTranscribe" | "voicePostProcess"> {
  return {
    launch: vi.fn(async () => ({ results: [] })),
    launchStatus: vi.fn(async () => ({ results: [] })),
    ask: vi.fn(async () => ({})),
    voiceStatus: vi.fn(async () => ({ available: false, reason: "no voice in tests" })),
    voiceTicket: vi.fn(async () => ({ ticket: "t1" })),
    voiceTranscribe: vi.fn(async () => ({ text: "" })),
    voicePostProcess: vi.fn(async () => ({ text: "" })),
  };
}

export function settingsFakes(): Pick<
  BoardApi,
  | "decideException"
  | "putModel"
  | "clearModel"
  | "putRepoModel"
  | "clearRepoModel"
  | "putProjectModel"
  | "clearProjectModel"
  | "settings"
  | "saveSettings"
  | "settingsPools"
  | "workflow"
  | "putWorkflowSlot"
  | "clearWorkflowSlot"
  | "putRepoOverride"
  | "clearRepoOverride"
  | "putWorkflowTier"
  | "clearWorkflowTier"
  | "putRepoRole"
  | "clearRepoRole"
  | "typesafeKey"
  | "putTypesafeKey"
  | "clearTypesafeKey"
  | "testTypesafeKey"
  | "components"
  | "checkComponents"
  | "manageDrawbar"
  | "updateInspan"
  | "cancelInspan"
  | "unridden"
  | "installUnridden"
  | "cancelUnridden"
  | "activateUnridden"
  | "removeUnriddenModel"
  | "removeUnridden"
  | "unriddenWorker"
  | "unriddenWorkerAct"
  | "testUnridden"
  | "checkUpdate"
  | "startUpdate"
  | "dismissUpdateOffer"
  | "updateRestart"
> {
  return {
    decideException: vi.fn<BoardApi["decideException"]>(async (card, decision) => {
      const result = { push: "pushed", approve: "approved", deny: "denied" } as const;
      return { request: card.exception!.request, status: result[decision] };
    }),
    putModel: vi.fn(async () => ({})),
    clearModel: vi.fn(async () => ({})),
    putRepoModel: vi.fn(async () => ({})),
    clearRepoModel: vi.fn(async () => ({})),
    putProjectModel: vi.fn(async () => ({})),
    clearProjectModel: vi.fn(async () => ({})),
    settings: vi.fn(() => new Promise<never>(() => {})),
    saveSettings: vi.fn(async () => ({ revision: "r2", restart: null, warnings: [] })),
    settingsPools: vi.fn(async () => ({ pools: [] })),
    workflow: vi.fn(async () => ({})),
    putWorkflowSlot: vi.fn(async () => ({})),
    clearWorkflowSlot: vi.fn(async () => ({})),
    checkUpdate: vi.fn(async () => ({})),
    startUpdate: vi.fn(() => new Promise<never>(() => {})),
    dismissUpdateOffer: vi.fn(async () => ({})),
    updateRestart: vi.fn(() => new Promise<never>(() => {})),
    putRepoOverride: vi.fn(async () => ({})),
    clearRepoOverride: vi.fn(async () => ({})),
    putWorkflowTier: vi.fn(async () => ({})),
    clearWorkflowTier: vi.fn(async () => ({})),
    putRepoRole: vi.fn(async () => ({})),
    clearRepoRole: vi.fn(async () => ({})),
    typesafeKey: vi.fn(async () => ({ state: "notSet" as const, source: null, editable: true, enabled: false, problem: null })),
    putTypesafeKey: vi.fn(async () => ({ state: "set" as const, source: "managed" as const, editable: true, enabled: false, problem: null })),
    clearTypesafeKey: vi.fn(async () => ({ state: "notSet" as const, source: null, editable: true, enabled: false, problem: null })),
    testTypesafeKey: vi.fn(async () => ({ ok: false, code: "disabled", message: "TypeSafe is not enabled (typesafe.enabled is false)", model: null, latencyMs: 0 })),
    components: vi.fn(() => new Promise<never>(() => {})),
    checkComponents: vi.fn(() => new Promise<never>(() => {})),
    manageDrawbar: vi.fn(() => new Promise<never>(() => {})),
    updateInspan: vi.fn(() => new Promise<never>(() => {})),
    cancelInspan: vi.fn(async () => ({})),
    unridden: vi.fn(() => new Promise<never>(() => {})),
    installUnridden: vi.fn(() => new Promise<never>(() => {})),
    cancelUnridden: vi.fn(() => new Promise<never>(() => {})),
    activateUnridden: vi.fn(() => new Promise<never>(() => {})),
    removeUnriddenModel: vi.fn(() => new Promise<never>(() => {})),
    removeUnridden: vi.fn(() => new Promise<never>(() => {})),
    unriddenWorker: vi.fn(() => new Promise<never>(() => {})),
    unriddenWorkerAct: vi.fn(() => new Promise<never>(() => {})),
    testUnridden: vi.fn(() => new Promise<never>(() => {})),
  };
}
