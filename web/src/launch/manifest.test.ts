import { describe, expect, it } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import { boardState, flowView, newIssue } from "../test/fixtures";
import { blocked, issue, ref } from "../test/flow";
import { ticket } from "../test/tickets";
import { addEntry, dropEntry, inlineLines, offersOf, planOf, verdictOf, type PlanInput } from "./manifest";

const capacity = (free: number) => ({ ...boardState().capacity!, slotsUsed: 10 - free, slotsCap: 10, slotsFree: free });
const plan = (text: string, over: Partial<PlanInput> = {}) => planOf({ text, board: boardState({ capacity: capacity(5) }), flow: null, models: null, picks: new Map(), ...over });
const fates = (p: ReturnType<typeof plan>) => p.lines.map((l) => [l.ref, l.fate]);

describe("planOf", () => {
  it("names an issue the flow or a report knows, and says when the board does not", () => {
    const board = boardState({ capacity: capacity(5), newIssues: [newIssue("n1", "acme/api", 9, { title: "Login loops" })] });
    const p = plan("https://github.com/acme/widgets/issues/3\nacme/api#9\nacme/api#10", { board, flow: flowView({ queue: [issue(3, { title: "Keep cursors" })] }) });
    expect(p.lines.map((l) => [l.ref, l.title, l.known])).toEqual([
      ["acme/widgets#3", "Keep cursors", true],
      ["acme/api#9", "Login loops", true],
      ["acme/api#10", null, false],
    ]);
    expect(p.starts).toBe(3);
  });

  it("reads a line while the flow is off or has not answered", () => {
    for (const flow of [flowView({ enabled: false, queue: [issue(3, { title: "Keep cursors" })] }), {} as FlowView]) {
      expect(plan("acme/widgets#3", { flow }).lines[0]).toMatchObject({ fate: "starts", title: null });
    }
  });

  it("never counts an open ticket or a repeat as a start", () => {
    const board = boardState({ capacity: capacity(5), tree: [ticket(41)] });
    const p = plan("acme/widgets#41\nacme/widgets#42\nACME/widgets#42", { board });
    expect(p.lines.map((l) => l.fate)).toEqual(["open", "starts", "twice"]);
    expect(p.starts).toBe(1);
    expect(verdictOf(p)).toMatchObject({ focus: "1", rest: " of 3 starts now", sub: "1 already on the board · 1 listed twice" });
  });

  it("refuses what is past the last free ticket, in the typed order", () => {
    const p = plan("acme/api#1\nacme/api#2", { board: boardState({ capacity: capacity(1) }) });
    expect(fates(p)).toEqual([
      ["acme/api#1", "starts"],
      ["acme/api#2", "full"],
    ]);
    expect(p.lines[1]!.word).toBe("Refused, no room");
  });

  it("says what blocks an issue and still lets it start", () => {
    const p = plan("acme/widgets#7", { flow: flowView({ blocked: [blocked(7, { blockers: [ref(6)] })] }) });
    expect(p.lines[0]).toMatchObject({ fate: "starts", notes: ["Blocked by widgets#6"] });
  });

  it("starts nothing past 20 lines", () => {
    const p = plan(Array.from({ length: 21 }, (_, i) => `acme/api#${i + 1}`).join("\n"), { board: boardState({ capacity: capacity(9) }) });
    expect(p.starts).toBe(0);
    expect(new Set(p.lines.slice(0, 20).map((l) => l.word))).toEqual(new Set(["Held"]));
    expect(p.lines[20]!.word).toBe("Past the 20 limit");
    expect(verdictOf(p).sub).toBe("Take 1 off the list. Until then none of them start.");
  });

  it("leaves plain words for launch to read", () => {
    const p = plan("the login bug");
    expect(p.lines[0]).toMatchObject({ fate: "read", word: "Read at launch" });
    expect(verdictOf(p)).toMatchObject({ focus: "1 line", rest: " to read first" });
  });

  it("says there is no room before anything is typed", () => {
    expect(verdictOf(plan("", { board: boardState({ capacity: capacity(0) }) }))).toMatchObject({ tone: "blocked", focus: "No room" });
  });
});

describe("offersOf", () => {
  const board = boardState({ capacity: capacity(5), tree: [ticket(2)], newIssues: [newIssue("n1", "acme/api", 9), newIssue("n2", "acme/widgets", 1)] });
  const flow = flowView({ queue: [issue(1), issue(2), issue(3)] });

  it("leaves out what is typed, open or offered already", () => {
    const o = offersOf(plan("acme/widgets#3", { board, flow }), board, flow);
    expect(o.ready.map((x) => x.ref)).toEqual(["acme/widgets#1"]);
    expect(o.reports.map((x) => x.key)).toHaveLength(1);
  });

  it("offers no queue when the flow is off", () => {
    expect(offersOf(plan(""), board, flowView({ enabled: false, queue: [issue(1)] })).ready).toEqual([]);
  });
});

describe("the typed text", () => {
  it("adds a line after what is there", () => {
    expect(addEntry("", "acme/api#1")).toBe("acme/api#1");
    expect(addEntry("acme/api#1\n", "acme/api#2")).toBe("acme/api#1\nacme/api#2");
  });

  it("drops one entry and keeps the rest of its line", () => {
    expect(dropEntry("acme/api#1 acme/api#2\nthe login bug", 0)).toBe("acme/api#2\nthe login bug");
    expect(dropEntry("acme/api#1\nthe login bug", 1)).toBe("acme/api#1");
  });

  it("goes in place only when each line is one entry", () => {
    expect(inlineLines("acme/api#1\nthe login bug\n")).toBe(3);
    expect(inlineLines("acme/api#1 acme/api#2")).toBeNull();
    expect(inlineLines("acme/api#1\n\nacme/api#2")).toBeNull();
    expect(inlineLines("")).toBeNull();
  });
});
