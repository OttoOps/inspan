import { describe, expect, it } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import {
  EMPTY_STATE,
  WF_NONE,
  applySnapshot,
  asWorkflow,
  bindingDraftFrom,
  bindingModelChoice,
  bindingModelOf,
  bindingPayload,
  bindingProblem,
  bindingProviderChoice,
  bindingRowErrors,
  bindingSummary,
  busyFor,
  currentLine,
  draftProblem,
  draftsFrom,
  editDraft,
  isDriverWideProvider,
  jsonProblem,
  move,
  options,
  overrideDraft,
  overrideProblem,
  overrideRows,
  repoOptions,
  resolveRoleAnchor,
  roleFallbackLabel,
  roleTargetExists,
  settleBindingRow,
  sourceLabel,
  switchBindingMode,
  tierChoice,
  tierNameProblem,
  userEntry,
  valueHoldsSecret,
  valueSummary,
  payload,
  reviewerModelChoice,
  reviewerModelOf,
  reviewerProviderChoice,
  rowErrors,
  settleReviewer,
  seedMissing,
  setDeliveryForm,
  stepsSeed,
  wfRestore,
  wfStash,
  workflowSummary,
  type ReviewArgsDraft,
  type WfData,
} from "./workflow";

function data(slots: Record<string, JsonValue> = {}, extra: Record<string, JsonValue> = {}): WfData {
  const d = asWorkflow({
    configPath: "/cfg/config.json",
    slots: {
      review: { set: false, value: null, line: "review: code-review [default]" },
      passes: { set: false, value: null, line: "passes: none [default]" },
      credentials: { set: false, value: null, line: "credentials: none [default]" },
      delivery: { set: false, value: null, line: "delivery: merge [default]", form: "mode" },
      ...slots,
    },
    skills: [{ name: "code-review" }, { name: "deploy" }],
    repoOverrides: [],
    modelsRev: 1,
    modelsSession: "s1",
    ...extra,
  });
  if (!d) throw new Error("fixture");
  return d;
}

describe("drafts from slot data", () => {
  it("leaves unset slots empty and maps a set null reviewer to none", () => {
    expect(draftsFrom(data())).toEqual({
      review: "",
      reviewer: [],
      reviewArgs: { skill: "", form: "raw", rounds: "", focus: "", raw: "" },
      passes: [],
      credentials: [],
      delivery: { form: "mode", mode: "merge", skill: "", json: JSON.stringify(stepsSeed("merge", ""), null, 2), jsonEdited: false },
    });
    expect(draftsFrom(data({ review: { set: true, value: null, line: "" } })).review).toBe(WF_NONE);
  });

  it("copies set values, and opens a steps delivery as edited JSON", () => {
    const steps = { steps: [{ id: "merge", kind: "builtin" }], closeAfter: "pr" };
    const d = draftsFrom(
      data({
        review: { set: true, value: "sol-loop", line: "" },
        passes: { set: true, value: ["a", "b"], line: "" },
        credentials: { set: true, value: [{ match: "expired", skill: "aws-sso-login" }, { match: "x" }], line: "" },
        delivery: { set: true, value: steps, line: "", form: "steps" },
      }),
    );
    expect(d.review).toBe("sol-loop");
    expect(d.passes).toEqual(["a", "b"]);
    expect(d.credentials).toEqual([{ match: "expired", skill: "aws-sso-login" }, { match: "x", skill: "" }]);
    expect(d.delivery).toEqual({ form: "steps", mode: "merge", skill: "", json: JSON.stringify(steps, null, 2), jsonEdited: true });
  });

  it("opens a saved reviewer model, pool or list as ordered rows", () => {
    const blank = { mode: "model", provider: "", model: "", effort: "", pool: "" };
    const one = { provider: "codex", model: "gpt-6.2-sol", effort: "high" };
    const rows = (value: JsonValue) => draftsFrom(data({ reviewer: { set: true, value, line: "" } })).reviewer;
    expect(rows(one)).toEqual([{ ...blank, ...one }]);
    expect(rows({ pool: "opus" })).toEqual([{ ...blank, mode: "pool", pool: "opus" }]);
    expect(rows([{ model: "gpt-6.2-sol" }, { pool: "opus" }])).toEqual([
      { ...blank, model: "gpt-6.2-sol" },
      { ...blank, mode: "pool", pool: "opus" },
    ]);
    expect(rows(null)).toEqual([]);
  });

  it("opens review args as rounds and focus for review-loop, and as raw text otherwise", () => {
    const args = (skill: string, value: JsonValue) =>
      draftsFrom(data({ review: { set: true, value: { skill, args: value }, line: "" }, reviewArgs: { set: value !== null, value, line: "", skill } }));
    const loop = args("review-loop", "rounds=5 focus=auth and the session store");
    expect(loop.review).toBe("review-loop");
    expect(loop.reviewArgs).toEqual({ skill: "review-loop", form: "loop", rounds: "5", focus: "auth and the session store", raw: "rounds=5 focus=auth and the session store" });
    expect(args("acme:review-loop", "focus=a rounds=2").reviewArgs).toMatchObject({ form: "loop", rounds: "", focus: "a rounds=2" });
    expect(args("review-loop", null).reviewArgs).toEqual({ skill: "review-loop", form: "loop", rounds: "", focus: "", raw: "" });
    expect(args("review-loop", "model=gpt-6.2-sol rounds=2").reviewArgs).toMatchObject({ form: "raw", raw: "model=gpt-6.2-sol rounds=2" });
    expect(args("review-loop", "rounds=2 rounds=3").reviewArgs.form).toBe("raw");
    expect(args("review-loop", "rounds= rounds=2").reviewArgs).toMatchObject({ form: "raw", raw: "rounds= rounds=2" });
    expect(args("review-loop", "rounds=2\nfocus=auth").reviewArgs).toMatchObject({ form: "raw", raw: "rounds=2\nfocus=auth" });
    expect(args("sol-loop", "rounds=2").reviewArgs).toEqual({ skill: "sol-loop", form: "raw", rounds: "", focus: "", raw: "rounds=2" });
  });

  it("refits a dirty review args draft when the saved review skill changes", () => {
    const withSkill = (skill: string) =>
      data({ review: { set: true, value: skill, line: "" }, reviewArgs: { set: false, value: null, line: "", skill } }, { modelsRev: 2 });
    const start = applySnapshot(EMPTY_STATE, data({ review: { set: true, value: "review-loop", line: "" }, reviewArgs: { set: false, value: null, line: "", skill: "review-loop" } }), 1);
    if (!start) throw new Error("snapshot");
    const loop = editDraft(start, "reviewArgs", (a) => ({ ...a, rounds: "5", focus: "auth" }));
    const raw = applySnapshot(loop, withSkill("code-review"), 2);
    expect(raw?.draft.reviewArgs).toEqual({ skill: "code-review", form: "raw", rounds: "", focus: "", raw: "rounds=5 focus=auth" });
    expect(raw && payload("reviewArgs", raw.draft)).toEqual({ skill: "code-review", args: "rounds=5 focus=auth" });
    const back = raw && applySnapshot(raw, { ...withSkill("review-loop"), modelsRev: 3 }, 3);
    expect(back?.draft.reviewArgs).toMatchObject({ form: "loop", rounds: "5", focus: "auth" });
    const rawLoop = data(
      { review: { set: true, value: { skill: "review-loop", args: "x=1" }, line: "" }, reviewArgs: { set: true, value: "x=1", line: "", skill: "review-loop" } },
      { modelsRev: 4 },
    );
    const opened = applySnapshot(EMPTY_STATE, rawLoop, 4);
    if (!opened) throw new Error("snapshot");
    expect(opened.draft.reviewArgs?.form).toBe("raw");
    const typed = editDraft(opened, "reviewArgs", (a) => ({ ...a, raw: "  rounds=2   focus=auth  " }));
    const same = applySnapshot(typed, { ...rawLoop, modelsRev: 5 }, 5);
    expect(same?.draft.reviewArgs).toEqual(typed.draft.reviewArgs);
  });

  it("holds Review and Review arguments writes while the other is in flight", () => {
    const s = { ...EMPTY_STATE, data: data(), busy: { review: true } };
    expect(busyFor(s, "reviewArgs")).toBe(true);
    expect(busyFor(s, "passes")).toBe(false);
    expect(busyFor({ ...s, busy: { reviewArgs: true } }, "review")).toBe(true);
  });

  it("seeds steps with a deploy step for tag-deploy", () => {
    expect(stepsSeed("tag-deploy", "deploy")).toEqual({
      steps: [
        { id: "merge", kind: "builtin", gate: "always", scope: "pr" },
        { id: "deploy", kind: "skill", skill: "deploy", gate: "chain", scope: "pr", watch: true },
      ],
      closeAfter: "ticket",
    });
  });
});

