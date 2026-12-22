import { describe, expect, it } from "vitest";
import type { Routing } from "../shell/routing";
import type { ModelsData } from "./models";
import { draftLine, launchLead, slotReadiness } from "./readiness";

const DATA: ModelsData = {
  instanceLabels: {
    "claude-1": "Claude Primary",
    "claude-2": "Claude Backup",
    "codex-1": "Codex",
  },
  providers: [
    { id: "claude-1", models: [{ id: "opus", efforts: ["low", "high"], defaultEffort: "high" }] },
    { id: "claude-2", models: [{ id: "sonnet", efforts: ["medium"] }] },
    { id: "codex-1", launchProblem: "Not signed in. Run codex login.", models: [{ id: "gpt", efforts: ["high"] }] },
  ],
  pools: [
    { name: "fast", mixed: false, driver: "claudeAgent", model: "opus", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-1" }, { instanceId: "claude-2" }] },
  ],
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "user", status: "ready", usageLeft: 64, reserve: 10 },
  worker: { mode: "pool", pool: "fast", source: "user" },
  ask: { mode: "model", instanceId: "claude-2", model: "sonnet", source: "board", status: "reserve", usageLeft: 7, reserve: 10 },
};

const ROUTING: Routing = {
  mode: "pool",
  pool: "fast",
  strategy: "round-robin",
  shareBasis: "picks",
  picks: 10,
  window: "24h",
  error: null,
  runningError: null,
  members: [
    { instanceId: "claude-1", name: "Claude Primary", status: "ready", share: 0.7, reason: "", running: 2, limitedUntil: null, limitedUntilLocal: null, limitReason: null, model: null, effort: null, reserve: 10, usageLeft: 64 },
    { instanceId: "claude-2", name: "Claude Backup", status: "reserve", share: 0.3, reason: "inside reserve", running: 1, limitedUntil: null, limitedUntilLocal: null, limitReason: null, model: null, effort: null, reserve: 10, usageLeft: 7 },
  ],
};

describe("slotReadiness", () => {
  it("reports ready with usage headroom, degraded pool pips, and at-reserve warning", () => {
    const t = slotReadiness(DATA, "ticket", ROUTING);
    expect(t).toMatchObject({ kind: "ready", mark: "pr-green", badge: "Ready", usageLeft: 64, reserve: 10, detail: "64% left" });

    const w = slotReadiness(DATA, "worker", ROUTING);
    expect(w).toMatchObject({ kind: "reserve", mark: "need", badge: "1 of 2 ready", isPool: true });
    expect(w.poolPips).toHaveLength(2);
    expect(w.poolPips[0]).toMatchObject({ name: "Claude Primary", kind: "ready", note: "64%" });
    expect(w.poolPips[1]).toMatchObject({ name: "Claude Backup", kind: "reserve", note: "7%" });

    const a = slotReadiness(DATA, "ask", ROUTING);
    expect(a).toMatchObject({ kind: "reserve", mark: "need", badge: "At reserve", usageLeft: 7, reserve: 10, detail: "7% left, 10% reserve" });
  });

  it("distinguishes unset, over limit, sign-in required, and broken error states", () => {
    expect(slotReadiness({}, "ticket")).toMatchObject({ kind: "unset", mark: "wait", badge: "Unset", answer: "Not set", detail: "No enabled instances" });
    expect(slotReadiness({ ...DATA, ticket: null }, "ticket")).toMatchObject({ kind: "unset", mark: "wait", badge: "Unset", detail: "Pick a model to run" });
    expect(slotReadiness({ ...DATA, worker: null }, "worker")).toMatchObject({ kind: "unset", mark: "wait", badge: "Unset", detail: "Uses workflow default" });
    expect(slotReadiness({ ...DATA, ticket: { mode: "pool", pool: "gone", source: "user", error: "unknown pool" } }, "ticket")).toMatchObject({
      kind: "broken",
      mark: "fail",
      badge: "Broken",
      cause: "unknown pool",
    });
    expect(slotReadiness({ ...DATA, ask: { mode: "model", instanceId: "codex-1", model: "gpt", source: "board" } }, "ask")).toMatchObject({
      kind: "broken",
      mark: "fail",
      badge: "Sign in",
      cause: "Not signed in. Run codex login",
    });
    expect(slotReadiness({ ...DATA, worker: { mode: "model", instanceId: "claude-2", model: "sonnet", source: "user", status: "limited", usageLeft: 0, reserve: 10 } }, "worker")).toMatchObject({
      kind: "limited",
      mark: "fail",
      badge: "Over limit",
      usageLeft: 0,
    });
  });

  it("summarizes the launch lead across all three jobs", () => {
    const items = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness(DATA, s, ROUTING));
    expect(launchLead(items, DATA)).toMatchObject({ tone: "need", headline: "1 ready · ", highlight: "2 at reserve" });

    const empty = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness({}, s));
    expect(launchLead(empty, {})).toMatchObject({ tone: "need", highlight: "No launch models set" });
  });

  it("formats unsaved draft summaries cleanly", () => {
    expect(draftLine(DATA, { mode: "model", provider: "claude-1", model: "opus", effort: "low", pool: "" })).toBe("Claude Primary · opus · low");
    expect(draftLine(DATA, { mode: "pool", provider: "", model: "", effort: "", pool: "fast" })).toBe("pool fast");
  });
});
