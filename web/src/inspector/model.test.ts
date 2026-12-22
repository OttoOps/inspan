import { describe, expect, it } from "vitest";
import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { GraphNode } from "../api/generated/GraphNode";
import { FlowIndex } from "../panes/needs";
import { dispatchOf, type Ticket } from "../panes/tickets";
import { boardState, exceptionCard, flowView } from "../test/fixtures";
import { node, NOW, ticket } from "../test/tickets";
import { queuedFlow, rootedFlow } from "../test/queued";
import { prChip } from "../panes/issues";
import { backlogOf, cardLeftSaid, ctxOf, depsOf, find, goneSaid, hitGroup, holdOrder, initRowOf, laneSaid, prExact, refNamer, resolve, SHOWN_SUGGESTIONS, ticketPr, workerMins, type Deps } from "./model";

const pr = (n: number) => ({ url: `https://github.com/acme/widgets/pull/${n}`, number: n, state: "open" });

it("inspects the ticket holding an exception and leaves loose requests on their own cards", () => {
  const ask = exceptionCard("th-12");
  const loose = exceptionCard("loose", { id: "x2", token: "tok-2" });
  const board = boardState({ tree: [ticket(12)], cards: [ask, loose] });
  const fx = new FlowIndex(null);
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: 240, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const target = resolve({ kind: "card", key: ask.id }, ctx);
  expect(target).toMatchObject({ kind: "ticket", key: "th-12", card: ask.id });
  expect(cardLeftSaid(target, { kind: "ticket", t: d.tickets[0]!, settled: false }, ctx)).toBe("");
  expect(resolve({ kind: "card", key: loose.id }, ctx)).toEqual({ kind: "card", key: loose.id });
});

it("inspects an initiative with queued work and no ticket, and leads its queued issues back to it", () => {
  const board = boardState({ flow: true, tree: [ticket(12)] });
  const fx = new FlowIndex(queuedFlow());
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const hit = find({ kind: "init", key: "track:billing" }, ctx);
  if (hit?.kind !== "init") throw new Error("no initiative hit");
  expect(hit.g.id).toBe("track:billing");
  expect(initRowOf(hit, ctx)).toMatchObject({ name: "Billing", queued: 2, ready: 2, open: 0 });
  expect(backlogOf(hit.g, ctx)).toEqual([{ word: "Ready", ids: ["acme/widgets#30", "acme/widgets#31"] }]);
  expect(hitGroup({ kind: "issue", n: fx.nodes.get("acme/widgets#42")! }, ctx)?.id).toBe("epic:acme/widgets#40");
  expect(goneSaid({ kind: "init", key: "track:billing" })).toBe("This initiative has no open tickets or queued work now.");
});

it("lists an issue the flow holds blocked with no open dependency under waiting, as its row does", () => {
  const board = boardState({ flow: true, tree: [ticket(12)] });
  const base = queuedFlow();
  const nodes = (base.graph?.nodes ?? []).map((n) => (n.id === "acme/widgets#43" ? { ...n, flowList: "blocked" } : n));
  const fx = new FlowIndex({ ...base, graph: { nodes, edges: [], warnings: [] } });
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const hit = find({ kind: "init", key: "epic:acme/widgets#40" }, ctx);
  if (hit?.kind !== "init") throw new Error("no initiative hit");
  expect(initRowOf(hit, ctx)?.blockedIds).toEqual(["acme/widgets#42", "acme/widgets#43"]);
  expect(backlogOf(hit.g, ctx)).toEqual([{ word: "Waiting on dependencies", ids: ["acme/widgets#42", "acme/widgets#43"] }]);
});

it("lists an epic's queued root in the backlog of its row with no ticket, and a run's stalled members as waiting", () => {
  const board = boardState({ flow: true, tree: [ticket(12)] });
  const fx = new FlowIndex(rootedFlow());
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const ctx = ctxOf(board, fx, d, NOW);
  const hit = find({ kind: "init", key: "epic:acme/widgets#50" }, ctx);
  if (hit?.kind !== "init") throw new Error("no initiative hit");
  expect(backlogOf(hit.g, ctx)).toEqual([
    { word: "Ready", ids: ["acme/widgets#50"] },
    { word: "Done", ids: ["acme/widgets#51"] },
  ]);
  const stalled = find({ kind: "init", key: "run-7" }, ctx);
  if (stalled?.kind !== "init") throw new Error("no run hit");
  expect(stalled.g.queued?.map((q) => q.phase)).toEqual([["blocked"], ["blocked"]]);
  const phone = find({ kind: "init", key: "run-7", includeRollup: true }, ctx);
  if (phone?.kind !== "init") throw new Error("no phone initiative");
  expect(initRowOf(phone, ctx)).toMatchObject({ word: "Blocked", queued: 2, open: 0 });
  expect(backlogOf(stalled.g, ctx)).toEqual([{ word: "Waiting on dependencies", ids: ["acme/widgets#70", "acme/widgets#71"] }]);
});

