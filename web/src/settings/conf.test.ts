import { describe, expect, it } from "vitest";
import {
  changedPaths,
  confEntryText,
  confListText,
  confNumberPart,
  fieldErrorsOf,
  fieldFor,
  getAt,
  inexact,
  overCap,
  overDefaults,
  paintProblems,
  pathKey,
  problemLine,
  renameSent,
  runningDiffers,
  sameJson,
  setAt,
  unsetAt,
  within,
  type FieldRef,
  type JsonObj,
} from "./conf";

describe("paths", () => {
  it("quotes path parts that hold a dot, a quote or nothing", () => {
    expect(pathKey(["board", "remote", "mode"])).toBe("board.remote.mode");
    expect(pathKey(["pools", "a.b", ""])).toBe('pools."a.b".""');
    expect(pathKey(["pools", 'say"hi'])).toBe('pools."say\\"hi"');
    expect(pathKey([])).toBe("");
  });

  it("knows when one key sits under another, and that the whole file holds every key", () => {
    expect(within("board.remote.mode", "board.remote")).toBe(true);
    expect(within("board.remote", "board.remote")).toBe(true);
    expect(within("board.remoteX", "board.remote")).toBe(false);
    expect(within("anything", "")).toBe(true);
  });

  it("reads own keys through objects and lists, never the prototype", () => {
    const root = { pools: { fast: { members: [{ instanceId: "a" }] } } };
    expect(getAt(root, ["pools", "fast", "members", "0", "instanceId"])).toBe("a");
    expect(getAt(root, ["pools", "slow"])).toBeUndefined();
    expect(getAt(root, ["toString"])).toBeUndefined();
    expect(getAt(undefined, ["a"])).toBeUndefined();
  });
});

describe("sameJson and changedPaths", () => {
  it("compares objects regardless of key order but lists by order", () => {
    expect(sameJson({ a: 1, b: [1, 2] }, { b: [1, 2], a: 1 })).toBe(true);
    expect(sameJson([1, 2], [2, 1])).toBe(false);
    expect(sameJson({ a: [] }, { a: {} })).toBe(false);
    expect(sameJson(null, undefined)).toBe(false);
  });

  it("lists the leaf keys that differ, or the whole file", () => {
    expect(changedPaths({ a: 1, b: { c: 2, d: 3 } }, { a: 1, b: { c: 5 }, e: true })).toEqual(["b.c", "b.d", "e"]);
    expect(changedPaths({ a: 1 }, null)).toEqual(["the whole file"]);
    expect(changedPaths({ a: 1 }, { a: 1 })).toEqual([]);
  });
});

describe("overDefaults", () => {
  it("merges objects over the defaults and lets a list replace the whole list", () => {
    const base = { link: { down: 10, miss: 3 }, wake: ["event", "gate"], feed: 200 };
    const over = { link: { down: 5 }, wake: ["reply"] };
    expect(overDefaults(base, over)).toEqual({ link: { down: 5, miss: 3 }, wake: ["reply"], feed: 200 });
    expect(base.link.down).toBe(10);
  });

  it("keeps a __proto__ key as data", () => {
    const over = JSON.parse('{"__proto__": {"x": 1}}') as JsonObj;
    const out = overDefaults({}, over) as JsonObj;
    expect(Object.prototype.hasOwnProperty.call(out, "__proto__")).toBe(true);
    expect(({} as Record<string, unknown>).x).toBeUndefined();
  });
});

describe("number parsing", () => {
  it("accepts digits, signs, exponents and the locale decimal, ignoring spaces", () => {
    expect(confNumberPart("1 000", ".")).toBe("1000");
    expect(confNumberPart("2,5", ",")).toBe("2.5");
    expect(confNumberPart("-1.5e3", ".")).toBe("-1.5e3");
    expect(confNumberPart("", ".")).toBe("");
    expect(confNumberPart("abc", ".")).toBeNull();
    expect(confNumberPart("1x", ".")).toBeNull();
  });

  it("flags numbers the browser can't keep exactly, nested ones too", () => {
    expect(inexact(Number.MAX_SAFE_INTEGER)).toBe(false);
    expect(inexact(Number.MAX_SAFE_INTEGER + 2)).toBe(true);
    expect(inexact(Infinity)).toBe(true);
    expect(inexact(1.5)).toBe(false);
    expect(inexact({ a: [1, { b: 2 ** 60 }] })).toBe(true);
    expect(inexact("9007199254740993")).toBe(false);
  });
});

