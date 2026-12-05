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