describe("payloads and problems", () => {
  const all = draftsFrom(data());

  it("builds the PUT value for each slot type", () => {
    expect(payload("review", { review: WF_NONE })).toBeNull();
    expect(payload("review", { review: "code-review" })).toBe("code-review");
    expect(payload("passes", { passes: ["a"] })).toEqual(["a"]);
    const loop: ReviewArgsDraft = { skill: "review-loop", form: "loop", rounds: " 4 ", focus: " auth ", raw: "stale" };
    const args = (a: ReviewArgsDraft) => payload("reviewArgs", { reviewArgs: a });
    expect(args(loop)).toEqual({ skill: "review-loop", args: "rounds=4 focus=auth" });
    expect(args({ ...loop, rounds: "" })).toEqual({ skill: "review-loop", args: "focus=auth" });
    expect(args({ ...loop, focus: "" })).toEqual({ skill: "review-loop", args: "rounds=4" });
    expect(args({ ...loop, skill: "code-review", form: "raw", raw: " --strict\nscope=tests " })).toEqual({ skill: "code-review", args: " --strict\nscope=tests " });
    expect(payload("credentials", { credentials: [{ match: "m", skill: "s" }] })).toEqual([{ match: "m", skill: "s" }]);
    expect(payload("delivery", { delivery: { ...all.delivery, mode: "tag-deploy", skill: "deploy" } })).toEqual({ mode: "tag-deploy", skill: "deploy" });
    expect(payload("delivery", { delivery: all.delivery })).toEqual({ mode: "merge" });
    expect(payload("delivery", { delivery: { ...all.delivery, form: "steps", json: '{"steps":[]}' } })).toEqual({ steps: [] });
    const row = { mode: "model" as const, provider: "codex", model: "gpt-6.2-sol", effort: "", pool: "stale" };
    expect(payload("reviewer", { reviewer: [row, { ...row, effort: "high" }, { ...row, mode: "pool", pool: "opus" }] })).toEqual([
      { mode: "model", provider: "codex", model: "gpt-6.2-sol" },
      { mode: "model", provider: "codex", model: "gpt-6.2-sol", effort: "high" },
      { mode: "pool", pool: "opus" },
    ]);
    expect(payload("reviewer", { reviewer: [{ ...row, provider: "", effort: "high" }] })).toEqual([{ mode: "model", model: "gpt-6.2-sol", effort: "high" }]);
  });

  it("keeps a reviewer row on any instance while settling its model and effort", () => {
    const d = {
      providers: [
        { id: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["low", "high"], defaultEffort: "high" }] },
        { id: "antigravity", models: [{ id: "gemini-4-neon", efforts: ["medium"], defaultEffort: "medium" }, { id: "gpt-6.2-sol", efforts: ["xhigh"], defaultEffort: "xhigh" }] },
      ],
      pools: [],
    };
    const blank = { mode: "model" as const, provider: "", model: "", effort: "", pool: "" };
    expect(reviewerProviderChoice(d).options[0]).toEqual({ value: "", label: "Any instance with the model" });
    expect(reviewerModelChoice(d, "").options.map((o) => o.value)).toEqual(["gpt-6.2-sol", "gemini-4-neon"]);
    expect(settleReviewer(d, { ...blank, model: "gemini-4-neon", effort: "medium" })).toEqual({ ...blank, model: "gemini-4-neon", effort: "medium" });
    expect(settleReviewer(d, { ...blank, model: "gone", effort: "max" })).toEqual({ ...blank, model: "gpt-6.2-sol" });
    expect(settleReviewer(d, { ...blank, provider: "antigravity", model: "gpt-6.2-sol", effort: "xhigh" }).provider).toBe("antigravity");
    expect(settleReviewer(d, { ...blank, model: "gpt-6.2-sol", effort: "xhigh" }).effort).toBe("xhigh");
    expect(reviewerModelOf(d, "", "gpt-6.2-sol")).toEqual({ id: "gpt-6.2-sol", efforts: ["low", "high", "xhigh"], defaultEffort: null });
    expect(reviewerModelOf(d, "", "gemini-4-neon")?.defaultEffort).toBe("medium");
    expect(reviewerModelOf(d, "codex", "gpt-6.2-sol")?.efforts).toEqual(["low", "high"]);
  });

  it("names what blocks a save", () => {
    expect(draftProblem("review", { review: "" })).toBe("Choose a reviewer, or none.");
    const loop = { skill: "review-loop", form: "loop" as const, rounds: "", focus: "", raw: "" };
    expect(draftProblem("reviewArgs", { reviewArgs: loop })).toBe("Set rounds or a focus, or Clear to remove the arguments.");
    expect(draftProblem("reviewArgs", { reviewArgs: { ...loop, rounds: "0" } })).toBe("Rounds must be a whole number of 1 or more.");
    expect(draftProblem("reviewArgs", { reviewArgs: { ...loop, rounds: "2.5" } })).toBe("Rounds must be a whole number of 1 or more.");
    expect(draftProblem("reviewArgs", { reviewArgs: { ...loop, rounds: "12" } })).toBe("");
    expect(draftProblem("reviewArgs", { reviewArgs: { ...loop, focus: "auth" } })).toBe("");
    expect(draftProblem("reviewArgs", { reviewArgs: { ...loop, form: "raw", raw: "  " } })).toBe("Give the arguments, or Clear to remove them.");
    expect(draftProblem("review", { review: WF_NONE })).toBe("");
    expect(draftProblem("credentials", { credentials: [{ match: "m", skill: "s" }, { match: "m", skill: "" }] })).toBe("Give row 2 a pattern and a skill.");
    expect(draftProblem("delivery", { delivery: { ...all.delivery, mode: "tag-deploy" } })).toBe("Choose the deploy skill.");
    expect(draftProblem("delivery", { delivery: { ...all.delivery, form: "steps", json: "[]" } })).toBe("The delivery block must be a JSON object.");
    expect(draftProblem("passes", { passes: [] })).toBe("");
    const row = { mode: "model" as const, provider: "codex", model: "gpt-6.2-sol", effort: "", pool: "" };
    expect(draftProblem("reviewer", { reviewer: [] })).toBe("Add a reviewer model, or Clear to use the review skill's default.");
    expect(draftProblem("reviewer", { reviewer: [row, { ...row, model: "" }] })).toBe("Give reviewer 2 a model.");
    expect(draftProblem("reviewer", { reviewer: [{ ...row, provider: "" }] })).toBe("");
    expect(draftProblem("reviewer", { reviewer: [{ ...row, mode: "pool" }] })).toBe("Give reviewer 1 a pool.");
    expect(draftProblem("reviewer", { reviewer: [row, { ...row, mode: "pool", pool: "opus" }] })).toBe("");
  });

  it("reports unparsable JSON", () => {
    expect(jsonProblem("{")).toMatch(/^Not valid JSON: /);
    expect(jsonProblem("null")).toBe("The delivery block must be a JSON object.");
    expect(jsonProblem("{}")).toBe("");
  });
});