describe("file shape checks", () => {
  it("refuses a list where the dialog needs an object", () => {
    expect(confListText({ board: [1] })).toBe("board is a list where the dialog needs an object. Use inspan config edit for it.");
    expect(confListText({ flow: { optIn: ["x"] } })).toBe("flow.optIn is a list where the dialog needs an object. Use inspan config edit for it.");
    expect(confListText({ board: [] })).toBe("");
    expect(confListText({ board: {} })).toBe("");
  });

  it("shows a one-line string as is and anything else as JSON", () => {
    expect(confEntryText("me@example.com")).toBe("me@example.com");
    expect(confEntryText("two\nlines")).toBe('"two\\nlines"');
    expect(confEntryText({ a: 1 })).toBe('{"a":1}');
  });
});

describe("setAt and unsetAt", () => {
  it("creates the objects on the way and turns an empty list into an object for a named key", () => {
    const draft: JsonObj = { board: [] };
    setAt(draft, ["board", "remote", "mode"], "tailscale");
    expect(draft).toEqual({ board: { remote: { mode: "tailscale" } } });
    const list: JsonObj = { pools: { p: { members: [] } } };
    setAt(list, ["pools", "p", "members", "0"], { instanceId: "a" });
    expect(getAt(list, ["pools", "p", "members"])).toEqual([{ instanceId: "a" }]);
  });

  it("prunes parents the unset emptied unless the file had them", () => {
    const draft: JsonObj = { board: { remote: { mode: "off" } } };
    unsetAt(draft, {}, ["board", "remote", "mode"]);
    expect(draft).toEqual({});
    const kept: JsonObj = { board: { remote: { mode: "off" } } };
    unsetAt(kept, { board: { remote: {} } }, ["board", "remote", "mode"]);
    expect(kept).toEqual({ board: { remote: {} } });
  });

  it("keeps an emptied pool, and drops the pools block once its last pool goes", () => {
    const draft: JsonObj = { pools: { p: { strategy: "cheapest" } } };
    unsetAt(draft, {}, ["pools", "p", "strategy"]);
    expect(draft).toEqual({ pools: { p: {} } });
    unsetAt(draft, {}, ["pools", "p"]);
    expect(draft).toEqual({});
  });

  it("drops an instances entry it emptied even when the file had one", () => {
    const draft: JsonObj = { instances: { a: { reserve: 10 } } };
    unsetAt(draft, { instances: { a: { reserve: 10 } } }, ["instances", "a", "reserve"]);
    expect(draft).toEqual({});
  });

  it("drops an opt-in block of nulls and the flow block it leaves empty", () => {
    const draft: JsonObj = { flow: { optIn: { label: "x", milestone: null } } };
    unsetAt(draft, {}, ["flow", "optIn", "label"]);
    expect(draft).toEqual({});
    const keep: JsonObj = { flow: { maxTickets: 2, optIn: { label: "x" } } };
    unsetAt(keep, {}, ["flow", "optIn", "label"]);
    expect(keep).toEqual({ flow: { maxTickets: 2 } });
  });
});

describe("runningDiffers", () => {
  it("lists keys the service isn't running, leaving out the restart-only ones", () => {
    const values = { feed: 100, maxConcurrentRuns: 8, upstreams: [1], board: { remote: { mode: "pairing" }, feed: 3 } };
    const running = { feed: 200, maxConcurrentRuns: 4, upstreams: [], board: { remote: { mode: "off" }, feed: 3 } };
    expect(runningDiffers(values, running)).toEqual(["feed"]);
    expect(runningDiffers(null, running)).toEqual([]);
  });
});

