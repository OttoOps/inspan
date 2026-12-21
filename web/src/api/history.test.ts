import { describe, expect, it } from "vitest";
import { filterCtx, NO_FILTER, historyMatches } from "../filter/match";
import { boardState, dispatchHistory } from "../test/fixtures";
import fixture from "./fixtures/dispatch-history.json";
import type { DispatchHistory } from "./generated/DispatchHistory";
import type { HistoryEvent } from "./generated/HistoryEvent";
import { liveHistory } from "./history";

const RUST = fixture as DispatchHistory;
const AS_OF = Date.parse(RUST.asOf);
const min = (n: number) => n * 60_000;

function merge(n: number, observedAt: string): HistoryEvent {
  return {
    id: `merge:github:acme/widgets#${n}`,
    kind: "merge",
    observedAt,
    mergedAt: null,
    pr: { forge: "github", repo: "acme/widgets", number: n, reference: `acme/widgets#${n}`, url: `https://github.com/acme/widgets/pull/${n}` },
    tickets: [],
    repo: "acme/widgets",
    project: null,
  };
}

describe("the Rust dispatch history contract", () => {
  it("reads one observed merge followed by two ticket starts", () => {
    const live = liveHistory(RUST, AS_OF);

    expect(live.status).toBe("complete");
    expect(live.merges).toEqual({ count: 1, exact: true });
    expect(live.starts).toEqual({ count: 2, exact: true });
    expect(live.events.map((e) => e.kind)).toEqual(["start", "start", "merge"]);
    const m = live.events[2];
    expect(m?.observedAt).not.toBe(m?.mergedAt);
    expect(m?.pr?.reference).toBe("acme/widgets#7");
    expect(live.events[0]?.tickets[0]?.done).toBe(true);
  });

  it("expires each event an hour after inspan observed it, without another push", () => {
    const merged = Date.parse(RUST.events[2]!.observedAt);

    const after = liveHistory(RUST, merged + min(60) + 1000);

    expect(after.merges).toEqual({ count: 0, exact: true });
    expect(after.starts).toEqual({ count: 2, exact: true });
    expect(liveHistory(RUST, AS_OF + min(60) + 1000).events).toEqual([]);
  });
});

describe("liveHistory", () => {
  it("tells an empty hour, partial history and an unavailable read apart", () => {
    expect(liveHistory(dispatchHistory(), Date.parse("2026-12-01T10:00:00Z"))).toMatchObject({ status: "complete", merges: { count: 0, exact: true } });
    const young = dispatchHistory({ status: "partial", staleAfter: "2026-12-01T10:40:00Z", gaps: [{ kind: "recording", since: "2026-12-01T09:30:00Z" }] });
    expect(liveHistory(young, Date.parse("2026-12-01T10:00:00Z")).status).toBe("partial");
    expect(liveHistory(young, Date.parse("2026-12-01T10:31:00Z")).status).toBe("complete");
    const watcher = dispatchHistory({ status: "partial", gaps: [{ kind: "watcher", since: null }] });
    expect(liveHistory(watcher, Date.parse("2026-12-01T11:00:00Z")).status).toBe("partial");
    const down = liveHistory(dispatchHistory({ status: "unavailable", error: "store read failed" }), Date.parse("2026-12-01T10:00:00Z"));
    expect(down).toMatchObject({ status: "unavailable", merges: { count: 0, exact: false }, error: "store read failed" });
    expect(liveHistory(undefined, 0).status).toBe("unavailable");
  });

  it("marks a snapshot partial once the watcher's coverage goes stale", () => {
    const h = dispatchHistory();

    expect(liveHistory(h, Date.parse("2026-12-01T10:28:00Z")).status).toBe("complete");
    const late = liveHistory(h, Date.parse("2026-12-01T10:29:00Z"));
    expect(late.status).toBe("partial");
    expect(late.gaps).toEqual([{ kind: "watcher", since: h.observedThrough }]);
    expect(liveHistory(dispatchHistory({ staleAfter: null }), Date.parse(h.asOf)).gaps).toEqual([{ kind: "watcher", since: h.observedThrough }]);
  });

  it("keeps an event through the second the server's window would still include it", () => {
    const e = merge(7, "2026-12-01T09:30:00Z");
    const h = dispatchHistory({ staleAfter: "2026-12-01T11:00:00Z", merges: { total: 1, shown: 1 }, events: [e] });
    const edge = Date.parse(e.observedAt) + min(60);

    expect(liveHistory(h, edge + 999).merges).toEqual({ count: 1, exact: true });
    expect(liveHistory(h, edge + 1000).merges).toEqual({ count: 0, exact: true });
  });

  it("keeps totals honest while details are truncated", () => {
    const shown = Array.from({ length: 50 }, (_, i) => merge(200 - i, `2026-12-01T09:${String(59 - i).padStart(2, "0")}:00Z`));
    const h = dispatchHistory({ merges: { total: 55, shown: 50 }, truncated: true, events: shown });
    const t0 = Date.parse(h.asOf);

    expect(liveHistory(h, t0).merges).toEqual({ count: 55, exact: true });
    expect(liveHistory(h, t0 + min(5)).merges).toEqual({ count: 55, exact: false });
    expect(liveHistory(h, t0 + min(10) + 1000).merges).toEqual({ count: 49, exact: true });
    expect(liveHistory(h, t0).truncated).toBe(true);
  });
});

