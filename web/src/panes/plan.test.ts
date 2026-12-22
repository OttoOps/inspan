import { describe, expect, it } from "vitest";
import type { BulkFlowResponse } from "../api/generated/BulkFlowResponse";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import { flowView } from "../test/fixtures";
import { blocked, issue, ref, run } from "../test/flow";
import { node } from "../test/tickets";
import { candidates, coveredRepos, effectOf, epicPick, itemResults, laneNamed, optInRule, planForecast, planItem, planRefs, policyLines, predictedPlace, runPicks, search, searchRuns, UNCOVERED_LOCK } from "./plan";

const open = (n: number, over: Partial<GraphNode> = {}) => node(n, null, { ticket: null, optIn: { on: false, inFlow: false }, ...over });

function view(over: Partial<FlowView> = {}): FlowView {
  return flowView({
    launch: "ask",
    queue: [issue(1, { priority: "high", milestone: { title: "M1", dueOn: "2026-12-20T00:00:00Z" } }), issue(2)],
    blocked: [blocked(3, { blockers: [ref(9)] })],
    skipped: [issue(4)],
    graph: {
      nodes: [
        open(1, { optIn: { on: true, inFlow: true } }),
        open(2, { optIn: { on: true, inFlow: true } }),
        open(3, { optIn: { on: true, inFlow: true }, blockedBy: ["acme/widgets#9"] }),
        open(4, { optIn: { on: true, inFlow: true } }),
        open(5, { priority: "low", blockedBy: ["acme/widgets#9", "acme/widgets#10"] }),
        open(6, { subIssues: ["acme/widgets#7", "acme/widgets#8"] }),
        open(9, { title: "Blocker nine" }),
        open(10, { state: "closed" }),
        open(11, { ticket: { thread: "th-11", link: null, status: "running" }, optIn: { on: false, inFlow: false, locked: "A ticket is running for this issue" } }),
        open(12, { repo: "acme/other", id: "acme/other#12", label: "other#12", optIn: { on: false, inFlow: false, locked: UNCOVERED_LOCK } }),
        open(13, { state: "closed", optIn: { on: false, inFlow: false, locked: "Closed issues stay out of the flow" } }),
      ],
      edges: [],
      warnings: [],
    },
    ...over,
  });
}

const ctx = (v: FlowView | null = view(), flowOn = true) => ({ flowOn, v });

