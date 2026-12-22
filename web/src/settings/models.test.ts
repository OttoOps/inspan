import { describe, expect, it } from "vitest";
import {
  BLANK_FORM,
  canClear,
  currentLine,
  effortChoice,
  formValid,
  latestModels,
  launchProblems,
  launchProviderChoice,
  modelChoice,
  modelsErrors,
  overrideLines,
  overrideProblem,
  poolChoice,
  poolInfo,
  providerChoice,
  savePayload,
  settle,
  settleLaunch,
  syncForm,
  type ModelsData,
} from "./models";

const D: ModelsData = {
  instanceLabels: { "claude-1": "Claude", "codex-1": "Codex" },
  providers: [
    {
      id: "claude-1",
      models: [
        { id: "opus", efforts: ["low", "high"], defaultEffort: "high" },
        { id: "sonnet", efforts: [] },
      ],
    },
    { id: "codex-1", models: [{ id: "gpt", efforts: ["medium"] }] },
    { id: "bare-1", models: [] },
  ],
  pools: [
    { name: "fast", mixed: false, driver: "claudeAgent", model: "opus", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-1" }, { instanceId: "claude-1" }] },
    { name: "solo", mixed: false, driver: "codex", strategy: "first", members: [{ instanceId: "codex-1" }] },
    {
      name: "mix",
      mixed: true,
      strategy: "least-used",
      members: [
        { instanceId: "claude-1", model: "opus", effort: "high" },
        { instanceId: "codex-1", model: "gpt" },
      ],
    },
  ],
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
  worker: { mode: "pool", pool: "fast", source: "user" },
  ask: { mode: "model", instanceId: "codex-1", model: "gpt", source: "board" },
};

describe("option lists", () => {
  it("labels instances by name and says when there are none", () => {
    expect(providerChoice(D).options.map((o) => o.label)).toEqual(["Claude", "Codex", "bare-1"]);
    expect(providerChoice({})).toEqual({ options: [{ value: "", label: "No enabled instances" }], disabled: true });
    expect(modelChoice(D, "bare-1")).toEqual({ options: [{ value: "", label: "No models listed" }], disabled: true });
    expect(modelChoice(D, "gone")).toEqual({ options: [{ value: "", label: "No enabled instances" }], disabled: true });
    expect(poolChoice({})).toEqual({ options: [{ value: "", label: "No pools configured" }], disabled: true });
  });

  it("offers the model's efforts after a Default entry that names the default", () => {
    expect(effortChoice({ id: "opus", efforts: ["low", "high"], defaultEffort: "high" }).options).toEqual([
      { value: "", label: "Default (high)" },
      { value: "low", label: "low" },
      { value: "high", label: "high" },
    ]);
    expect(effortChoice({ id: "gpt", efforts: ["medium"] }).options[0]).toEqual({ value: "", label: "Default" });
    expect(effortChoice({ id: "sonnet", efforts: [] })).toEqual({ options: [{ value: "", label: "No effort options" }], disabled: true });
    expect(effortChoice(null).disabled).toBe(true);
  });
});

describe("settle", () => {
  it("cascades provider to model to effort, keeping what still fits", () => {
    const f = { ...BLANK_FORM, provider: "claude-1", model: "opus", effort: "low" };
    expect(settle(D, f)).toEqual({ mode: "model", provider: "claude-1", model: "opus", effort: "low", pool: "fast" });
    expect(settle(D, { ...f, provider: "codex-1" })).toEqual({ mode: "model", provider: "codex-1", model: "gpt", effort: "", pool: "fast" });
    expect(settle(D, { ...f, model: "sonnet" })).toMatchObject({ model: "sonnet", effort: "" });
    expect(settle(D, { ...f, provider: "bare-1" })).toMatchObject({ provider: "bare-1", model: "", effort: "" });
    expect(settle(D, { ...f, provider: "gone" })).toMatchObject({ provider: "claude-1" });
  });
});

describe("launch eligibility", () => {
  const blocked = (why: Record<string, string>): ModelsData => ({ ...D, providers: D.providers!.map((p) => ({ ...p, launchProblem: why[p.id] ?? null })) });
  const d = blocked({ "claude-1": "Provider is not authenticated.", "bare-1": "" });

  it("marks and disables the instances that cannot launch, for a launch only", () => {
    expect(launchProviderChoice(d)).toEqual({
      options: [
        { value: "claude-1", label: "Claude (unavailable)", disabled: true },
        { value: "codex-1", label: "Codex" },
        { value: "bare-1", label: "bare-1 (unavailable)", disabled: true },
      ],
      disabled: false,
    });
    expect(providerChoice(d)).toEqual(providerChoice(D));
    expect(launchProviderChoice(D)).toEqual(providerChoice(D));
    expect(launchProviderChoice({})).toEqual(providerChoice({}));
  });

  it("gives each reason, and says so when T3 gives none", () => {
    expect(launchProblems(d)).toEqual([
      { id: "claude-1", text: "Claude cannot launch now: Provider is not authenticated" },
      { id: "bare-1", text: "bare-1 cannot launch now" },
    ]);
    expect(launchProblems(D)).toEqual([]);
    expect(launchProblems(null)).toEqual([]);
  });

  it("starts a launch on an instance that can launch, and keeps the saved one when none can", () => {
    const saved = { ...BLANK_FORM, provider: "claude-1", model: "opus", effort: "high" };
    expect(settleLaunch(d, saved)).toMatchObject({ provider: "codex-1", model: "gpt", effort: "" });
    expect(settleLaunch(D, saved)).toEqual(settle(D, saved));
    expect(settleLaunch(blocked({ "claude-1": "a", "codex-1": "b", "bare-1": "c" }), saved)).toMatchObject({ provider: "claude-1", model: "opus", effort: "high" });
    expect(settle(d, saved)).toEqual(settle(D, saved));
    const empty = { ...d, providers: [{ id: "empty-1", models: [] }, ...d.providers!] };
    expect(settleLaunch(empty, saved)).toMatchObject({ provider: "codex-1", model: "gpt" });
  });
});

describe("syncForm", () => {
  it("repaints a clean section from the config", () => {
    expect(syncForm(D, "worker", BLANK_FORM, false)).toEqual({ mode: "pool", provider: "claude-1", model: "opus", effort: "", pool: "fast" });
    expect(syncForm(D, "ticket", BLANK_FORM, false)).toMatchObject({ mode: "model", provider: "claude-1", model: "opus", effort: "high" });
  });

  it("keeps a dirty section's edits", () => {
    const mine = { mode: "model" as const, provider: "codex-1", model: "gpt", effort: "medium", pool: "mix" };
    expect(syncForm(D, "ticket", mine, true)).toEqual(mine);
  });

  it("repaints a dirty section whose active select was empty but keeps its mode", () => {
    expect(syncForm(D, "worker", { ...BLANK_FORM, mode: "model" }, true)).toMatchObject({ mode: "model", pool: "fast" });
  });
});

describe("save rules", () => {
  it("needs a valid choice for the active mode", () => {
    expect(formValid(null, BLANK_FORM)).toBe(false);
    expect(formValid(D, { ...BLANK_FORM, provider: "bare-1" })).toBe(false);
    expect(formValid(D, { ...BLANK_FORM, provider: "codex-1", model: "gpt" })).toBe(true);
    expect(formValid(D, { ...BLANK_FORM, mode: "pool", pool: "fast" })).toBe(true);
    expect(formValid({ providers: D.providers ?? null }, { ...BLANK_FORM, mode: "pool" })).toBe(false);
  });

  it("builds the PUT body for each mode", () => {
    expect(savePayload({ mode: "pool", provider: "claude-1", model: "opus", effort: "low", pool: "mix" })).toEqual({ mode: "pool", pool: "mix" });
    expect(savePayload({ mode: "model", provider: "claude-1", model: "opus", effort: "low", pool: "mix" })).toEqual({ mode: "model", provider: "claude-1", model: "opus", effort: "low" });
    expect(savePayload({ mode: "model", provider: "claude-1", model: "opus", effort: "", pool: "" })).toEqual({ mode: "model", provider: "claude-1", model: "opus" });
  });

  it("clears only a user-config setting", () => {
    expect(canClear(D, "worker")).toBe(true);
    expect(canClear(D, "ticket")).toBe(false);
    expect(canClear({}, "worker")).toBe(false);
  });
});

describe("text", () => {
  it("describes the current setting, its error, its reserve, or unset without a stray dot", () => {
    expect(currentLine(D, "ticket")).toEqual({ text: "Claude · opus · high · default", bad: false, warn: "" });
    expect(currentLine(D, "worker").text).toBe("pool fast · user config");
    expect(currentLine({}, "ticket")).toEqual({ text: "unset", bad: false, warn: "" });
    expect(currentLine({ ask: { source: "board", error: "no such model" } }, "ask")).toEqual({ text: "board setting · no such model", bad: true, warn: "" });
    expect(currentLine({ ticket: { mode: "model", instanceId: "c", model: "m", source: "user", status: "reserve", usageLeft: 4, reserve: 5 } }, "ticket").warn).toBe(
      "At reserve: 4% left, 5% reserve",
    );
  });

  it("lists repo overrides", () => {
    const d: ModelsData = {
      ...D,
      repoOverrides: [
        { projectId: "p1", title: "widgets", repo: "acme/widgets", mode: "model", instanceId: "codex-1", model: "gpt", source: "repo" },
        { projectId: "p2", title: "docs", source: "repo", error: "unknown pool" },
      ],
    };
    expect(overrideLines(d, "repoOverrides")).toEqual([
      { text: "widgets (acme/widgets): repo sets Codex · gpt", bad: false, warn: "" },
      { text: "docs: repo - unknown pool", bad: true, warn: "" },
    ]);
    expect(overrideLines(d, "workerRepoOverrides")).toEqual([]);
  });

  it("describes the chosen pool", () => {
    expect(poolInfo(D, "fast")).toBe("claudeAgent · opus · high · round-robin (2 members)");
    expect(poolInfo(D, "solo")).toBe("codex · first (1 member)");
    expect(poolInfo(D, "mix")).toBe("Mixed pool · least-used (2 members): Claude: opus high, Codex: gpt");
    expect(poolInfo(D, "gone")).toBe("");
    expect(poolInfo({}, "")).toBe("No pools are configured in Inspan's config.json.");
  });

  it("joins the refresh, capabilities and projects errors", () => {
    expect(modelsErrors(null, null)).toBe("");
    expect(modelsErrors({ capabilitiesError: "down", projectsError: "nope" }, "Could not refresh models: HTTP 500")).toBe(
      "Could not refresh models: HTTP 500 · T3 capabilities: down · Projects: nope",
    );
  });
});

describe("latestModels", () => {
  const older: ModelsData = { modelsRev: 3, modelsSession: "s" };
  const newer: ModelsData = { modelsRev: 4, modelsSession: "s" };

  it("prefers a save reply until the store catches up", () => {
    expect(latestModels(older, 10, null)).toBe(older);
    expect(latestModels(null, null, { data: newer, base: null })).toBe(newer);
    expect(latestModels(older, 20, { data: newer, base: 10 })).toBe(newer);
    expect(latestModels({ modelsRev: 4, modelsSession: "s" }, 20, { data: newer, base: 10 })).not.toBe(newer);
  });

  it("falls back to the store's refresh time without revisions", () => {
    expect(latestModels({}, 10, { data: { ticket: {} }, base: 10 })).toEqual({ ticket: {} });
    expect(latestModels({}, 11, { data: { ticket: {} }, base: 10 })).toEqual({});
    expect(latestModels({ modelsRev: 1, modelsSession: "a" }, 11, { data: { modelsRev: 9, modelsSession: "b" }, base: 10 })).toEqual({ modelsRev: 1, modelsSession: "a" });
  });
});

it("checks the exact override model, offered efforts and pool before saving", () => {
  const form = { ...BLANK_FORM, provider: "codex-1", model: "gpt" };
  expect(overrideProblem(D, form)).toBe("Choose an effort.");
  expect(overrideProblem(D, { ...form, effort: "medium" })).toBeNull();
  expect(overrideProblem(D, { ...form, effort: "low" })).toBe("Choose an effort.");
  expect(overrideProblem(D, { ...form, provider: "claude-1", model: "opus" })).toBeNull();
  expect(overrideProblem(D, { ...form, model: "gone" })).toBe("Choose an available model.");
  expect(overrideProblem(D, { ...form, mode: "pool", pool: "gone" })).toBe("Choose a configured pool.");
  expect(overrideProblem(D, { ...form, mode: "pool", pool: "mix" })).toBeNull();
});
