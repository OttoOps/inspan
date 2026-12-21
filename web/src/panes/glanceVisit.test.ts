import { describe, expect, it, vi } from "vitest";
import { history, merge, MIN, start } from "../test/history";
import { NOW } from "../test/tickets";
import type { PrefStorage } from "../theme/prefs";
import { transitionText } from "./GlanceChanges";
import { arrivedSince, changedGroups, readVisit, recentActivity, saveVisit, VISIT_KEY, type Visit } from "./glanceVisit";
import { movementOf } from "./movement";

const id = "initiative 71";
const key = "b".repeat(32);
const session = "a".repeat(32);
const previous: Visit = { session, at: NOW - 5 * MIN, through: NOW - 5 * MIN, groups: { [key]: { state: "blocked", activity: null } } };

describe("visits to Glance", () => {
  it("distinguishes the merge, an end to the block and confirmed activity", () => {
    const m = movementOf(history([merge(12, 1), start("t1", 8)]), NOW);
    expect(recentActivity(previous, m)).toEqual({ merges: 1, starts: 0 });
    const change = (current: Visit) => changedGroups(previous, current, [id], [key]);
    expect(change({ ...previous, at: NOW })).toEqual([]);
    const ready = { state: "waiting" as const, activity: null };
    expect(change({ ...previous, groups: { [key]: ready } })).toEqual([{ id, before: previous.groups[key], now: ready }]);
    const running = { state: "moving" as const, activity: "worker" as const };
    expect(change({ ...previous, groups: { [key]: running } })[0]?.now).toEqual(running);
    const sibling = { state: "blocked" as const, activity: "worker" as const };
    expect(change({ ...previous, groups: { [key]: sibling } })[0]?.now).toEqual(sibling);
  });

  it("describes the real change even when the group remains blocked", () => {
    const before = { state: "blocked" as const, activity: "worker" as const };
    const stopped = { ...before, activity: null };
    const waiting = { state: "waiting" as const, activity: null };
    const running = { state: "moving" as const, activity: "worker" as const };
    expect(transitionText({ id, before, now: stopped })).toBe("no worker running");
    expect(transitionText({ id, before: stopped, now: before })).toBe("worker running, still blocked");
    expect(transitionText({ id, before: stopped, now: waiting })).toBe("unblocked, still waiting");
    expect(transitionText({ id, before: stopped, now: running })).toBe("unblocked and running");
    expect(transitionText({ id, before: waiting, now: running })).toBe("worker now running");
    expect(transitionText({ id, before: { ...running, state: "needs" }, now: running })).toBe("no longer needs you, worker still running");
    expect(transitionText({ id, before: { ...running, state: "stalled" }, now: running })).toBe("no longer stalled, worker still running");
    expect(transitionText({ id, before: waiting, now: { ...running, activity: "ticket" } })).toBe("ticket now active");
  });

  it("distinguishes an active parent ticket from a worker joining the same blocked project", () => {
    const ticket = { state: "blocked" as const, activity: "ticket" as const };
    const worker = { ...ticket, activity: "worker" as const };
    const first = { ...previous, groups: { [key]: ticket } };
    const second = { ...first, at: NOW, groups: { [key]: worker } };
    expect(changedGroups(first, second, [id], [key]).map(transitionText)).toEqual(["worker running, still blocked"]);
    expect(transitionText({ id, before: worker, now: ticket })).toBe("worker stopped, ticket active");
    expect(transitionText({ id, before: worker, now: { ...ticket, state: "moving" } })).toBe("unblocked, ticket active");
  });

  it("counts workers and remaining prerequisites independently on the same blocked issue", () => {
    const blocked = { ...previous.groups[key]!, issue: "d".repeat(32), prerequisites: 2, workers: 1, activity: "worker" as const };
    const first = { ...previous, groups: { [key]: blocked } };
    const compare = (now: Partial<typeof blocked>) => changedGroups(first, {
      ...first, at: NOW, groups: { [key]: { ...blocked, ...now } },
    }, [id], [key]).map(transitionText);
    expect(compare({ workers: 2 })).toEqual(["2 workers, still blocked"]);
    expect(compare({ prerequisites: 1 })).toEqual(["1 fewer prerequisite, still blocked"]);
    expect(compare({ prerequisites: 4 })).toEqual(["2 more prerequisites, still blocked"]);
    expect(compare({ prerequisites: 1, issue: "e".repeat(32) })).toEqual([]);
    expect(compare({ prerequisites: undefined, issue: undefined })).toEqual([]);
  });

  it("only flags current requests created within the observed interval", () => {
    const window = { from: previous.through, to: NOW };
    const iso = (at: number) => new Date(at).toISOString();
    expect(arrivedSince(iso(window.from!), window)).toBe(false);
    expect(arrivedSince(iso(NOW), window)).toBe(true);
    expect(arrivedSince(iso(NOW + 1), window)).toBe(false);
    expect(arrivedSince(iso(NOW - MIN), { ...window, from: null })).toBe(false);
    expect(arrivedSince(iso(NOW - MIN), null)).toBe(false);
    expect(arrivedSince("unknown", window)).toBe(false);
    const tied = { ...window, added: new Set(["card:arrived"]) };
    expect(arrivedSince(iso(window.from!), tied, "card:arrived")).toBe(true);
    expect(arrivedSince(iso(window.from!), tied, "card:seen")).toBe(false);
    expect(arrivedSince(iso(window.from! - 1), tied, "card:arrived")).toBe(false);
  });

  it("never infers completion for a vanished project or compares unrelated sessions", () => {
    const other: Visit = { ...previous, at: NOW, groups: { [key]: { state: "done", activity: null } } };
    expect(changedGroups(previous, other, [id], [key])).toHaveLength(1);
    expect(changedGroups(previous, { ...other, groups: {} }, [id], [key])).toEqual([]);
    expect(changedGroups(previous, { ...other, session: "c".repeat(32) }, [id], [key])).toEqual([]);
    expect(changedGroups(previous, { ...other, at: previous.at - 1 }, [id], [key])).toEqual([]);
  });

  it("counts observed changes once and only from fully covered intervals", () => {
    const m = movementOf(history([merge(1, 4), start("t3", 0), start("t3", 1), start("t2", 5)]), NOW);
    expect(recentActivity(previous, m)).toEqual({ merges: 1, starts: 1 });
    expect(recentActivity({ ...previous, through: NOW - 61 * MIN }, m)).toBeNull();
    expect(recentActivity({ ...previous, through: null }, m)).toBeNull();
    for (const variant of [
      { asOf: previous.through! - 1 }, { filtered: true }, { offline: NOW }, { state: "unknown" as const },
      { gaps: [{ kind: "watcher" as const, since: null }] }, { starts: { count: 3, exact: true } },
      { merges: { count: 1, exact: false } },
    ]) expect(recentActivity(previous, { ...m, ...variant })).toBeNull();
    const added = new Set(["event:start:t2"]);
    expect(recentActivity(previous, m, added)).toEqual({ merges: 1, starts: 2 });
    expect(recentActivity({ ...previous, incompleteHistory: true }, m, added)).toEqual({ merges: 1, starts: 1 });
  });

  it("ignores invalid, expired, unavailable and newer stored observations", () => {
    const data = new Map<string, string>();
    const store: PrefStorage = { getItem: k => data.get(k) ?? null, setItem: (k, v) => data.set(k, v), removeItem: k => data.delete(k) };
    for (const invalid of [
      { boundary: ["raw"] }, { boundary: Array(257).fill(key) }, { incompleteHistory: 1 },
      { decisions: ["raw"] }, { decisions: Array(257).fill(key) },
      ...[{ workers: -1 }, { prerequisites: 0.5 }, { issue: "raw" }].map(v => ({ groups: { [key]: { ...previous.groups[key], ...v } } })),
    ]) {
      data.set(VISIT_KEY, JSON.stringify({ ...previous, ...invalid }));
      expect(readVisit(store, NOW)).toBeNull();
    }
    for (const raw of ["", "null", "{", "[]", JSON.stringify({ ...previous, groups: 2 }), JSON.stringify({ ...previous, groups: { bad: {} } }), JSON.stringify({ ...previous, groups: { [key]: null } })]) {
      data.set(VISIT_KEY, raw);
      expect(readVisit(store, NOW)).toBeNull();
    }
    vi.useFakeTimers();
    try {
      vi.setSystemTime(NOW);
      saveVisit(store, previous);
      saveVisit(store, { ...previous, at: NOW, through: NOW - 20 * MIN });
      saveVisit(store, { ...previous, at: NOW - 15 * MIN });
      expect(readVisit(store, NOW)).toEqual(previous);
      expect(readVisit(store, NOW - 10 * MIN)).toBeNull();
      expect(readVisit(store, NOW + 8 * 86400_000)).toBeNull();
    } finally {
      vi.useRealTimers();
    }
    const denied = () => { throw new Error("Storage blocked"); };
    expect(readVisit({ ...store, getItem: denied }, NOW)).toBeNull();
    expect(() => saveVisit({ ...store, setItem: denied }, previous)).not.toThrow();
  });
});