describe("delivery form switch", () => {
  it("reseeds the JSON from the mode until the JSON is edited", () => {
    const d = { form: "mode" as const, mode: "tag-deploy" as const, skill: "deploy", json: "{}", jsonEdited: false };
    expect(setDeliveryForm(d, "steps").json).toBe(JSON.stringify(stepsSeed("tag-deploy", "deploy"), null, 2));
    expect(setDeliveryForm({ ...d, jsonEdited: true }, "steps").json).toBe("{}");
    expect(setDeliveryForm(d, "mode")).toBe(d);
  });
});

describe("options and lines", () => {
  it("lists installed skills and keeps a missing current one", () => {
    expect(options(["a"], "gone", [{ value: "", label: "Choose a skill" }])).toEqual([
      { value: "", label: "Choose a skill" },
      { value: "a", label: "a" },
      { value: "gone", label: "gone (not installed)" },
    ]);
    expect(options(["a"], WF_NONE)).toEqual([{ value: "a", label: "a" }]);
  });

  it("summarizes resolved choices without repeating paths or review arguments", () => {
    const d = data({
      review: { set: true, value: { skill: "audit" }, effective: { skill: { name: "audit" }, source: "user" }, line: "review: audit (inline: read file and apply it), args: 3 rounds [user]" },
      reviewer: { set: true, effective: { spec: { model: "opus", provider: "local", effort: "high" }, source: "user" } },
      credentials: { set: false, effective: { renewals: [] } },
      passes: { set: true, effective: { skills: [{ name: "edit" }] } },
      delivery: { set: true, form: "steps", effective: { steps: [{ id: "merge" }, { id: "tag" }] } },
    });
    expect(workflowSummary(d, "review")).toBe("audit · user config");
    expect(workflowSummary(d, "reviewer")).toBe("local/opus high · user config");
    expect(workflowSummary(d, "credentials")).toBe("None · default");
    expect(workflowSummary(d, "passes")).toBe("1 skill · user config");
    expect(workflowSummary(d, "delivery")).toBe("2 steps · user config");
  });

  it("strips the slot prefix from the current line and lists repo overrides as read-only rows", () => {
    const d = data(
      {},
      {
        repoOverrides: [
          { slot: "review", source: ".inspan.json", layer: "repo", title: "inspan", repo: "o/inspan", line: "review: sol-loop [.inspan.json]" },
          { slot: null, source: "AGENTS.md", layer: "repo", title: "web", repo: null, error: "bad table" },
        ],
      },
    );
    expect(currentLine(d, "review")).toBe("code-review [default]");
    const rows = overrideRows(d, "review");
    expect(rows.map((r) => [r.name, r.where, r.source, r.text, r.error, r.key])).toEqual([
      ["inspan", "o/inspan", ".inspan.json", "sol-loop [.inspan.json]", "", null],
      ["web", "", "AGENTS.md", "", "bad table", null],
    ]);
    expect(overrideRows(d, "reviewer")).toEqual([]);
  });

  it("lists the user's own overrides by key, with the value, the layer and any error", () => {
    const d = data(
      {},
      {
        repoOverrides: [
          { slot: "passes", source: "user repo override", layer: "user", key: "Acme/Widgets", title: "widgets", repo: "acme/widgets", line: "passes: pr [user repo override]" },
        ],
        shadowedOverrides: [{ slot: "passes", source: ".inspan.json", layer: "repo", title: "widgets", repo: "acme/widgets", line: "passes: unslop", shadowed: true }],
        userRepos: [
          { key: "Acme/Widgets", value: { passes: ["pr"], models: { reviewer: [{ pool: "opus" }, { provider: "codex", model: "gpt", effort: "high" }] } }, errors: [] },
          { key: "gitlab.acme.example/team/tools", value: { passes: "pr", review: { skill: "sol-loop", args: "rounds=2" } }, errors: [{ slot: "passes", error: "passes: must be a list" }] },
        ],
        repoChoices: [{ key: "acme/widgets", title: "widgets", kind: "project" }],
      },
    );
    const passes = overrideRows(d, "passes");
    expect(passes.map((r) => [r.name, r.where, r.source, r.text, r.error, r.shadowed, r.key])).toEqual([
      ["widgets", "Acme/Widgets", "your repo override", "pr [user repo override]", "", false, "Acme/Widgets"],
      ["gitlab.acme.example/team/tools", "", "your repo override", '"pr"', "passes: must be a list", false, "gitlab.acme.example/team/tools"],
      ["widgets", "acme/widgets", ".inspan.json", "unslop", "", true, null],
    ]);
    expect(overrideRows(d, "reviewer").map((r) => r.text)).toEqual(["pool opus, codex/gpt high"]);
    expect(overrideRows(d, "reviewArgs").map((r) => [r.key, r.value])).toEqual([["gitlab.acme.example/team/tools", "rounds=2"]]);
    expect(overrideRows(d, "review").map((r) => r.text)).toEqual(["sol-loop"]);
    expect(sourceLabel("user repo override")).toBe("your repo override");
  });

  it("offers project, ticket and saved repositories once each, ignoring case", () => {
    const d = data(
      {},
      {
        userRepos: [
          { key: "ACME/Widgets", value: { passes: ["a"] }, errors: [] },
          { key: "acme/widgets", value: { passes: ["b"] }, errors: [] },
          { key: "acme/old", value: {}, errors: [] },
        ],
        repoChoices: [
          { key: "acme/widgets", title: "widgets", kind: "project" },
          { key: "acme/gadgets", title: null, kind: "ticket" },
        ],
      },
    );
    expect(repoOptions(d)).toEqual([
      { key: "acme/gadgets", label: "acme/gadgets (board tickets)" },
      { key: "acme/old", label: "acme/old (saved override)" },
      { key: "ACME/Widgets", label: "widgets (ACME/Widgets)" },
      { key: "acme/widgets", label: "widgets (acme/widgets)" },
    ]);
    expect(userEntry(d, "acme/widgets")).toEqual({ passes: ["b"] });
    expect(userEntry(d, "Acme/widgets")).toEqual({ passes: ["a"] });
    const kit = data({}, { userRepos: [{ key: "acme/\u212Ait", value: {}, errors: [] }], repoChoices: [{ key: "acme/kit", title: "kit", kind: "project" }] });
    expect(repoOptions(kit).map((o) => o.key)).toEqual(["acme/\u212Ait", "acme/kit"]);
    const broken = data({}, { userRepos: [{ key: "acme/tools", value: { models: false, extra: 1 }, errors: [{ slot: "reviewer", error: "models bad" }, { slot: null, error: "unknown keys" }] }] });
    expect(overrideRows(broken, "reviewer").map((r) => r.error)).toEqual(["models bad; unknown keys"]);
    expect(overrideRows(broken, "passes")).toEqual([]);
    const spaced = data({}, { userRepos: [{ key: " acme/widgets", value: { passes: ["a"] }, errors: [], editable: false }] });
    expect(overrideRows(spaced, "passes").map((r) => r.fixInFile)).toEqual([true]);
    expect(repoOptions(spaced)).toEqual([]);
  });

  it("seeds an override draft from its saved value and checks it without Clear advice", () => {
    expect(overrideDraft("passes", ["a", "b"], "")).toEqual(["a", "b"]);
    expect(overrideDraft("review", null, "")).toBe(WF_NONE);
    expect(overrideDraft("delivery", { steps: [{ id: "merge" }] }, "").form).toBe("steps");
    expect(overrideDraft("delivery", {}, "").form).toBe("steps");
    const skillOnly = overrideDraft("delivery", { skill: "deploy-prod" }, "");
    expect(skillOnly.form).toBe("steps");
    expect(payload("delivery", { delivery: skillOnly })).toEqual({ skill: "deploy-prod" });
    expect(overrideDraft("delivery", { mode: "tag-deploy", skill: "deploy" }, "").form).toBe("mode");
    expect(overrideDraft("reviewArgs", "rounds=2", "review-loop")).toMatchObject({ skill: "review-loop", form: "loop", rounds: "2" });
    expect(overrideDraft("reviewer", { pool: "opus" }, "")).toEqual([expect.objectContaining({ mode: "pool", pool: "opus" })]);
    expect(overrideProblem("reviewer", { reviewer: [] })).toBe("Add a reviewer model.");
    expect(overrideProblem("reviewArgs", { reviewArgs: { skill: "x", form: "raw", rounds: "", focus: "", raw: " " } })).toBe("Give the arguments.");
    expect(valueSummary("credentials", [{ match: "expired", skill: "renew" }])).toBe("expired -> renew");
    expect(valueSummary("delivery", { mode: "tag-deploy", skill: "deploy" })).toBe("tag-deploy deploy");
  });
});

