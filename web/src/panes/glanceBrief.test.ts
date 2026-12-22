import { describe, expect, it } from "vitest";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { NodeWarning } from "../api/generated/NodeWarning";
import { flowWith, node, NOW, rollup, ticket, worker } from "../test/tickets";
import { glancePortfolio, glanceState } from "./glance";
import { downstream, headline, projectNames, requestIntent, taskTitle, workBrief, workEvidence } from "./glanceBrief";
import { glanceRows, initRows, type GlanceRow } from "./initiatives";
import { FlowIndex } from "./needs";
import { dispatchOf, healthCtx } from "./tickets";

function group(titles: (string | null)[] = [], moreBlockers = false, warnings: NodeWarning[] = [], edges: GraphEdge[] = []) {
  const base = rollup("dispatch", { ticketThreads: ["th-10"] });
  const deps = titles.map((title, i) => node(80 + i, null, { title }));
  const work = node(12, base.id, { title: "Validate releases", ticket: null, blockedBy: ["acme/widgets#79", ...deps.map(dep => dep.id)], moreBlockers, warnings });
  const flow = flowWith([{ ...base, progress: { ...base.progress, graphWaiting: [work.id] } }], [
    node(10, base.id), work, node(79, null, { state: "closed", title: "Retired dependency" }), ...deps,
  ]);
  flow.graph!.edges = edges;
  const fx = new FlowIndex(flow);
  const d = dispatchOf([ticket(10, { workers: [worker("w", { status: "running", title: "fix(docs): update release notes" })] })], [], fx, { now: NOW, stallThresholdMins: 120 });
  return glanceRows(initRows(d, healthCtx(d, fx, 120, NOW), true), [], flow)[0]!;
}

const kept = (x: GlanceRow) => ({ key: x.id, x, gone: false });

