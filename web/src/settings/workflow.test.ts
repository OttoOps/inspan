import { describe, expect, it } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import {
  EMPTY_STATE,
  WF_NONE,
  applySnapshot,
  asWorkflow,
  currentLine,
  draftProblem,
  draftsFrom,
  editDraft,
  jsonProblem,
  move,
  options,
  overridesFor,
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

  it("strips the slot prefix from the current line and lists repo overrides", () => {
    const d = data(
      {},
      {
        repoOverrides: [
          { slot: "review", source: ".inspan.json", title: "inspan", repo: "o/inspan", line: "review: sol-loop [.inspan.json]" },
          { slot: null, source: "AGENTS.md", title: "web", repo: null, error: "bad table" },
          { slot: "passes", source: "user", title: "x", repo: "o/x", line: "passes: a" },
        ],
      },
    );
    expect(currentLine(d, "review")).toBe("code-review [default]");
    expect(overridesFor(d, "review")).toEqual([
      { text: "inspan (o/inspan): .inspan.json sets sol-loop [.inspan.json]", bad: false },
      { text: "web: AGENTS.md - bad table", bad: true },
    ]);
    expect(overridesFor(d, "passes")[1]).toEqual({ text: "x (o/x): user config sets a", bad: false });
  });

  it("lists only the reviewer model's own repo overrides, without its line prefix", () => {
    const d = data(
      { reviewer: { set: false, value: null, line: "model reviewer: unset (the review skill's own default) [default]" } },
      {
        repoOverrides: [
          { slot: null, source: "AGENTS.md", title: "web", repo: null, error: "bad table" },
          { slot: "reviewer", source: ".inspan.json", title: "inspan", repo: "o/inspan", line: "model reviewer: pool opus [.inspan.json]" },
        ],
      },
    );
    expect(currentLine(d, "reviewer")).toBe("model reviewer: unset (the review skill's own default) [default]");
    expect(overridesFor(d, "reviewer")).toEqual([{ text: "inspan (o/inspan): .inspan.json sets pool opus [.inspan.json]", bad: false }]);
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