describe("historyMatches", () => {
  it("finds a standalone merge by the title recorded at the forge", () => {
    const ctx = filterCtx(boardState(), new Set());
    const entry = merge(9, RUST.events[2]!.observedAt);
    const named = { ...entry, pr: { ...entry.pr!, title: "Fix missing receipts" } };
    const filter = { ...NO_FILTER, q: "receipts" };
    expect(historyMatches(named, filter, ctx)).toBe(true);
    expect(historyMatches(entry, filter, ctx)).toBe(false);
  });

  it("applies the board's project and text filters", () => {
    const ctx = filterCtx(boardState(), new Set());
    const e = RUST.events[2]!;
    const other = merge(9, RUST.events[2]!.observedAt);

    expect(historyMatches(e, { ...NO_FILTER, projects: new Set(["acme/widgets"]) }, ctx)).toBe(true);
    expect(historyMatches({ ...other, repo: "acme/gadgets" }, { ...NO_FILTER, projects: new Set(["acme/widgets"]) }, ctx)).toBe(false);
    expect(historyMatches(e, { ...NO_FILTER, q: "widgets#41" }, ctx)).toBe(true);
    expect(historyMatches(other, { ...NO_FILTER, q: "widgets#41" }, ctx)).toBe(false);
  });

  it("matches a merge by any ticket it names, whatever their order", () => {
    const ctx = filterCtx(boardState(), new Set());
    const ticket = (thread: string, done: boolean) => ({ thread, missing: false, label: null, issue: null, part: null, initiative: null, done });
    const both = { ...merge(9, RUST.events[2]!.observedAt), tickets: [ticket("mcp:open", false), ticket("mcp:shipped", true)] };
    const done = { ...NO_FILTER, statuses: new Set(["done"]) };

    expect(historyMatches(both, done, ctx)).toBe(true);
    expect(historyMatches({ ...both, tickets: [...both.tickets].reverse() }, done, ctx)).toBe(true);
    expect(historyMatches({ ...both, tickets: [both.tickets[0]!] }, done, ctx)).toBe(false);
    const issues = { ...both, tickets: [{ ...ticket("mcp:open", false), issue: "acme/widgets#50" }, { ...ticket("mcp:shipped", true), issue: "acme/widgets#51" }] };
    expect(historyMatches(issues, { ...done, q: "widgets#51" }, ctx)).toBe(true);
    expect(historyMatches(issues, { ...done, q: "widgets#50" }, ctx)).toBe(false);
    const project = { ...issues, project: { id: "p-a", title: "Alpha" } };
    expect(historyMatches(project, { ...done, q: "Alpha" }, ctx)).toBe(false);
    const gone = { ...both, tickets: [both.tickets[0]!, { ...ticket("mcp:gone", false), missing: true }] };
    expect(historyMatches(gone, { ...NO_FILTER, q: "mcp:gone" }, ctx)).toBe(true);
    const placed = filterCtx(
      boardState({ settled: { tickets: [{ thread: "mcp:shipped", label: "widgets#51", repo: "acme/gadgets", project: { id: "p-b", title: "Beta" } }], asks: [] } }),
      new Set(),
    );
    expect(historyMatches(project, { ...NO_FILTER, q: "Beta" }, placed)).toBe(true);
  });
});