describe("ticketPr", () => {
  const t: Ticket = { label: "widgets#12", thread: "th-12", pr: pr(81), otherPrs: [pr(82)], workers: [{ thread: "w-1", label: "w", pr: pr(83) }] };

  it("shows the pull request the row picked, not the ticket's first", () => {
    expect(ticketPr(t, null, pr(82).url)?.number).toBe(82);
    expect(ticketPr(t, null, pr(83).url)?.number).toBe(83);
  });

  it("keeps the picked pull request when it leaves the snapshot", () => {
    expect(ticketPr(t, null, pr(82).url)?.number).toBe(82);
    const later: Ticket = { ...t, otherPrs: [] };
    expect(ticketPr(later, null, pr(82).url)).toMatchObject({ number: 82, state: "open" });
    expect(ticketPr(later, null, "https://github.com/acme/widgets/pull/99")?.number).toBe(99);
    expect(ticketPr(later, null, "https://gitlab.acme.test/acme/widgets/-/merge_requests/184")?.number).toBe(184);
  });

  it("falls back to the ticket's own pull request", () => {
    expect(ticketPr(t, null)?.number).toBe(81);
    expect(ticketPr(t, null, "https://example.test/not-a-change")).toBeNull();
  });
});

const id = (n: number) => `acme/widgets#${n}`;
const free = (n: number, over: Partial<GraphNode> = {}) => node(n, null, { ticket: null, ...over });
const fc = (a: number, b: number, files: string[]): GraphEdge => ({ from: id(a), to: id(b), kind: "fileConflict", source: "code", files });
const cd = (a: number, b: number): GraphEdge => ({ from: id(a), to: id(b), kind: "codeDep", source: "code", modules: [`mod${b}`] });

function held(n: number, by: number[]): BlockedIssue {
  return {
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Issue ${n}`,
    blockers: [],
    moreBlockers: false,
    external: false,
    fileConflicts: by.map((b) => ({ repo: "acme/widgets", number: b, label: `widgets#${b}`, url: `https://github.com/acme/widgets/issues/${b}`, files: ["src/a.rs"] })),
    priority: null,
    milestone: null,
    createdAt: "2026-12-01T00:00:00Z",
    parent: null,
    unblockedBy: [],
  };
}

function deps(nodes: GraphNode[], edges: GraphEdge[], at: number, blocked: BlockedIssue[] = []): Deps {
  const view = flowView({ graph: { nodes, edges, warnings: [] }, blocked });
  const board = boardState({ flow: true, tree: [] });
  const fx = new FlowIndex(view);
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  return depsOf(fx.nodes.get(id(at))!, ctxOf(board, fx, d, NOW));
}

const ids = (list: readonly { id: string }[]) => list.map((e) => e.id);