describe("overCap", () => {
  const caps = (v: Record<string, number | null>) => overCap((path) => v[pathKey(path)] ?? null);

  it("holds execution slots and the Flow ticket limit under the ticket cap", () => {
    expect(caps({ maxTicketsTotal: 4, maxActiveWork: 5, "flow.maxTickets": 6 })).toEqual([
      { field: "maxActiveWork", message: "Execution slots (5) must not exceed the ticket cap (4). Lower them or raise the ticket cap." },
      { field: "flow.maxTickets", message: "Flow ticket limit (6) must not exceed the ticket cap (4). Lower it or raise the ticket cap." },
    ]);
  });

  it("holds the Flow ticket limit under the execution slots", () => {
    expect(caps({ maxTicketsTotal: 10, maxActiveWork: 3, "flow.maxTickets": 4 })).toEqual([
      { field: "flow.maxTickets", message: "Flow ticket limit (4) must not exceed the execution slots (3). Lower it or raise the execution slots." },
    ]);
    expect(caps({ maxTicketsTotal: 10 })).toEqual([]);
  });
});

describe("renameSent", () => {
  it("sends only renames of pools the saved file had and the draft still names", () => {
    const base = { pools: { a: {}, b: {} } };
    expect(renameSent(base, { pools: { x: {}, b: {} } }, new Map([["x", "a"]]))).toEqual({ a: "x" });
    expect(renameSent(base, { pools: { b: {} } }, new Map([["x", "a"]]))).toEqual({});
    expect(renameSent(base, { pools: { a: {}, x: {} } }, new Map([["x", "a"]]))).toEqual({});
    expect(renameSent(base, { pools: { a: {}, b: {} } }, new Map([["a", "b"], ["b", "a"]]))).toEqual({ a: "b", b: "a" });
  });
});

describe("problems on fields", () => {
  const fields: FieldRef[] = [
    { key: "board", sec: "board", uid: "board|slot|board", slot: true },
    { key: "board.feed", sec: "board", uid: "board|number|board.feed", slot: false },
    { key: "maxActiveWork", sec: "flow", uid: "flow|number|maxActiveWork", slot: false },
    { key: "", sec: "json", uid: "json|json|", slot: false },
  ];

  it("finds the field, else the closest parent, else the whole file", () => {
    expect(fieldFor(fields, "board.feed")?.uid).toBe("board|number|board.feed");
    expect(fieldFor(fields, "board.undoSecs")?.uid).toBe("board|slot|board");
    expect(fieldFor(fields, "harness")?.uid).toBe("json|json|");
  });

  it("shows each problem on its field and on the whole file, and counts them per section", () => {
    const painted = paintProblems(
      fields,
      [
        { field: "board.feed", message: "must be 1 or more" },
        { field: "maxActiveWork", message: "too many" },
      ],
      new Map(),
    );
    expect(painted.errors.get("board|number|board.feed")).toBe("must be 1 or more");
    expect(painted.errors.get("json|json|")).toBe("board.feed: must be 1 or more maxActiveWork: too many");
    expect(painted.counts.get("board")).toBe(1);
    expect(painted.counts.get("flow")).toBe(1);
    expect(painted.counts.get("json")).toBeUndefined();
  });

  it("keeps a field's own typing problem off the whole file", () => {
    const painted = paintProblems(fields, [{ field: "board.feed", message: "Enter a number." }], new Map([["board.feed", {}]]));
    expect(painted.errors.get("json|json|")).toBeUndefined();
  });

  it("prefixes a problem with its key unless the message already starts with it", () => {
    expect(problemLine({ field: "a.b", message: "bad" })).toBe("a.b: bad");
    expect(problemLine({ field: "a.b", message: "a.b is bad" })).toBe("a.b is bad");
    expect(problemLine({ field: "a.b", message: "bad" }, "a.b")).toBe("bad");
    expect(problemLine({ field: "", message: "bad" })).toBe("bad");
  });

  it("reads field errors out of a 422 body", () => {
    expect(fieldErrorsOf({ error: "x", errors: [{ field: "a", message: "b" }] })).toEqual([{ field: "a", message: "b" }]);
    expect(fieldErrorsOf({ error: "x", errors: [] })).toBeNull();
    expect(fieldErrorsOf(null)).toBeNull();
  });
});