describe("project summaries", () => {
  it("offers a complete reply path for a choice between an image and text", () => {
    expect(requestIntent("Share a photo of the pending order and its barcode, or paste that order and the receipt number."))
      .toBe("Paste the pending order and the receipt number");
    expect(requestIntent("Upload an image of the latest build or send this build")).toBe("Send the latest build");
  });

  it("retains conditions, unrelated evidence, extra choices and ambiguous references", () => {
    for (const original of [
      "Send a screenshot showing the current branch or paste that name and the job link",
      "Send a screenshot showing the current branch or paste that branch only after review",
      "Send a screenshot showing the current branch or paste that branch or wait",
      "Send a screenshot showing the current branch or paste that branch. Do not include the job link.",
      "If possible share your branch or skip this step.",
    ]) expect(requestIntent(original)).toBe(original);
  });

  it("compares only complete blocker lists, independently of unresolved parent or child links", () => {
    const confirmed = (role?: string) => group(["Upload"], false, [{ kind: "unresolved", message: "Ambiguous reference", role }]).dependency?.confirmed;
    expect(confirmed()).toBe(false);
    expect(confirmed("blocker")).toBe(false);
    expect(confirmed("parent")).toBe(true);
    expect(confirmed("sub-issue")).toBe(true);
    expect(group(["Upload"], true).dependency?.confirmed).toBe(false);
  });

  it("counts each active stack base once, even when its issue is also a blocker", () => {
    const stack = { from: "ACME/widgets#12", to: "acme/widgets#79", kind: "prStack", source: "git", basePr: 42 };
    const duplicate = { ...stack, to: "ACME/widgets#80", basePr: 43 };
    const row = group(["Signing keys"], false, [], [stack, duplicate, stack]);
    expect(row.dependency?.confirmed).toBe(true);
    expect(row.dependency?.requirements.map(r => r.id)).toEqual(["acme/widgets#80", "acme/widgets#79"]);
    expect(workEvidence(row)).toContain("PR #42");
    expect(group([], false, [], [stack]).dependency?.requirements).toHaveLength(1);
    expect(group([], false, [], [{ ...stack, basePr: null }]).dependency).toBeUndefined();
    expect(group([], false, [], [{ ...stack, kind: "codeDep" }]).dependency).toBeUndefined();
    expect(group(["Signing keys"], false, [], [{ ...stack, to: "acme/tools#5" }]).dependency?.confirmed).toBe(false);
  });

  it("uses the actual open requirements and retains exact drill-down evidence", () => {
    const row = group(["feat(release): build the installer packages for Linux", "Create a signing key on the staging host"]);
    expect(glanceState(row)).toBe("blocked");
    expect(workBrief(row)).toBe("Waiting on installer packages for Linux and signing key");
    expect(workEvidence(row)).toContain("acme/widgets#12 needs acme/widgets#80 · feat(release): build the installer packages for Linux");
    expect(workEvidence(row)).toContain("acme/widgets#81 · Create a signing key on the staging host");
    expect(workEvidence(row)).not.toContain("Retired");
    expect(taskTitle(row.motion)).toBe("update release notes");
    expect(workEvidence(row)).toContain("Running · fix(docs): update release notes");
  });

  it("distinguishes a running ticket from a worker and leads with a worker when both exist", () => {
    const base = rollup("dispatch", { ticketThreads: ["th-10", "th-11"] });
    const flow = flowWith([base], [node(10, base.id), node(11, base.id)]);
    const fx = new FlowIndex(flow);
    const active = ticket(10, { title: "Index uploads", status: "running", workers: [worker("a", { status: "waiting" })] });
    const sibling = ticket(11, { workers: [worker("b", { status: "running", title: "Rebuild search" })] });
    const summary = (tickets: typeof active[]) => {
      const d = dispatchOf(tickets, [], fx, { now: NOW, stallThresholdMins: 120 });
      return glanceRows(initRows(d, healthCtx(d, fx, 120, NOW), true), [], flow)[0]!;
    };
    const solo = summary([active]);
    expect(solo.workers).toHaveLength(0);
    expect(workBrief(solo)).toMatch(/Ticket active.*Index uploads/);
    for (const tickets of [[active, sibling], [sibling, active]]) {
      const row = summary(tickets);
      expect(row.workers).toHaveLength(1);
      expect(row.motionSource).toBe("worker");
      expect(workBrief(row)).toContain("Rebuild search");
    }
  });

  it("keeps distinct prerequisites identifiable after abbreviating their titles", () => {
    const pair = group(["Enable release signing on Linux", "Enable release signing on Windows"]);
    expect(workBrief(pair)).toMatch(/Linux.*Windows/);
    const duplicate = group(["Add signing key", "Add signing key"]);
    expect(workBrief(duplicate)).toMatch(/#80.*#81/);
  });

  it("preserves unknowns, conditions, negative statements and incomplete counts", () => {
    const reason = "Enable receipt signing only after rollback tests";
    expect(workBrief(group([reason, null], true))).toBe("Waiting on " + reason + " and widgets#81 + more");
    const negative = "Do not enable signing on public runners";
    expect(workBrief(group([negative]))).toContain(negative);
    const more = group(["Key rotation", "Runner approval", "Test data"]);
    expect(workBrief(more)).toBe("Waiting on Key rotation and Runner approval +1 more");
    const partial = group(["Key rotation", "Runner approval", "Test data"], true);
    expect(workBrief(partial)).toBe("Waiting on Key rotation and Runner approval + more");
    expect(partial.blocker).toContain("widgets#80 + more");
    expect(workEvidence(partial)).toContain("Test data and more");
    expect(workEvidence(more)).toContain("Test data");
    expect(workBrief(group(["Test bank unavailable"]))).toBe("Test bank unavailable");
  });

  it("follows the merged issue to a dependent group, never a similar title or an unrelated project", () => {
    const blocked = group(["Upload support"]);
    const dep = node(80, null, { state: "closed" });
    const issue = node(12, blocked.id, { blockedBy: [dep.id] });
    const fx = new FlowIndex(flowWith([], [dep, issue]));
    const merged = new Set([dep.id]);
    expect([...downstream([kept(blocked)], fx, merged)]).toEqual([blocked.id]);
    expect(downstream([kept(blocked)], fx, new Set(["other/widgets#80"])).size).toBe(0);
    expect(downstream([{ ...kept(blocked), gone: true }], fx, merged).size).toBe(0);
    const ready = { ...group(), motion: "", launching: 0, mark: "idle" as const, ready: 1, readyIds: [issue.id], launch: "1 ready" };
    expect([...downstream([kept(ready)], fx, merged)]).toEqual([ready.id]);
    expect(workBrief(ready)).toBe("1 ready · not running");
  });

  it("keeps reversals, breaking changes and secondary stalls visible", () => {
    expect(taskTitle("revert: enable early access")).toBe("revert: enable early access");
    expect(taskTitle("feat!: disable old client")).toBe("feat!: disable old client");
    const blocked = { ...group(["Release review"]), stall: "No progress in 3h" };
    expect(workBrief(blocked)).toContain("No progress in 3h");
    expect(workBrief({ ...group(), motion: "Search: indexing PDFs" }, "Search")).toBe("indexing PDFs");
  });

  it("shows updates when the second dependency changes under a hold", () => {
    const row = group(["first", "second"]);
    const later = group(["first", "changed"]);
    expect(glancePortfolio([kept(row)], [], [later], "current").updates).toBe(true);
  });

  it("abbreviates unambiguous topic names and falls back on collisions", () => {
    const row = group();
    const a = kept({ ...row, id: "a", name: "Epic: Storefront: close out the launch tasks" });
    const b = kept({ ...row, id: "b", name: "Storefront: measure conversion" });
    const c = kept({ ...row, id: "c", name: "Make Search a home for saved results" });
    expect([...projectNames([a, c]).values()]).toEqual(["Storefront", "Search"]);
    expect([...projectNames([a, b]).values()]).toEqual(["Storefront: close out the launch tasks", b.x.name]);
  });

  it("uses a picked name only where the title has no topic of its own", () => {
    const row = group();
    const items = [kept({ ...row, id: "a", name: "Storefront: close out the launch tasks" }), kept({ ...row, id: "b", name: "Split shareable code into a public repository" })];
    const picked = { "Storefront: close out the launch tasks": "launch tasks", "Split shareable code into a public repository": "Split shareable code" };
    expect([...projectNames(items, picked).values()]).toEqual(["Storefront", "Split shareable code"]);
  });

  it("counts a blocked project with live work once and never leads with clearance on stale data", () => {
    const row = { ...group(["Deployment key"]), name: "Release distribution and rollback" };
    const items = [kept(row), kept({ ...group(), id: "other" }), { ...kept(row), gone: true }];
    expect(headline(items, true, false, 4)).toMatchObject({ focus: "1 of 2", tone: "blocked" });
    expect(headline([kept({ ...row, name: "Downloads" })], true, false, 0)).toEqual({ focus: "Downloads", rest: " has a blocker", tone: "blocked" });
    expect(headline(items, false, true, 0)).toEqual({ focus: "Last known work", rest: "" });
  });
});