describe("depsOf", () => {
  it("keeps real links on top and moves guesses into suggestions", () => {
    const nodes = [
      free(50, { blockedBy: [id(9), id(10), id(14)], parent: id(11) }),
      free(9, { unlocks: [id(50)] }),
      free(10),
      free(11),
      node(12, null),
      free(13, { flowList: "queue" }),
      free(14, { state: "closed" }),
    ];
    const edges: GraphEdge[] = [
      { from: id(50), to: id(10), kind: "blockedBy", source: "body" },
      { from: id(50), to: id(14), kind: "blockedBy", source: "body" },
      { from: id(50), to: id(11), kind: "parent", source: "body" },
      fc(50, 12, ["src/a.rs"]),
      { from: id(50), to: id(13), kind: "codeDep", source: "code", symbols: ["parse"] },
    ];
    const d = deps(nodes, edges, 50);
    expect(d.rows.map((r) => [r.key, ids(r.list), r.list.map((e) => e.tag)])).toEqual([
      ["blockedBy", [id(9), id(10)], ["", "from issue text"]],
      ["parent", [id(11)], ["from issue text"]],
    ]);
    expect(d.suggested.total).toBe(3);
    expect(d.suggested.shown.map((e) => [e.act, e.id, e.why])).toEqual([
      ["fileConflict", id(12), "Edits the same files"],
      ["codeDep", id(13), "This issue uses its code"],
    ]);
    expect(d.suggested.shown[1]?.noun).toBe("code reference");
    expect(d.suggested.rest.map((e) => [e.act, e.id, e.why, e.tag])).toEqual([["blockedBy", id(14), "Closed blocker, from issue text", ""]]);
    expect(d.suggested.said).toBe(
      "These links come from shared files, code references and the issue text. Only a file overlap can hold this issue back, and only with file-conflict serialization on: then this issue waits while the other one runs, and the flow queue never offers or launches the two together.",
    );
    expect(deps([free(50), free(13)], [cd(13, 50)], 50).suggested.shown.concat(deps([free(50), free(13)], [cd(13, 50)], 50).suggested.rest).map((e) => [e.act, e.id, e.why])).toEqual([["codeDepBy", id(13), "Uses this issue's code"]]);
    expect(deps([free(50), free(13)], [cd(50, 13)], 50).suggested.said).toBe("These links come from code references. They do not affect launching.");
  });

  it("keeps a sub-issue whose primary parent is elsewhere out of the top group", () => {
    const nodes = [free(60, { subIssues: [id(61), id(62)] }), free(61, { parent: id(70) }), free(62, { parent: id(60) }), free(70)];
    const edges: GraphEdge[] = [
      { from: id(61), to: id(60), kind: "parent", source: "body" },
      { from: id(62), to: id(60), kind: "parent", source: "body" },
    ];
    const d = deps(nodes, edges, 60);
    expect(d.rows.map((r) => [r.key, ids(r.list)])).toEqual([["subIssues", [id(62)]]]);
    expect(d.suggested.rest.map((e) => [e.act, e.id, e.why])).toEqual([["subIssues", id(61), "Also listed here in the issue text"]]);
    expect(d.suggested.said).toBe("These links come from the issue text. They hold nothing back from launching. A sub-issue listed in the issue text still joins a run launched from this epic.");
  });

  it("marks a file conflict that holds the issue and keeps it on top", () => {
    const nodes = [free(50), node(1, null), free(2)];
    const edges = [fc(1, 50, ["src/a.rs"]), fc(50, 2, ["src/a.rs"])];
    const d = deps(nodes, edges, 50, [held(50, [1])]);
    expect(d.rows.map((r) => [r.key, r.name, r.list.map((e) => [e.id, e.hold])])).toEqual([["fileConflict", "File conflict", [[id(1), "holds"]]]]);
    expect(ids(d.suggested.rest)).toEqual([id(2)]);
    expect(d.suggested.shown).toEqual([]);

    const running = deps([node(50, null), free(2)], [fc(50, 2, ["src/a.rs"])], 50, [held(2, [50])]);
    expect(running.rows.map((r) => r.list.map((e) => [e.id, e.hold]))).toEqual([[[id(2), "waits"]]]);
    expect(running.suggested.total).toBe(0);
  });

  it("folds hub files, ranks running before queued and counts the rest", () => {
    const hub = Array.from({ length: 20 }, (_, i) => 100 + i);
    const code = Array.from({ length: 8 }, (_, i) => 200 + i);
    const nodes = [free(50, { blockedBy: [id(9)] }), free(9), node(1, null), free(2, { flowList: "queue" }), ...hub.map((n) => free(n)), ...code.map((n) => free(n))];
    const edges = [
      ...hub.map((n) => fc(50, n, ["src/board.rs", "src/web.rs"])),
      fc(50, 2, ["src/board.rs", "src/y.rs"]),
      fc(1, 50, ["src/board.rs", "src/x.rs"]),
      ...code.map((n) => cd(50, n)),
    ];
    const d = deps(nodes, edges, 50);
    expect(d.rows.flatMap((r) => r.list)).toHaveLength(1);
    expect(d.suggested.total).toBe(30);
    expect(ids(d.suggested.shown)).toEqual([id(1), id(2)]);
    expect(ids(d.suggested.rest)).toEqual(code.map(id));
    expect(d.suggested.hub?.files).toEqual(["src/board.rs", "src/web.rs"]);
    expect(ids(d.suggested.hub?.list ?? [])).toEqual(hub.map(id));
    expect(d.suggested.shown[0]?.items).toEqual(["src/board.rs", "src/x.rs"]);
  });

  it("counts hub files within the inspected issue's repository", () => {
    const other = (r: string, n: number) => ({ ...free(n), id: `acme/${r}#${n}`, repo: `acme/${r}` });
    const far = ["a", "b", "c"].flatMap((r) => [other(r, 1), other(r, 2)]);
    const edges = [fc(50, 1, ["src/index.ts"]), ...["a", "b", "c"].map((r): GraphEdge => ({ from: `acme/${r}#1`, to: `acme/${r}#2`, kind: "fileConflict", source: "code", files: ["src/index.ts"] }))];
    const d = deps([free(50), node(1, null), ...far], edges, 50);
    expect(d.suggested.hub).toBeNull();
    expect(ids(d.suggested.shown)).toEqual([id(1)]);
  });

  it("caps the shown suggestions", () => {
    const live = Array.from({ length: SHOWN_SUGGESTIONS + 2 }, (_, i) => 300 + i);
    const d = deps([free(50), ...live.map((n) => node(n, null))], live.map((n) => cd(50, n)), 50);
    expect(ids(d.suggested.shown)).toEqual(live.slice(0, SHOWN_SUGGESTIONS).map(id));
    expect(ids(d.suggested.rest)).toEqual(live.slice(SHOWN_SUGGESTIONS).map(id));
  });

  it("says the track in plain words", () => {
    expect(laneSaid(free(1, { track: "board-ux", trackBy: "label" }))).toBe("Track: board-ux.");
    expect(laneSaid(free(1, { track: "epic-a", trackBy: "epic" }))).toBe("Track: epic-a, grouped by its parent epic.");
    expect(laneSaid(free(1, { track: "", trackBy: "none" }))).toBe("");
  });
});