describe("plan items", () => {
  it("places a ready issue in the queue with its ordering inputs", () => {
    const i = planItem("acme/widgets#1", ctx())!;
    expect(i).toMatchObject({ key: "acme/widgets#1", ref: "acme/widgets#1", label: "acme/widgets#1", state: "ready", line: "In the queue: 1st of 2 ready.", add: { ok: false, why: "Already in the queue." }, launch: { ok: true } });
    expect(i.order).toBe("priority high · milestone M1, due 2026-12-20 · opened 2026-12-01");
  });

  it("reads a pasted GitHub URL like a typed reference", () => {
    expect(planItem("https://github.com/acme/widgets/issues/2", ctx())).toMatchObject({ key: "acme/widgets#2", state: "ready", line: "In the queue: 2nd of 2 ready." });
  });

  it("names the blockers of a waiting issue", () => {
    expect(planItem("acme/widgets#3", ctx())).toMatchObject({ state: "blocked", blockers: ["acme/widgets#9"], line: "In the queue, but held: blocked by widgets#9." });
    const conflicted = view({ blocked: [blocked(3, { fileConflicts: [{ ...ref(2), files: ["src/a.rs"] }], unresolved: ["acme/gone#1"] })] });
    expect(planItem("acme/widgets#3", ctx(conflicted))!.line).toBe("In the queue, but held: file conflict with widgets#2 (src/a.rs); unresolved: acme/gone#1.");
  });

  it("explains a skipped issue", () => {
    expect(planItem("acme/widgets#4", ctx())!.line).toMatch(/skipped on a launch card/);
  });

  it("offers the opt-in for an issue outside the queue and lists its open blockers only", () => {
    const i = planItem("acme/widgets#5", ctx())!;
    expect(i).toMatchObject({ state: "optedOut", add: { ok: true }, launch: { ok: true }, blockers: ["acme/widgets#9"] });
    expect(i.order).toBe("priority low · no milestone");
  });

  it("refuses both actions for running and closed issues", () => {
    expect(planItem("acme/widgets#11", ctx())).toMatchObject({ state: "running", add: { ok: false }, launch: { ok: false, why: "A ticket is already open for it." } });
    expect(planItem("acme/widgets#13", ctx())).toMatchObject({ state: "closed", add: { ok: false }, launch: { ok: false, why: "It is closed." } });
  });

  it("says why an issue outside coverage cannot join the queue, and still launches", () => {
    expect(planItem("acme/other#12", ctx())).toMatchObject({ state: "uncovered", add: { ok: false, why: `${UNCOVERED_LOCK}.` }, launch: { ok: true } });
    expect(planItem("acme/elsewhere#1", ctx())).toMatchObject({ state: "unread", line: expect.stringMatching(/the flow may not cover acme\/elsewhere/), add: { ok: false }, launch: { ok: true } });
  });

  it("does not offer the label to an issue that has it but misses the milestone", () => {
    const v = view({ graph: { ...view().graph!, nodes: [open(5, { optIn: { on: true, inFlow: false } })] } });
    expect(planItem("acme/widgets#5", ctx(v))).toMatchObject({ state: "locked", add: { ok: false, why: expect.stringMatching(/milestone/) } });
  });

  it("reads a pasted URL the way the browser resolves it", () => {
    expect(planItem("https://github.com/acme/widgets/issues/5/../../../other/issues/6", ctx())).toMatchObject({ key: "acme/other#6", ref: "acme/other#6" });
  });

  it("names the flow run that holds a ready issue and leaves it out of the ordinary order", () => {
    const v = view({ runs: [run("r1", "paused", { members: [{ status: "ready", why: "", id: "acme/widgets#1", repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "" }] })] });
    expect(planItem("acme/widgets#1", ctx(v))).toMatchObject({ state: "held", line: expect.stringMatching(/^Ready, but held by the paused .* flow run until it resumes or is cancelled,/) });
    expect(planItem("acme/widgets#1", ctx(v))!.line).not.toMatch(/launches/);
    expect(planItem("acme/widgets#2", ctx(v))!.line).toBe("In the queue: 1st of 1 ready outside flow runs.");
  });

  it("reads a pasted URL with a default port or dot segments as one reference", () => {
    expect(planRefs("https://github.com:443/acme/widgets/issues/5 https://github.com/acme/./widgets/issues/6")).toEqual({ refs: ["https://github.com/acme/widgets/issues/5", "https://github.com/acme/widgets/issues/6"], bad: [] });
  });

  it("says a cancelled run holds an issue until its label comes off", () => {
    const v = view({ runs: [run("r2", "cancelled", { held: ["acme/widgets#1"] })] });
    expect(planItem("acme/widgets#1", ctx(v))!.line).toMatch(/held by the cancelled .* flow run until its opt-in label comes off/);
  });

  it("keeps Jira context paths that differ only by case apart", () => {
    expect(planItem("https://jira.example.com/A/browse/PROJ-1", ctx())!.key).not.toBe(planItem("https://jira.example.com/a/browse/PROJ-1", ctx())!.key);
  });

  it("keeps Jira sites and GitLab ports apart", () => {
    expect(planItem("https://jira.example.com/a/browse/PROJ-1", ctx())!.key).not.toBe(planItem("https://jira.example.com/b/browse/PROJ-1", ctx())!.key);
    expect(planItem("https://gitlab.example.com/g/w/-/issues/4", ctx())!.key).not.toBe(planItem("https://gitlab.example.com:8443/g/w/-/issues/4", ctx())!.key);
  });

  it("asks for a fresh read when a covered issue is missing from the last one", () => {
    expect(planItem("acme/widgets#77", ctx())).toMatchObject({ state: "unread", add: { ok: false }, launch: { ok: true } });
  });

  it("marks an epic as one issue, not its sub-issues", () => {
    expect(planItem("acme/widgets#6", ctx())!.subIssues).toBe(2);
  });

  it("sends a Jira or GitLab reference to Launch", () => {
    expect(planItem("PROJ-12", ctx())).toMatchObject({ github: false, state: "other", add: { ok: false }, launch: { ok: false } });
    expect(planItem("https://gitlab.example.com/g/widgets/-/issues/4", ctx())).toMatchObject({ github: false, word: "GitLab" });
  });

  it("works with the flow queue off: launch only", () => {
    expect(planItem("acme/widgets#5", ctx(null, false))).toMatchObject({ state: "noFlow", add: { ok: false, why: "The flow queue is off." }, launch: { ok: true } });
  });

  it("rejects text that is not a reference", () => {
    expect(planItem("fix the login page", ctx())).toBeNull();
    expect(planRefs("acme/widgets#1, acme/widgets#2")).toEqual({ refs: ["acme/widgets#1", "acme/widgets#2"], bad: [] });
    expect(planRefs("https://github.com/acme/widgets/issues/5?labels=bug,triage")).toEqual({ refs: ["https://github.com/acme/widgets/issues/5?labels=bug,triage"], bad: [] });
    expect(planRefs("https://github.com/acme/widgets/issues/5,acme/widgets#6")).toEqual({ refs: ["https://github.com/acme/widgets/issues/5", "acme/widgets#6"], bad: [] });
    expect(planRefs("login page")).toEqual({ refs: [], bad: ["login page"] });
  });
});

