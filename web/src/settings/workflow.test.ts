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
  rowErrors,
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
  });

  it("names what blocks a save", () => {
    expect(draftProblem("review", { review: "" })).toBe("Choose a reviewer, or none.");
    expect(draftProblem("review", { review: WF_NONE })).toBe("");
    expect(draftProblem("credentials", { credentials: [{ match: "m", skill: "s" }, { match: "m", skill: "" }] })).toBe("Give row 2 a pattern and a skill.");
    expect(draftProblem("delivery", { delivery: { ...all.delivery, mode: "tag-deploy" } })).toBe("Choose the deploy skill.");
    expect(draftProblem("delivery", { delivery: { ...all.delivery, form: "steps", json: "[]" } })).toBe("The delivery block must be a JSON object.");
    expect(draftProblem("passes", { passes: [] })).toBe("");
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
});

describe("row errors", () => {
  it("maps credential field errors to their rows", () => {
    const msg = "workflow config invalid: config.json.credentials[0].match: bad regex; credentials[2]: unknown key; config.json.credentials[0].skill: missing";
    expect(rowErrors("credentials", msg)).toEqual({ 0: "bad regex; missing", 2: "unknown key" });
    expect(rowErrors("passes", msg)).toEqual({});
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