describe("row errors", () => {
  it("maps credential field errors to their rows", () => {
    const msg = "workflow config invalid: config.json.credentials[0].match: bad regex; credentials[2]: unknown key; config.json.credentials[0].skill: missing";
    expect(rowErrors("credentials", msg)).toEqual({ 0: "bad regex; missing", 2: "unknown key" });
    expect(rowErrors("passes", msg)).toEqual({});
  });

  it("maps a reviewer entry error to its row", () => {
    expect(rowErrors("reviewer", "reviewer 2: pool \"ghost\" is not defined")).toEqual({ 1: 'pool "ghost" is not defined' });
    expect(rowErrors("reviewer", "list at least one reviewer model or pool")).toEqual({});
  });
});

describe("snapshots", () => {
  it("ignores an older reply by sequence, and by revision within a session", () => {
    const first = applySnapshot(EMPTY_STATE, data({}, { modelsRev: 3 }), 2);
    expect(first?.appliedSeq).toBe(2);
    if (!first) return;
    expect(applySnapshot(first, data({}, { modelsRev: 3 }), 1)).toBeNull();
    expect(applySnapshot(first, data({}, { modelsRev: 2 }), 5)).toBeNull();
    expect(applySnapshot(first, data({}, { modelsRev: 4 }), 1)?.appliedSeq).toBe(2);
    expect(applySnapshot(first, data({}, { modelsSession: "s2", modelsRev: 0 }), 1)).toBeNull();
    expect(applySnapshot(first, data({}, { modelsSession: "s2", modelsRev: 0 }), 3)).not.toBeNull();
  });

  it("keeps a dirty draft across a snapshot and reseeds clean ones", () => {
    const s0 = applySnapshot(EMPTY_STATE, data(), 1);
    if (!s0) throw new Error("applied");
    const s1 = editDraft(s0, "passes", (l) => [...l, "deploy"]);
    const s2 = applySnapshot(s1, data({ review: { set: true, value: "deploy", line: "" } }, { modelsRev: 2 }), 2);
    expect(s2?.draft.passes).toEqual(["deploy"]);
    expect(s2?.draft.review).toBe("deploy");
  });

  it("seeds only the slots that have no draft", () => {
    const s0 = applySnapshot(EMPTY_STATE, data(), 1);
    if (!s0) throw new Error("applied");
    const edited = { ...s0, draft: { review: "x" } };
    expect(seedMissing(edited).draft.review).toBe("x");
    expect(seedMissing(edited).draft.passes).toEqual([]);
    expect(seedMissing(EMPTY_STATE)).toBe(EMPTY_STATE);
  });

  it("rejects a reply that is not an object", () => {
    expect(asWorkflow(null)).toBeNull();
    expect(asWorkflow([])).toBeNull();
  });
});

