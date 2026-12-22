import { describe, expect, it } from "vitest";
import type { PoolHealth } from "../api/board";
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
  worker: {
    mode: "pool", pool: "fast", source: "user",
    members: [
      { instanceId: "claude-1", model: "opus", effort: "high", status: "ready", usageLeft: 64, reserve: 10 },
      { instanceId: "claude-2", model: "opus", effort: "high", status: "reserve", usageLeft: 7, reserve: 10 },
    ],
  },
  ask: { mode: "model", instanceId: "claude-2", model: "sonnet", source: "board", status: "reserve", usageLeft: 7, reserve: 10 },
};

const inPool = (...members: Partial<PoolHealth>[]): ModelsData => ({
  ...DATA,
  worker: { ...DATA.worker, members: members.map((m, i) => ({ instanceId: `claude-${i + 1}`, model: "opus", effort: "high", ...m })) },
});

describe("slotReadiness", () => {
  it("reports ready with usage headroom, degraded pool pips, and at-reserve warning", () => {
    const t = slotReadiness(DATA, "ticket");
    expect(t).toMatchObject({ kind: "ready", mark: "pr-green", badge: "Ready", usageLeft: 64, reserve: 10, detail: "64% left" });

    const w = slotReadiness(DATA, "worker");
    expect(w).toMatchObject({ kind: "reserve", mark: "need", badge: "1 of 2 ready", isPool: true });
    expect(w.poolPips).toHaveLength(2);
    expect(w.poolPips[0]).toMatchObject({ name: "Claude Primary", kind: "ready", note: "64%" });
    expect(w.poolPips[1]).toMatchObject({ name: "Claude Backup", kind: "reserve", note: "7%" });

    const a = slotReadiness(DATA, "ask");
    expect(a).toMatchObject({ kind: "reserve", mark: "need", badge: "At reserve", usageLeft: 7, reserve: 10, detail: "7% left, 10% reserve" });
  });

  it("distinguishes unset, over limit, sign-in required, and broken error states", () => {
    expect(slotReadiness({}, "ticket")).toMatchObject({ kind: "unset", mark: "need", badge: "Not set", detail: "" });
    expect(slotReadiness({ ...DATA, ticket: null }, "ticket")).toMatchObject({ kind: "unset", mark: "need", badge: "Not set", detail: "Pick a model to run" });
    expect(slotReadiness({ ...DATA, worker: null }, "worker")).toMatchObject({ kind: "unset", mark: "need", badge: "Not set", detail: "Uses the provider default" });
    expect(slotReadiness({ ...DATA, ticket: { mode: "pool", pool: "gone", source: "user", error: "unknown pool" } }, "ticket")).toMatchObject({
      kind: "broken",
      mark: "fail",
      badge: "Broken",
      cause: "unknown pool",
    });
    expect(slotReadiness({ ...DATA, ask: { mode: "model", instanceId: "codex-1", model: "gpt", source: "board" } }, "ask")).toMatchObject({
      kind: "broken",
      mark: "fail",
      badge: "Signed out",
      cause: "Not signed in. Run codex login",
    });
    expect(slotReadiness({ ...DATA, worker: { mode: "model", instanceId: "claude-2", model: "sonnet", source: "user", status: null, usageLeft: 0, reserve: 0 } }, "worker")).toMatchObject({
      kind: "limited",
      mark: "fail",
      badge: "Over limit",
      usageLeft: 0,
    });
  });

  it("says a pool cannot run once every member is out, since a pool never spends a reserve", () => {
    const worker = (a: string, b: string) => slotReadiness(inPool({ status: a }, { status: b }), "worker");
    expect(worker("reserve", "reserve")).toMatchObject({ kind: "broken", badge: "Cannot run", cause: "Every pool member is at its reserve" });
    expect(worker("limited", "limited")).toMatchObject({ kind: "limited", badge: "Over limit" });
    expect(worker("limited", "reserve")).toMatchObject({ kind: "broken", badge: "Cannot run", cause: "No pool member can run" });
  });

  it("counts only members known to be ready", () => {
    const worker = (a: string, b: string) => slotReadiness(inPool({ status: a }, { status: b }), "worker");
    expect(worker("ready", "limited")).toMatchObject({ kind: "reserve", badge: "1 of 2 ready" });
    expect(worker("ready", "unread")).toMatchObject({ kind: "ready", badge: "Ready" });
    expect(worker("unread", "reserve")).toMatchObject({ kind: "unknown", badge: "Usage unknown" });
    expect(worker("unknown", "limited")).toMatchObject({ kind: "unchecked", badge: "Not checked" });
    expect(slotReadiness({ ...DATA, worker: { mode: "pool", pool: "fast" } }, "worker")).toMatchObject({ kind: "unchecked", badge: "Not checked" });
  });

  it("names what holds each pool member back", () => {
    const notes = (...m: Partial<PoolHealth>[]) => slotReadiness(inPool(...m), "worker").poolPips.map((p) => p.note);
    expect(notes({ status: "disabled", reason: "does not list model opus" }, { status: "limited", limitedUntilLocal: "14:00 MST" })).toEqual(["Does not list model opus", "Resets 14:00"]);
    expect(notes({ status: "limited" }, { instanceId: "codex-1", status: "ready" })).toEqual(["No usage left", "Not signed in. Run codex login"]);
    expect(notes({ instanceId: "claude-9", status: "ready" })).toEqual(["Not enabled"]);
  });

  it("keeps two entries of one instance apart", () => {
    const w = slotReadiness(inPool({ status: "reserve" }, { instanceId: "claude-1", model: "sonnet", status: "ready" }), "worker");
    expect(w.badge).toBe("1 of 2 ready");
    expect(w.poolPips.map((p) => p.name)).toEqual(["Claude Primary opus", "Claude Primary sonnet"]);
    expect(new Set(w.poolPips.map((p) => p.id)).size).toBe(2);
  });

  it("says a direct model is over its limit when it has a limit or no usage left", () => {
    const ask = (m: object) => slotReadiness({ ...DATA, ask: { mode: "model", instanceId: "claude-2", model: "sonnet", status: null, reserve: 0, ...m } }, "ask");
    expect(ask({ usageLeft: 40, limitedUntilLocal: "14:00 MST" })).toMatchObject({ badge: "Over limit", cause: "Rate limited · Resets 14:00", usageLeft: 40 });
    expect(ask({ usageLeft: 0, usageResetsAtLocal: "2026-12-22 15:00 MST" })).toMatchObject({ badge: "Over limit", cause: "No usage left · Resets 2026-12-22 15:00" });
    expect(ask({ usageLeft: 0, usageResetsAt: new Date().toISOString() }).cause).toMatch(/^No usage left · Resets \d\d:\d\d$/);
    expect(ask({ usageLeft: null, reserve: 10 })).toMatchObject({ badge: "Usage unknown", detail: "Keeps 10% in reserve" });
    expect(ask({ usageLeft: null })).toMatchObject({ badge: "Ready", detail: "" });
  });

  it("calls only a sign-in problem signed out", () => {
    const badge = (launchProblem: string) =>
      slotReadiness({ ...DATA, providers: [{ id: "claude-1", launchProblem }] }, "ticket").badge;
    expect(badge("Not signed in")).toBe("Signed out");
    expect(badge("OAuth token has expired")).toBe("Signed out");
    expect(badge("401 Unauthorized")).toBe("Signed out");
    expect(badge("Run codex login.")).toBe("Signed out");
    expect(badge("over the token budget")).toBe("Cannot run");
    expect(badge("a dialog in the app needs an answer")).toBe("Cannot run");
  });

  it("never calls a job ready when its instance is off or T3 did not answer", () => {
    const gone = { ...DATA, ticket: { mode: "model", instanceId: "claude-9", model: "opus", source: "user" } };
    expect(slotReadiness(gone, "ticket")).toMatchObject({ kind: "broken", badge: "Not enabled", cause: "claude-9 is not enabled in T3" });
    const down = { ...DATA, providers: [], capabilitiesError: "T3 down" };
    const items = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness(down, s));
    expect(items.map((i) => i.badge)).toEqual(["Not checked", "Not checked", "Not checked"]);
    expect(launchLead(items, down)).toMatchObject({ tone: "fail", highlight: "T3 did not answer", tail: "" });

    const unread = { ...down, ticket: { ...DATA.ticket, error: "T3 capabilities unreachable: down" }, worker: { mode: "pool", pool: "gone", error: "no pool gone" } };
    const kept = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness(unread, s));
    expect(kept.map((i) => i.badge)).toEqual(["Not checked", "Broken", "Not checked"]);
    expect(launchLead(kept, unread)).toMatchObject({ highlight: "T3 did not answer", tail: " · 1 broken" });
  });

  it("summarizes the launch lead across all three jobs", () => {
    const items = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness(DATA, s));
    expect(launchLead(items, DATA)).toMatchObject({ tone: "need", headline: "All 3 can run · ", highlight: "1 at reserve" });

    const unsure = { ...DATA, worker: { mode: "pool", pool: "fast" }, ask: DATA.ticket };
    const some = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness(unsure, s));
    expect(launchLead(some, unsure)).toMatchObject({ tone: "loading", highlight: "2 can run", tail: " · 1 not checked" });

    const falls = { ...DATA, worker: { mode: "default", error: "no opus here; workers launch on the provider default" } };
    expect(slotReadiness(falls, "worker")).toMatchObject({ kind: "unset", badge: "Not set", detail: falls.worker.error });

    const empty = (["ticket", "worker", "ask"] as const).map((s) => slotReadiness({}, s));
    expect(launchLead(empty, {})).toMatchObject({ tone: "need", highlight: "No launch models set" });
  });

  it("formats unsaved draft summaries cleanly", () => {
    expect(draftLine(DATA, { mode: "model", provider: "claude-1", model: "opus", effort: "low", pool: "" })).toBe("Claude Primary · opus · low");
    expect(draftLine(DATA, { mode: "pool", provider: "", model: "", effort: "", pool: "fast" })).toBe("pool fast (opus · high)");
  });
});