describe("policy", () => {
  it("explains each launch setting and the opt-in rule", () => {
    expect(policyLines(ctx())[0]).toMatch(/^Launch is ask: .*launch card in Needs you/);
    expect(policyLines(ctx(view({ launch: "auto" })))[0]).toMatch(/^Launch is auto: .*can start work on its own\.$/);
    expect(policyLines(ctx(view({ launch: "off" })))[0]).toMatch(/^Launch is off: .*Only Launch now starts work\.$/);
    expect(policyLines(ctx(view({ launch: "ask" })))[0]).toMatch(/Members of an active flow run launch on their own, with no card\./);
    expect(policyLines(ctx())[1]).toMatch(/opt-in label/);
    expect(policyLines(ctx()).at(-2)).toMatch(/The order you pick issues in here changes nothing\.$/);
    expect(policyLines(ctx()).at(-1)).toMatch(/^A flow run takes one epic's open sub-issues or one lane's issues .*only once you preview it and confirm\.$/);
    expect(policyLines(ctx(view({ launch: "off" }))).at(-1)).toMatch(/launch is off, so a run would launch nothing\.$/);
    expect(policyLines(ctx(null, false))).toEqual([expect.stringMatching(/^The flow queue is off/)]);
    expect(policyLines(ctx(view({ enabled: false })))[0]).toMatch(/not enabled/);
  });

  it("tells a label opt-in from a milestone-only or missing one", () => {
    expect(optInRule(view())).toBe("label");
    const nodes = view().graph!.nodes;
    expect(optInRule(view({ graph: { nodes: nodes.map((n) => ({ ...n, optIn: { on: false, inFlow: false, locked: "flow.optIn sets no label to toggle" } })), edges: [], warnings: [] } }))).toBe("fixed");
    expect(optInRule(view({ graph: { nodes: nodes.map((n) => ({ ...n, optIn: null })), edges: [], warnings: [] } }))).toBe("none");
  });

  it("collects the covered repositories", () => {
    expect([...coveredRepos(view())]).toEqual(["acme/widgets"]);
  });

  it("describes each action's effect before any write", () => {
    const items = ["acme/widgets#5", "acme/widgets#1", "acme/widgets#11"].map((r) => planItem(r, ctx())!);
    expect(effectOf("addToFlow", items, ctx())).toBe(
      "Adds the flow's opt-in label to 1 issue on GitHub. Each joins the queue in the flow's own order once it also meets any other opt-in filter the flow sets, such as a milestone. Once one is ready and first in line with a flow slot free, a launch card asks you in Needs you. An issue with open blockers waits in Blocked by dependency until they close. 2 picked issues stay as they are.",
    );
    expect(effectOf("addToFlow", items, ctx(view({ launch: "auto" })))).toMatch(/the flow launches it on its own\./);
    expect(effectOf("launch", items, ctx())).toMatch(/^Starts 2 tickets now, one per issue, outside the queue's order.* acme\/widgets#5 is held by blockers or conflicts and launches anyway\. 1 picked issue stays as it is\.$/);
    expect(effectOf("launch", items, { ...ctx(), room: 0 })).toMatch(/No ticket slot is free now, so the board will refuse these launches\./);
    expect(effectOf("launch", items, { ...ctx(), room: 1 })).toMatch(/Only 1 ticket slot is free now\. The planner sends them in the order picked, and the board refuses the rest\./);
  });
});

describe("picking", () => {
  it("lists the flow's open issues once, queue first, and searches them", () => {
    const list = candidates(view());
    expect(list.slice(0, 4).map((c) => [c.label, c.where])).toEqual([
      ["acme/widgets#1", "Ready"],
      ["acme/widgets#2", "Ready"],
      ["acme/widgets#3", "Waiting"],
      ["acme/widgets#4", "Skipped"],
    ]);
    expect(list.map((c) => c.label)).not.toContain("acme/widgets#10");
    expect(list.find((c) => c.label === "acme/widgets#11")?.where).toBe("Running");
    expect(search(list, "blocker nine").map((c) => c.label)).toEqual(["acme/widgets#9"]);
    expect(search(list, "widgets#5").map((c) => c.label)).toEqual(["acme/widgets#5"]);
  });
});

describe("results", () => {
  it("keeps one result per issue", () => {
    const res: BulkFlowResponse = {
      ok: false,
      action: "addToFlow",
      flow: null,
      results: [
        { issue: "acme/widgets#5", ok: true, status: "added", permission: false },
        { issue: "acme/widgets#6", ok: true, status: "unchanged", permission: false },
        { issue: "Acme/Widgets#7", ok: false, status: "error", error: "no access", permission: true },
      ],
    };
    const m = itemResults("addToFlow", res);
    expect([...m]).toEqual([
      ["acme/widgets#5", { ok: true, text: "Added the opt-in label.", action: "addToFlow", retry: false }],
      ["acme/widgets#6", { ok: true, text: "Already had the opt-in label.", action: "addToFlow", retry: false }],
      ["acme/widgets#7", { ok: false, text: "[permission] no access", action: "addToFlow", retry: true }],
    ]);
  });

  it("does not offer a retry for a launch T3 has not confirmed", () => {
    const res: BulkFlowResponse = { ok: false, action: "launch", flow: null, results: [{ issue: "acme/widgets#5", ok: false, status: "error", error: "unconfirmed", permission: false, launch: { ok: false, pending: true } }] };
    expect(itemResults("launch", res).get("acme/widgets#5")).toMatchObject({ ok: false, retry: false, text: expect.stringMatching(/not confirmed/) });
  });
});

describe("run targets", () => {
  const twins = () =>
    view({
      runs: [run("run-2", "active", { target: { kind: "lane", lane: "core" } })],
      graph: {
        nodes: [
          open(1, { track: "core" }),
          open(2, { track: "core", repo: "acme/gadgets", id: "acme/gadgets#2", label: "gadgets#2" }),
          open(3, { track: "Core" }),
          open(4, { track: "done", state: "closed" }),
          open(5, { title: "Gizmo epic", subIssues: ["acme/widgets#1", "acme/widgets#4"] }),
          open(5, { title: "Gizmo epic", repo: "beta/widgets", id: "beta/widgets#5", label: "widgets#5", subIssues: ["beta/widgets#6"] }),
          open(6, { repo: "beta/widgets", id: "beta/widgets#6", label: "widgets#6" }),
          open(7, { subIssues: ["acme/widgets#4"] }),
        ],
        edges: [],
        warnings: [],
      },
    });

  it("lists each track lane and each epic with open sub-issues by its full reference", () => {
    const picks = runPicks(twins());
    expect(picks.map((p) => [p.key, p.name, p.where])).toEqual([
      ["lane:core", "Lane core", "2 open issues in acme/gadgets and acme/widgets"],
      ["lane:Core", "Lane Core", "1 open issue in acme/widgets"],
      ["epic:acme/widgets#5", "Epic acme/widgets#5", "1 open sub-issue"],
      ["epic:beta/widgets#5", "Epic beta/widgets#5", "1 open sub-issue"],
    ]);
    expect(picks[0]!.open?.id).toBe("run-2");
    const byUrl = runPicks(view({ ...twins(), runs: [run("run-3", "paused", { target: { kind: "epic", epic: "https://github.com/beta/widgets/issues/5" } })] }));
    expect(byUrl.find((p) => p.key === "epic:beta/widgets#5")?.open?.id).toBe("run-3");
    expect(byUrl.find((p) => p.key === "epic:acme/widgets#5")?.open).toBeNull();
    expect(picks[1]!.open).toBeNull();
    expect(runPicks(view({ enabled: false }))).toEqual([]);
  });

  it("finds a lane by its exact name and an epic by reference or URL", () => {
    const picks = runPicks(twins());
    expect(laneNamed(picks, " core ")?.key).toBe("lane:core");
    expect(laneNamed(picks, "Core")?.key).toBe("lane:Core");
    expect(laneNamed(picks, "CORE")).toBeNull();
    expect(laneNamed(picks, "")).toBeNull();
    expect(epicPick(picks, "Beta/Widgets#5")?.key).toBe("epic:beta/widgets#5");
    expect(searchRuns(picks, "https://github.com/beta/widgets/issues/5", ["https://github.com/beta/widgets/issues/5"]).map((p) => p.key)).toEqual(["epic:beta/widgets#5"]);
    expect(searchRuns(picks, "gizmo", []).map((p) => p.key)).toEqual(["epic:acme/widgets#5", "epic:beta/widgets#5"]);
    expect(searchRuns(picks, "gadgets", []).map((p) => p.key)).toEqual(["lane:core"]);
  });
});

describe("forecast and placement", () => {
  it("predicts where an unblocked issue joins the ready queue by priority, milestone and age", () => {
    const v = view();
    const highEarly = open(20, { priority: "high", milestone: { title: "M0", dueOn: "2026-12-10T00:00:00Z" }, createdAt: "2026-12-05T00:00:00Z" });
    const med = open(21, { priority: "medium", createdAt: "2026-12-05T00:00:00Z" });
    const low = open(22, { priority: "low", createdAt: "2026-12-05T00:00:00Z" });
    expect(predictedPlace(v, highEarly)).toEqual({ place: 1, total: 3 });
    expect(predictedPlace(v, med)).toEqual({ place: 2, total: 3 });
    expect(predictedPlace(v, low)).toEqual({ place: 2, total: 3 });
  });

  it("summarizes what Launch skips, why a disabled button is off, and slot overflow", () => {
    const full = view({ maxTickets: 2, active: 2, free: 0 });
    const ready = planItem("acme/widgets#1", ctx(full))!;
    const f1 = planForecast([ready], { ...ctx(full), room: 3 }, false, false);
    expect(f1.add.offReason).toBe("Already in the queue");
    expect(f1.launch.summary).toContain("Skips the full flow queue");
    expect(f1.launch.summary).toContain("uses 1 of 3 free");

    const f2 = planForecast([ready], { ...ctx(full), room: 0 }, false, false);
    expect(f2.lead.tone).toBe("blocked");
    expect(f2.launch.warnTone).toBe("bad");
    expect(f2.launch.warning).toMatch(/No ticket slot is free/);
  });
});