describe("move", () => {
  it("moves an item up and down", () => {
    expect(move(["a", "b", "c"], 1, 0)).toEqual(["b", "a", "c"]);
    expect(move(["a", "b", "c"], 1, 2)).toEqual(["a", "c", "b"]);
  });
});

describe("workflow drafts across sign-in", () => {
  it("keeps a plain draft and leaves out a slot whose text looks like a secret", () => {
    const delivery = { form: "steps" as const, mode: "merge" as const, skill: "", json: '[{"run":"deploy --token ghp_abcdefghijklmnop"}]', jsonEdited: true };
    const st = { ...EMPTY_STATE, draft: { review: "sol-loop", delivery }, dirty: { review: true, delivery: true } };
    const s = wfStash(st);
    expect(s).toEqual({ draft: { review: "sol-loop" }, held: ["delivery"] });
    expect(JSON.stringify(s)).not.toContain("ghp_");
    const back = wfRestore(s);
    expect(back.draft).toEqual({ review: "sol-loop" });
    expect(back.dirty).toEqual({ review: true });
    expect(back.msg.delivery).toEqual({ text: "Your edit from before you signed in was not kept: it may hold a secret.", tone: "bad" });
  });
});

describe("tiers and roles helpers", () => {
  const MODELS = {
    providers: [
      { id: "codex-a", models: [{ id: "gpt-6.2-sol", efforts: ["low", "high"], defaultEffort: "high" }] },
      { id: "claude-a", models: [{ id: "claude-opus-5-5", efforts: ["high"], defaultEffort: "high" }] },
    ],
    pools: [{ name: "opus", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-a" }] }],
  };

  it("parses tiers, tiersProblems and repo role groups from workflow view", () => {
    const d = data(
      {},
      {
        tiers: [
          {
            name: "senior",
            builtin: true,
            set: false,
            editable: true,
            value: null,
            default: { model: "claude-opus-5-5", effort: "high" },
            defaultLine: "claude-opus-5-5 effort high",
            source: "built-in tier",
            target: "claude-opus-5-5 effort high",
            line: "claude-opus-5-5 effort high",
            problems: [],
          },
          {
            name: "deep",
            builtin: false,
            set: true,
            editable: true,
            value: { pool: "opus" },
            default: null,
            defaultLine: null,
            source: "user tier",
            target: "pool opus",
            line: "pool opus",
            problems: ["tier deep: pool opus is down"],
          },
        ],
        tiersProblems: ["workflow.json.tiers: duplicate key"],
        roles: [
          {
            projectId: "p1",
            title: "Widgets",
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: ".inspan.json",
            roles: [
              {
                role: "design",
                description: "System design",
                side: "worker",
                needs: ["long-context", "reasoning"],
                tier: "senior",
                seats: 2,
                minFamilies: 2,
                binding: null,
                source: "default",
                via: "models.worker",
                target: "claude-opus-5-5 effort high",
                line: "role design: worker side, tier senior; models.worker: claude-opus-5-5 effort high [default]",
                info: ["role design: built-in tier senior cannot run, so it resolves through models.worker"],
                problems: ["role design: needs 2 families"],
                warnings: ["role design: review not independent"],
              },
            ],
            unusedBindings: [
              {
                role: "legacy",
                binding: { tier: "fast" },
                editable: true,
                unused: true,
                warning: "binding is unused",
                problems: [],
              },
            ],
            problems: [".inspan.json: minor catalog note"],
          },
        ],
      },
    );
    expect(d.tiers).toHaveLength(2);
    expect(d.tiers[0]).toMatchObject({ name: "senior", builtin: true, set: false, defaultLine: "claude-opus-5-5 effort high" });
    expect(d.tiers[1]).toMatchObject({ name: "deep", builtin: false, set: true, problems: ["tier deep: pool opus is down"] });
    expect(d.tiersProblems).toEqual(["workflow.json.tiers: duplicate key"]);
    expect(d.roles[0]?.roles[0]).toMatchObject({
      role: "design",
      needs: ["long-context", "reasoning"],
      seats: 2,
      minFamilies: 2,
      via: "models.worker",
      problems: ["role design: needs 2 families"],
      warnings: ["role design: review not independent"],
    });
    expect(d.roles[0]?.unusedBindings[0]).toMatchObject({ role: "legacy", unused: true, warning: "binding is unused" });
    expect(roleTargetExists(d, "acme/widgets", "design")).toBe(true);
    expect(roleTargetExists(d, "acme/widgets", "legacy")).toBe(true);
    expect(roleTargetExists(d, "acme/widgets", "other")).toBe(false);
    expect(roleTargetExists(d, "acme/other", "design")).toBe(false);
  });

  it("labels sources, fallback badges and binding summaries", () => {
    expect(sourceLabel("built-in tier")).toBe("built-in default");
    expect(sourceLabel("user tier")).toBe("user tier");
    expect(sourceLabel("role binding")).toBe("role binding");
    expect(bindingSummary({ tier: "senior" })).toBe("tier senior");
    expect(bindingSummary({ pool: "opus" })).toBe("pool opus");
    expect(bindingSummary([{ provider: "codex-a", model: "gpt-6.2-sol", effort: "high" }, { pool: "opus" }])).toBe("codex-a/gpt-6.2-sol high, pool opus");
    expect(bindingSummary(null)).toBe("");

    const baseRole = {
      role: "design",
      description: "",
      side: "worker",
      needs: [],
      tier: "senior",
      seats: 1,
      minFamilies: 1,
      set: false,
      binding: null,
      source: "default",
      via: "models.worker",
      target: "",
      line: "",
      info: [],
      problems: [],
      warnings: [],
    };
    expect(roleFallbackLabel(baseRole)).toBe("Fallback to models.worker");
    expect(roleFallbackLabel({ ...baseRole, via: "tiers.senior", source: "built-in tier" })).toBe("Built-in default");
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: { tier: "senior" }, via: "tiers.senior", source: "built-in tier" })).toBe("");
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: { pool: "opus" }, via: "roles.design", source: "role binding" })).toBe("");
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: null, via: "tiers.senior", source: "built-in tier" })).toBe("Built-in default");
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: "bad", via: "tiers.senior", source: "built-in tier" })).toBe("Built-in default");
    // S12: malformed binding mixing tier + pool falls back to declared built-in tier (both via effective.binding and fallback check).
    const mixed = { tier: "senior", pool: "opus" };
    expect(bindingSummary(mixed)).toBe('{"tier":"senior","pool":"opus"}');
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: mixed, effectiveBinding: null, via: "tiers.senior", source: "built-in tier" })).toBe("Built-in default");
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: mixed, via: "tiers.senior", source: "built-in tier" })).toBe("Built-in default");
    expect(roleFallbackLabel({ ...baseRole, set: true, binding: { tier: "senior" }, effectiveBinding: { tier: "senior" }, via: "tiers.senior", source: "built-in tier" })).toBe("");
  });

  it("validates custom tier names and checks case-insensitive collisions", () => {
    const existing = [
      { name: "senior", builtin: true, set: false, editable: true, value: null, defaultValue: null, defaultLine: "", source: "", target: "", line: "", problems: [] },
      { name: "Deep-Review", builtin: false, set: true, editable: true, value: null, defaultValue: null, defaultLine: "", source: "", target: "", line: "", problems: [] },
    ];
    expect(tierNameProblem("", existing)).toBe("Give the tier a name.");
    expect(tierNameProblem("bad name", existing)).toMatch(/letters, digits/);
    expect(tierNameProblem("-leading", existing)).toMatch(/starting with a letter or digit/);
    expect(tierNameProblem("a".repeat(65), existing)).toMatch(/at most 64/);
    expect(tierNameProblem("SENIOR", existing)).toBe("Tier senior already exists; edit it in the list.");
    expect(tierNameProblem("deep-review", existing)).toBe("Tier Deep-Review already exists; edit it in the list.");
    expect(tierNameProblem("fast-2.0_beta", existing)).toBe("");
  });

  it("builds tier choices and keeps an undefined saved tier visible", () => {
    const tiers = [
      { name: "senior", builtin: true, set: false, editable: true, value: null, defaultValue: null, defaultLine: "", source: "built-in tier", target: "claude-opus-5-5", line: "", problems: [] },
      { name: "bad tier", builtin: false, set: true, editable: false, value: null, defaultValue: null, defaultLine: "", source: "inactive", target: "", line: "", problems: [] },
      { name: "deep", builtin: false, set: true, editable: true, value: null, defaultValue: null, defaultLine: "", source: "user tier", target: "pool opus", line: "", problems: [] },
    ];
    expect(tierChoice(tiers, "deep").options).toEqual([
      { value: "senior", label: "senior (claude-opus-5-5)" },
      { value: "deep", label: "deep (pool opus)" },
    ]);
    expect(tierChoice(tiers, "ghost").options).toEqual([
      { value: "senior", label: "senior (claude-opus-5-5)" },
      { value: "deep", label: "deep (pool opus)" },
      { value: "ghost", label: "ghost (not defined)" },
    ]);
  });

  it("seeds, switches, validates and serializes binding drafts for models, pools, tiers and lists", () => {
    const tiers = [
      { name: "senior", builtin: true, set: false, editable: true, value: null, defaultValue: { model: "claude-opus-5-5", effort: "high" }, defaultLine: "", source: "built-in tier", target: "claude-opus-5-5", line: "", problems: [] },
      { name: "deep", builtin: false, set: true, editable: true, value: { pool: "opus" }, defaultValue: null, defaultLine: "", source: "user tier", target: "pool opus", line: "", problems: [] },
    ];

    // Offered built-in default seeds directly; unoffered falls back to settled provider/model.
    const offeredDefault = bindingDraftFrom(undefined, MODELS, { allowTier: false, fallbackValue: { model: "claude-opus-5-5", effort: "high" } });
    expect(offeredDefault.mode).toBe("model");
    expect(offeredDefault.single).toMatchObject({ provider: "", model: "claude-opus-5-5", effort: "high" });
    expect(bindingPayload(offeredDefault)).toEqual({ mode: "model", model: "claude-opus-5-5", effort: "high" });

    const unofferedDefault = bindingDraftFrom(undefined, MODELS, { allowTier: false, fallbackValue: { model: "missing-model" } });
    expect(unofferedDefault.single).toMatchObject({ provider: "codex-a", model: "gpt-6.2-sol", effort: "" });

    // Tier binding normalizes case against known tiers.
    const tierDraft = bindingDraftFrom({ tier: "DEEP" }, MODELS, { allowTier: true, tiers });
    expect(tierDraft.mode).toBe("tier");
    expect(tierDraft.tier).toBe("deep");
    expect(bindingPayload(tierDraft)).toEqual({ tier: "deep" });

    // Pool binding -> switch to list preserves the pool entry.
    const poolDraft = bindingDraftFrom({ pool: "opus" }, MODELS, { allowTier: false });
    expect(poolDraft.mode).toBe("pool");
    expect(bindingPayload(poolDraft)).toEqual({ mode: "pool", pool: "opus" });
    const listDraft = switchBindingMode(poolDraft, "list", MODELS, tiers);
    expect(listDraft.mode).toBe("list");
    expect(listDraft.list).toEqual([{ mode: "pool", provider: "", model: "", effort: "", pool: "opus" }]);
    expect(bindingPayload(listDraft)).toEqual([{ mode: "pool", pool: "opus" }]);

    // Validation & row errors.
    expect(bindingProblem({ mode: "tier", single: offeredDefault.single, tier: "", list: [] })).toBe("Choose a tier.");
    expect(bindingProblem({ mode: "model", single: { mode: "model", provider: "", model: "", effort: "", pool: "" }, tier: "", list: [] })).toBe("Choose a model.");
    expect(bindingProblem({ mode: "pool", single: { mode: "pool", provider: "", model: "", effort: "", pool: "" }, tier: "", list: [] })).toBe("Choose a pool.");
    expect(bindingProblem({ mode: "list", single: offeredDefault.single, tier: "", list: [] })).toBe("Add at least one model or pool.");
    expect(
      bindingProblem({
        mode: "list",
        single: offeredDefault.single,
        tier: "",
        list: [
          { mode: "pool", provider: "", model: "", effort: "", pool: "opus" },
          { mode: "model", provider: "", model: "", effort: "", pool: "" },
        ],
      }),
    ).toBe("Give entry 2 a model.");
    expect(bindingRowErrors("tier deep", "tier deep 2: pool missing is not in inspan's config")).toEqual({ 1: "pool missing is not in inspan's config" });
    expect(bindingRowErrors("role design", "role design: bad")).toEqual({});
    expect(valueHoldsSecret(["ghp_abcdefghijklmnop"])).toBe(true);
    expect(valueHoldsSecret(["deep-review"])).toBe(false);
  });

  it("preserves provider-kind selectors across choices and settling", () => {
    const withDrivers = {
      providers: [
        { id: "codex-a", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["low", "high"], defaultEffort: "high" }] },
        { id: "claude-1", driver: "claudeAgent", models: [{ id: "claude-opus-5-5", efforts: ["high"], defaultEffort: "high" }] },
      ],
      pools: [],
    };
    expect(bindingProviderChoice(withDrivers, "claudeAgent").options).toContainEqual({
      value: "claudeAgent",
      label: "claudeAgent (any claudeAgent instance)",
    });
    expect(bindingModelChoice(withDrivers, "claudeAgent").options).toEqual([{ value: "claude-opus-5-5", label: "claude-opus-5-5" }]);
    expect(bindingModelOf(withDrivers, "claudeAgent", "claude-opus-5-5")?.id).toBe("claude-opus-5-5");
    expect(
      settleBindingRow(withDrivers, { mode: "model", provider: "codex", model: "gpt-6.2-sol", effort: "low", pool: "" }),
    ).toEqual({ mode: "model", provider: "codex", model: "gpt-6.2-sol", effort: "low", pool: "" });

    // Instance ID colliding with driver kind: expose models/efforts from all matching instances and label driver-wide.
    const colliding = {
      instanceLabels: { codex: "Codex", "codex-b": "Codex B" },
      providers: [
        { id: "codex", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["high"], defaultEffort: "high" }] },
        { id: "codex-b", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["medium", "high"], defaultEffort: "high" }, { id: "o3", efforts: ["high"], defaultEffort: "high" }] },
      ],
      pools: [],
    };
    expect(isDriverWideProvider(colliding, "codex")).toBe(true);
    expect(isDriverWideProvider(colliding, "codex-b")).toBe(false);
    expect(bindingProviderChoice(colliding, "codex").options).toContainEqual({
      value: "codex",
      label: "Codex (any codex instance)",
    });
    expect(bindingModelChoice(colliding, "codex").options).toEqual([
      { value: "gpt-6.2-sol", label: "gpt-6.2-sol" },
      { value: "o3", label: "o3" },
    ]);
    expect(bindingModelOf(colliding, "codex", "gpt-6.2-sol")?.efforts).toEqual(["high", "medium"]);
    expect(
      settleBindingRow(colliding, { mode: "model", provider: "codex", model: "o3", effort: "high", pool: "" }),
    ).toEqual({ mode: "model", provider: "codex", model: "o3", effort: "high", pool: "" });
  });

  it("preserves empty-string tier names and unused role keys as read-only rows with problems", () => {
    const parsed = asWorkflow({
      configPath: "/cfg/workflow.json",
      slots: {},
      tiers: [
        {
          name: "",
          builtin: false,
          set: true,
          editable: false,
          value: { model: "gpt-6.2-sol" },
          default: null,
          defaultLine: null,
          source: "inactive",
          target: "",
          line: "",
          problems: ['tiers."": tier name cannot be empty'],
        },
      ],
      roles: [
        {
          projectId: null,
          title: null,
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: null,
          roles: [],
          unusedBindings: [
            {
              role: "",
              editable: false,
              unused: false,
              binding: { tier: "senior" },
              warning: null,
              problems: ['repos["acme/widgets"].roles."": role name cannot be empty'],
            },
          ],
          problems: [],
        },
      ],
    });
    expect(parsed?.tiers).toHaveLength(1);
    expect(parsed?.tiers[0]).toMatchObject({ name: "", editable: false, problems: ['tiers."": tier name cannot be empty'] });
    expect(parsed?.roles[0]?.unusedBindings).toHaveLength(1);
    expect(parsed?.roles[0]?.unusedBindings[0]).toMatchObject({
      role: "",
      editable: false,
      problems: ['repos["acme/widgets"].roles."": role name cannot be empty'],
    });
  });

  it("anchors and validates role targets across multiple checkouts sharing an origin", () => {
    const multi = data(
      {},
      {
        roles: [
          {
            projectId: "p1",
            title: "Widgets A",
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: ".inspan.json",
            roles: [{ role: "design", description: "", side: "worker", needs: [], tier: null, seats: 1, minFamilies: 1, set: false, binding: null, source: "default", via: "models.worker", target: "", line: "", info: [], problems: [], warnings: [] }],
            unusedBindings: [],
            problems: [],
          },
          {
            projectId: "p2",
            title: "Widgets B",
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: ".inspan.json",
            roles: [
              { role: "design", description: "", side: "worker", needs: [], tier: null, seats: 1, minFamilies: 1, set: false, binding: null, source: "default", via: "models.worker", target: "", line: "", info: [], problems: [], warnings: [] },
              { role: "sec", description: "", side: "reviewer", needs: [], tier: null, seats: 1, minFamilies: 1, set: false, binding: null, source: "default", via: "models.reviewer", target: "", line: "", info: [], problems: [], warnings: [] },
            ],
            unusedBindings: [],
            problems: [],
          },
        ],
      },
    );
    expect(roleTargetExists(multi, "acme/widgets", "sec")).toBe(true);
    expect(roleTargetExists(multi, "acme/widgets", "sec", "p2")).toBe(true);
    expect(roleTargetExists(multi, "acme/widgets", "sec", "p1")).toBe(false);
    expect(resolveRoleAnchor(multi, { projectId: "p2", repo: "acme/widgets", role: "design", isUnused: false })).toEqual({ projectId: "p2", repo: "acme/widgets", isUnused: false, role: "design" });
    expect(resolveRoleAnchor(multi, { projectId: "p1", repo: "acme/widgets", role: "design", isUnused: false })).toEqual({ projectId: "p1", repo: "acme/widgets", isUnused: false, role: "design" });
    // Surviving checkout re-anchors when original checkout disappears (S2).
    expect(resolveRoleAnchor(multi, { projectId: "gone", repo: "acme/widgets", role: "design", isUnused: false })).toEqual({ projectId: "p1", repo: "acme/widgets", isUnused: false, role: "design" });
    expect(resolveRoleAnchor(multi, { projectId: "gone", repo: "acme/widgets", role: "sec", isUnused: false })).toEqual({ projectId: "p2", repo: "acme/widgets", isUnused: false, role: "sec" });

    // S2: Prefer surviving declaration over checkout A's unused row, and match declared roles case-insensitively.
    const movedCase = data(
      {},
      {
        roles: [
          {
            projectId: "p1",
            title: "Widgets A",
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: ".inspan.json",
            roles: [],
            unusedBindings: [{ role: "design", editable: true, unused: true, binding: { tier: "senior" }, warning: null, problems: [] }],
            problems: [],
          },
          {
            projectId: "p2",
            title: "Widgets B",
            repo: "Acme/Widgets",
            key: "Acme/Widgets",
            editable: true,
            catalog: ".inspan.json",
            roles: [
              { role: "Design", description: "", side: "worker", needs: [], tier: null, seats: 1, minFamilies: 1, set: false, binding: null, source: "default", via: "models.worker", target: "", line: "", info: [], problems: [], warnings: [] },
            ],
            unusedBindings: [],
            problems: [],
          },
        ],
      },
    );
    expect(resolveRoleAnchor(movedCase, { projectId: "p1", repo: "acme/widgets", role: "design", isUnused: false })).toEqual({
      projectId: "p2",
      repo: "Acme/Widgets",
      isUnused: false,
      role: "Design",
    });
    expect(resolveRoleAnchor(movedCase, { projectId: "gone", repo: "acme/widgets", role: "design", isUnused: false })).toEqual({
      projectId: "p2",
      repo: "Acme/Widgets",
      isUnused: false,
      role: "Design",
    });

    // S2: When both design and Design are saved, checkout B lists design as unused alongside Design; anchor to exact unused design.
    const bothSaved = data(
      {},
      {
        roles: [
          {
            projectId: "p2",
            title: "Widgets B",
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: ".inspan.json",
            roles: [
              { role: "Design", description: "", side: "worker", needs: [], tier: null, seats: 1, minFamilies: 1, set: true, binding: { tier: "mid" }, source: "built-in tier", via: "tiers.mid", target: "", line: "", info: [], problems: [], warnings: [] },
            ],
            unusedBindings: [{ role: "design", editable: true, unused: true, binding: { tier: "senior" }, warning: null, problems: [] }],
            problems: [],
          },
        ],
      },
    );
    expect(resolveRoleAnchor(bothSaved, { projectId: "p1", repo: "acme/widgets", role: "design", isUnused: false })).toEqual({
      projectId: "p2",
      repo: "acme/widgets",
      isUnused: true,
      role: "design",
    });

    // Declared-role draft never re-anchors onto a saved-only row when projectsError is set (S4).
    const withProjErr = data(
      {},
      {
        projectsError: "T3 offline",
        roles: [
          {
            projectId: null,
            title: null,
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: null,
            roles: [],
            unusedBindings: [{ role: "design", editable: true, unused: false, binding: { tier: "senior" }, warning: null, problems: [] }],
            problems: [],
          },
        ],
      },
    );
    expect(resolveRoleAnchor(withProjErr, { projectId: "p1", repo: "acme/widgets", role: "design", isUnused: false })).toBeNull();
    // Saved-only unused binding still anchors to its own saved-only group under projectsError.
    expect(resolveRoleAnchor(withProjErr, { projectId: null, repo: "acme/widgets", role: "design", isUnused: true })).toEqual({
      projectId: null,
      repo: "acme/widgets",
      isUnused: true,
      role: "design",
    });
  });
});