describe("refNamer", () => {
  it("keeps the short ref until another repo shares its name and number", () => {
    const name = refNamer(["acme/widgets#12", "acme/gadgets#12", "globex/widgets#12", "acme/widgets#13"]);
    expect(name("acme/gadgets#12")).toBe("gadgets#12");
    expect(name("acme/widgets#13")).toBe("widgets#13");
    expect(name("acme/widgets#12")).toBe("acme/widgets#12");
    expect(name("globex/widgets#12")).toBe("globex/widgets#12");
    expect(name("ACME/widgets#12")).toBe("ACME/widgets#12");
    expect(refNamer(["acme/widgets#12", "ACME/Widgets#12"])("acme/widgets#12")).toBe("widgets#12");
  });
});

describe("prExact", () => {
  it("names the repository of a pull request so two with the same number stay apart", () => {
    const name = refNamer(["acme/widgets#81", "acme/gadgets#81"]);
    expect(prExact({ url: "https://github.com/acme/widgets/pull/81", number: 81 }, name)).toBe("PR widgets#81");
    expect(prExact({ url: "https://github.com/acme/gadgets/pull/81", number: 81 }, name)).toBe("PR gadgets#81");
    expect(prExact({ url: "https://gitlab.acme.test/acme/widgets/-/merge_requests/9", number: 9 }, refNamer([]))).toBe("MR widgets!9");
    expect(prExact({ url: "", number: 5 }, name)).toBe("PR #5");
  });
});

describe("holdOrder", () => {
  const key = (x: { id: string }) => x.id;
  it("keeps a removed item in its place as gone and adds new items after the held ones", () => {
    const first = holdOrder([{ id: "a", v: 1 }, { id: "b", v: 1 }, { id: "c", v: 1 }], key, null);
    expect(first.list.map((k) => [k.key, k.gone])).toEqual([["a", false], ["b", false], ["c", false]]);
    const next = holdOrder([{ id: "c", v: 2 }, { id: "d", v: 2 }, { id: "a", v: 2 }], key, first.next);
    expect(next.list.map((k) => [k.key, k.gone, k.x.v])).toEqual([
      ["a", false, 2],
      ["b", true, 1],
      ["c", false, 2],
      ["d", false, 2],
    ]);
    const back = holdOrder([{ id: "b", v: 3 }], key, next.next);
    expect(back.list.map((k) => [k.key, k.gone])).toEqual([["a", true], ["b", false], ["c", true], ["d", true]]);
  });

  it("marks failing or conflicted PRs as alert instead of review and computes running worker minutes", () => {
    const failing = prChip({
      url: "https://github.com/acme/atlas/pull/410",
      number: 410,
      state: "open",
      verdict: "checksFailing",
      readiness: { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "failing" },
    });
    expect(failing?.mark).toBe("alert");
    expect(failing?.word).toBe("CI failing");

    const dirty = prChip({
      url: "https://github.com/acme/atlas/pull/411",
      number: 411,
      state: "open",
      readiness: { isDraft: false, mergeStateStatus: "DIRTY", reviewDecision: null, checks: "passing" },
    });
    expect(dirty?.mark).toBe("alert");

    const now = Date.parse("2026-12-21T20:00:00Z");
    expect(workerMins({ upAt: "2026-12-21T19:45:00Z" }, "run", now)).toBe(15);
    expect(workerMins({ upAt: "2026-12-21T19:45:00Z" }, "idle", now)).toBeNull();
  });
});
