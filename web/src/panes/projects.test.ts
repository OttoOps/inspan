import { describe, expect, it } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card } from "../test/fixtures";
import { queuedFlow } from "../test/queued";
import { flowWith, minsAgo, node, NOW, rollup, ticket, worker } from "../test/tickets";
import { glanceState } from "./glance";
import { FlowIndex } from "./needs";
import { oldestIdle, projectCue, projectsOf, statusText, type ProjectSource } from "./projects";
import { type PrRow, usualState } from "./prs";
import { dispatchOf } from "./tickets";

const WIDGETS = "repo:acme/widgets";
const silent = (n: number, mins = 300) => ticket(n, { lastProgressAt: minsAgo(mins) });

function source(tree: JsonValue[], flow: FlowView | null = null, over: Partial<ProjectSource> = {}, cards = [] as ReturnType<typeof card>[]): ProjectSource {
  const board = boardState({ flow: flow !== null, tree, cards });
  const fx = new FlowIndex(flow);
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  return { board, d, fx, graph: fx, graphStale: false, read: NOW, ...over };
}

const only = (from: ProjectSource, id = WIDGETS) => projectsOf(from).get(id)!;

describe("shared project status", () => {
  it("identifies the oldest idle ticket by its own timestamp, ignoring running work and an open decision", () => {
    const tree = [silent(5, 18), silent(6, 75), ticket(7, { status: "running", lastProgressAt: minsAgo(125) }), silent(8, 95)];
    const group = source(tree, null, {}, [card({ ticket: "th-8", label: "widgets#8" })]).d.groups[0]!;
    expect(oldestIdle(group, NOW)).toBe("widgets#6 · 1h");
    expect(oldestIdle({ ...group, rows: [] }, NOW)).toBe("");
  });

  it("names a silent project Stalled and keeps the time as a detail", () => {
    const x = only(source([silent(12)]));
    expect([x.state, x.mark, x.word, x.silent, x.why]).toEqual(["stalled", "pause", "Stalled", 300, "No progress in 5h. Cause unknown."]);
    expect(statusText(x)).toBe("Stalled, silent 5h");
    expect(projectCue(x)).toBe("Cause unknown.");
    expect(projectCue({ ...x, stale: true })).toBe(x.why);
  });

  it("names an operator blocker and the same ticket’s first wait without repeating its identity", () => {
    const blocker = "widgets#12 · Waiting for your reply";
    const firstWait = "widgets#12 · Waiting for CI";
    const delay = firstWait + " · widgets#12 · widgets#12 PR 1/1 · Waiting for CI";
    const x = { ...only(source([silent(12)])), state: "blocked" as const, blocker, firstWait, delay, why: [blocker, delay].join(" · ") };
    expect(projectCue(x)).toBe("widgets#12 · Waiting for your reply · Waiting for CI");
    expect(projectCue({ ...x, stale: true })).toBe(x.why);
    expect(projectCue({ ...x, firstWait: "widgets#1 · Paused" })).toBe(x.why);
  });

  it("follows Glance when a recent paused ticket sits beside a silent one", () => {
    const x = only(source([silent(12), ticket(13, { paused: true, lastProgressAt: minsAgo(10) })]));
    expect([x.state, x.mark, x.word, x.silent]).toEqual(["stalled", "pause", "Stalled", 300]);
  });

  it("puts a failed worker ahead of a running one", () => {
    const x = only(source([ticket(12, { workers: [worker("w-1", { status: "failed" }), worker("w-2", { status: "running" })] })]));
    expect([x.state, x.word, x.silent, x.why]).toEqual(["blocked", "Blocked", null, "Worker failed · Ticket 12"]);
  });

  it("says a launch is advancing, and gives another ticket's unconfirmed status as the reason", () => {
    const launch = ticket(12, { status: "launching" });
    const unread = ticket(13, { status: "unknown" });
    expect(only(source([launch])).word).toBe("Advancing");
    const both = only(source([launch, unread]));
    expect([both.state, both.mark, both.word]).toEqual(["moving", "adv", "Advancing"]);
    expect(both.why).toContain("widgets#13 · Status unconfirmed");
  });

  it("covers work with no ticket and finished work from the flow", () => {
    const base = queuedFlow();
    const done = rollup("run-9", { completed: true, progress: { ...rollup("x").progress, done: 2, total: 2, running: 0, ready: 0, graphReady: [] } });
    const all = projectsOf(source([ticket(12, { status: "running" })], { ...base, initiatives: [...base.initiatives!, done] }));
    const said = (id: string) => [all.get(id)?.word, all.get(id)?.why];
    expect(said("track:billing")).toEqual(["Ready", "2 ready · execution slots full"]);
    expect(said("epic:acme/widgets#40")).toEqual(["Blocked", "Waiting on Issue 12"]);
    expect(said("run-9")).toEqual(["Completed", ""]);
  });

  it("drops launch reasons read from a stale graph", () => {
    expect(only(source([ticket(12, { status: "running" })], queuedFlow(), { graphStale: true }), "track:billing").why).toBe("2 ready · not running");
  });

  it("judges silence at the last read", () => {
    const quiet = [silent(12, 200)];
    const later = only(source(quiet, null, { read: NOW + 60 * 60000 }));
    expect(only(source(quiet)).word).toBe("Idle");
    expect([later.word, later.silent]).toEqual(["Stalled", 260]);
  });

  it("gives every project a mark that matches its Glance state", () => {
    const MARK = { moving: "adv", blocked: "fail", stalled: "pause", needs: "need", waiting: "idle", done: "idle" } as const;
    const states: Parameters<typeof ticket>[1][] = [
      { status: "running" }, { status: "waiting" }, { status: "launching" }, { status: "failed" }, { status: "stuck" }, { status: "gone" }, { status: "unknown" }, { status: "paused", paused: true },
      { lastProgressAt: minsAgo(300) }, { lastProgressAt: minsAgo(5) }, { workers: [worker("w", { status: "running" })] }, { workers: [worker("w", { status: "failed" })] },
    ];
    const ask = card({ id: "c1", ticket: "th-1", label: "widgets#1", text: "Merge it?" });
    for (const cards of [[], [ask]]) for (const a of states) for (const b of states) {
      const flow = flowWith([rollup("run-1")], [node(1, "run-1"), node(2, "run-1")]);
      const x = only(source([ticket(1, a), ticket(2, b)], flow, {}, cards), "run-1");
      expect([x.mark, glanceState(x)], JSON.stringify([a, b, cards.length, x.word])).toEqual([MARK[x.state], x.state]);
    }
  });

  it("gives each project one short name, picked from its own title, and leaves the status alone", () => {
    const full = "Ship the new packing flow to every depot";
    const named = (name: string, names: Record<string, string> = {}) => {
      const from = source([ticket(1, { status: "running" })], flowWith([rollup("run-a", { name })], [node(1, "run-a")]));
      return only({ ...from, board: { ...from.board, sense: { provider: "unridden", reports: {}, asks: {}, names } } }, "run-a");
    };
    expect(named("Fulfilment: ship the new packing flow").short).toBe("Fulfilment");
    expect(named(full).short).toBe(full);
    const picked = named(full, { [full]: "packing flow" });
    expect([picked.short, picked.name, picked.state, picked.word]).toEqual(["packing flow", full, "moving", "Advancing"]);
  });
});

describe("usualState", () => {
  const rows = (...words: string[]) => words.map((word) => ({ s: { word } }) as PrRow);

  it("names the state most rows of a longer list share", () => {
    expect(usualState(rows("Building", "Building", "Building", "Ready"))).toEqual({ word: "Building", n: 3 });
    expect(usualState(rows("Ready", "Ready", "Ready", "In review", "Draft", "Draft", "Behind"))).toEqual({ word: "Ready", n: 3 });
  });

  it("names none for a short list or an even split", () => {
    expect(usualState(rows("Building", "Building", "Building"))).toBeNull();
    expect(usualState(rows("Building", "Building", "Ready", "Ready"))).toBeNull();
    expect(usualState(rows("Ready", "Ready", "Ready", "Draft", "Draft", "Draft"))).toBeNull();
  });
});
