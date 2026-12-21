import { describe, expect, it } from "vitest";
import type { DispatchHistory } from "../api/generated/DispatchHistory";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { hmAt } from "../shell/time";
import { boardState } from "../test/fixtures";
import { at, history, merge, MIN, start, tix } from "../test/history";
import { NOW, ticket } from "../test/tickets";
import { periodsOf } from "./GlanceTimeline";
import { gapText, moveNotes, moveSay } from "./GlanceMovement";
import { evidenceOf, fresher, heldMile, milestones, moveKey, movementOf, nextChange, threadLinks, type Movement, type Placer, type Scope } from "./movement";

const ids = (h: DispatchHistory, now = NOW) => movementOf(h, now).events.map((e) => e.id);

describe("Glance timeline", () => {
  it("bins observed changes, including both ends, once in the filtered hour", () => {
    const h = history([merge(1, 60), start("a", 58), start("b", 2.1), merge(2, 1), merge(2, 0), start("c", 0)]);
    const chart = (m: Movement) => periodsOf(m.from, m.events.map((x) => ({ key: moveKey(x), x, gone: false })));
    const periods = chart(movementOf(h, NOW));
    expect(periods).toHaveLength(30);
    expect(periods[0]?.merge).toBe(1);
    expect(periods[1]?.start).toBe(1);
    expect(periods[28]?.start).toBe(1);
    expect(periods[29]).toMatchObject({ label: "Last 2 minutes", merge: 1, start: 1 });
    const filtered = movementOf(h, NOW, { on: true, history: (e) => e.kind === "start" });
    expect(chart(filtered).flatMap((p) => [...p.keys])).toHaveLength(3);
    expect(chart(movementOf(h, NOW + MIN))[0]?.merge).toBe(0);
  });
});

describe("movementOf", () => {
  it("counts merges and starts separately and lists them newest first", () => {
    const m = movementOf(history([merge(7, 20, [tix("th-41")]), start("th-42", 15), start("th-43", 10)]), NOW);

    expect(m.state).toBe("moved");
    expect(m.merges).toEqual({ count: 1, exact: true });
    expect(m.starts).toEqual({ count: 2, exact: true });
    expect(m.events.map((e) => e.id)).toEqual(["start:th-43", "start:th-42", "merge:github:acme/widgets#7"]);
    expect(moveSay(m)).toBe("1 PR merged · 2 tickets started");
  });

  it("drops a repeated event, keeping the first observation, and keeps merges whose references redact alike apart", () => {
    const h = history([merge(7, 20), merge(7, 12), start("th-42", 15), start("th-42", 15)], { merges: { total: 2, shown: 2 }, starts: { total: 2, shown: 2 } });

    const m = movementOf(h, NOW);

    expect(m.events.map((e) => e.observedAt)).toEqual([at(15), at(20)]);
    expect(m.merges.count).toBe(1);
    expect(m.starts.count).toBe(1);
    const pr = { ...merge(7, 0).pr!, repo: "[redacted]", reference: "[redacted]#7" };
    const alike = history([merge(7, 20, [], { id: "redacted:merge:aa", pr }), merge(7, 12, [], { id: "redacted:merge:bb", pr })]);
    expect(movementOf(alike, NOW).merges).toEqual({ count: 2, exact: true });
  });

  it("lets a repeated merge leave the hour with its first observation", () => {
    const h = history([merge(7, 50), merge(7, 20)], { merges: { total: 2, shown: 2 }, staleAfter: at(-90) });
    const due = nextChange(h, NOW);

    expect(due).toBe(Date.parse(at(50)) + 60 * MIN + 1000);
    expect(movementOf(h, due - 1).merges).toEqual({ count: 1, exact: true });
    expect(movementOf(h, due).state).toBe("empty");
    expect(movementOf(h, due).merges).toEqual({ count: 0, exact: true });
  });

  it("expires an event an hour after inspan saw it, and names that moment for the timer", () => {
    const h = history([merge(7, 50), start("th-42", 30)], { staleAfter: at(-90) });
    const due = nextChange(h, NOW);

    expect(due).toBe(Date.parse(at(50)) + 60 * MIN + 1000);
    expect(ids(h, due - 1)).toEqual(["start:th-42", "merge:github:acme/widgets#7"]);
    expect(ids(h, due)).toEqual(["start:th-42"]);
    expect(moveSay(movementOf(h, due))).toBe("1 ticket started");
    expect(nextChange(h, due)).toBe(Date.parse(at(30)) + 60 * MIN + 1000);
    expect(movementOf(h, Date.parse(at(30)) + 60 * MIN + 1000).state).toBe("empty");
  });

  it("turns partial once the snapshot outlives its merge check, without another push", () => {
    const h = history([], { staleAfter: at(-5) });
    const due = nextChange(h, NOW);

    expect(due).toBe(Date.parse(at(-5)) + 1000);
    expect(movementOf(h, due - 1).gaps).toEqual([]);
    expect(movementOf(h, due).gaps).toEqual([{ kind: "watcher", since: h.observedThrough }]);
    expect(movementOf(h, due).state).toBe("empty");
  });

  it("places a late-arriving event by when inspan saw it and leaves out one already past the hour", () => {
    const first = history([start("th-43", 5)]);
    const late = history([start("th-43", 5), merge(9, 25), merge(8, 61)], { asOf: at(-1) });

    expect(ids(first)).toEqual(["start:th-43"]);
    expect(ids(late)).toEqual(["start:th-43", "merge:github:acme/widgets#9"]);
    expect(movementOf(late, NOW).merges.count).toBe(1);
  });

  it("counts only the events in the filter's scope and says how many it hides", () => {
    const h = history([merge(7, 20, [tix("th-41")]), start("th-42", 15), start("th-43", 10)]);
    const scope = { on: true, history: (e: HistoryEvent) => e.tickets.some((t) => t.thread === "th-42") };

    const m = movementOf(h, NOW, scope);

    expect(m.events.map((e) => e.id)).toEqual(["start:th-42"]);
    expect(m.merges).toEqual({ count: 0, exact: true });
    expect(m.starts).toEqual({ count: 1, exact: true });
    expect(m.hidden).toBe(2);
    expect(moveSay(m)).toBe("1 ticket started");
    expect(moveNotes(m)).toContain("2 more hidden by the filter.");
    const none = movementOf(h, NOW, { on: true, history: () => false });
    expect(none.state).toBe("empty");
    expect(moveSay(none)).toBe("No changes match the filter · 3 hidden");
  });

  it("calls a count a floor once it cannot be exact, and says why", () => {
    const h = history([merge(7, 20), merge(6, 40)], { merges: { total: 55, shown: 2 }, truncated: true, staleAfter: at(-90) });

    const all = movementOf(h, NOW);
    expect(all.merges).toEqual({ count: 55, exact: true });
    expect(moveNotes(all)).toContain("Listing the newest 2 of 55 merges.");
    const filtered = movementOf(h, NOW, { on: true, history: (e) => e.id.endsWith("#7") });
    expect(filtered.merges).toEqual({ count: 1, exact: false });
    expect(moveSay(filtered)).toBe("1+ PRs merged");
    expect(moveNotes(filtered)).toContain("The filter can check only the newest 2 merges, so more may match.");
    const later = movementOf(h, NOW + 5 * MIN);
    expect(later.merges).toEqual({ count: 2, exact: false });
    expect(moveSay(later)).toBe("2+ PRs merged");
    expect(moveNotes(later)).toContain("Listing the newest 2 merges; older ones may still be inside the hour.");
    expect(movementOf(h, NOW + 25 * MIN).merges).toEqual({ count: 1, exact: true });
    expect(movementOf(h, NOW + 25 * MIN, { on: true, history: (e) => e.id.endsWith("#7") }).merges).toEqual({ count: 1, exact: true });
    const none = movementOf(h, NOW, { on: true, history: () => false });
    expect(none.state).toBe("empty");
    expect(moveSay(none)).toBe("No listed changes match the filter · 2 hidden");
    expect(moveNotes(none)).toEqual([expect.stringMatching(/^The filter hides all 2 changes listed since \d\d:\d\d\.$/), "The filter can check only the newest 2 merges, so more may match."]);
  });

  it("reads Unknown when the read failed and No recorded changes for a verified empty hour", () => {
    const failed = movementOf(history([], { status: "unavailable", error: "store read failed" }), NOW);
    expect(failed.state).toBe("unknown");
    expect(moveSay(failed)).toBe("Unknown");
    expect(moveNotes(failed)[0]).toContain("store read failed");
    expect(moveSay(movementOf(null, NOW))).toBe("Unknown");
    const empty = movementOf(history([]), NOW);
    expect(empty.state).toBe("empty");
    expect(empty.gaps).toEqual([]);
    expect(moveSay(empty)).toBe("No recorded changes");
    const offline = movementOf(history([], { asOf: at(-3) }), NOW, undefined, Date.parse(at(5)));
    expect(moveNotes(offline)).toEqual([expect.stringMatching(/^No merges or ticket starts recorded since/), `The board has been offline since ${hmAt(Date.parse(at(5)))}; changes after ${hmAt(Date.parse(at(-3)))} are not shown.`]);
  });

  it("discloses each gap in plain words", () => {
    const m = movementOf(history([], { recordedSince: at(20), gaps: [{ kind: "recording", since: at(20) }, { kind: "lost", since: at(10) }] }), NOW);

    expect(m.gaps.map((g) => g.kind)).toEqual(["recording", "lost"]);
    expect(moveNotes(m).slice(1)).toEqual(m.gaps.map(gapText));
    expect(gapText({ kind: "watcher", since: null })).toBe("Merges have not been fully checked yet, so some may be missing.");
  });
});

describe("fresher", () => {
  it("keeps the newer read when an older response arrives late", () => {
    const now = history([start("th-43", 5)], { asOf: at(0) });
    const old = history([], { asOf: at(3) });

    expect(fresher(now, old)).toBe(now);
    expect(fresher(old, now)).toBe(now);
    expect(fresher(null, old)).toBe(old);
    expect(fresher(now, null)).toBeNull();
  });
});

describe("evidenceOf", () => {
  const board = boardState({ tree: [ticket(42, { link: "https://t3.example/thread/th-42" })] });
  const links = threadLinks(board);

  it("links a merge to its PR and a start to its thread, or its issue once the thread left the board", () => {
    expect(evidenceOf(merge(7, 5, [tix("th-41")]), links)).toEqual({ href: "https://github.com/acme/widgets/pull/7", thread: false, text: "acme/widgets#7" });
    expect(evidenceOf(start("th-42", 5), links)).toEqual({ href: "https://t3.example/thread/th-42", thread: true, text: "widgets#42" });
    expect(evidenceOf(start("th-43", 5), links)).toEqual({ href: "https://github.com/acme/widgets/issues/43", thread: false, text: "widgets#43" });
    expect(evidenceOf(start("th-42", 5, { missing: true }), links)?.thread).toBe(false);
    expect(evidenceOf(start("th-9", 5, { issue: "gitlab.acme.example/team/api#9", label: "api#9" }), links)?.href).toBe("https://gitlab.acme.example/team/api/-/issues/9");
    expect(evidenceOf(start("th-5", 5, { issue: "PROJ-5", label: "PROJ-5" }), links)).toBeNull();
    expect(evidenceOf(start("th-6", 5, { issue: "jira.acme.example/PROJ-6", label: "PROJ-6" }), links)?.href).toBe("https://jira.acme.example/browse/PROJ-6");
    expect(evidenceOf(merge(7, 5, [], { pr: { ...merge(7, 5).pr!, url: "javascript:alert(1)" } }), links)).toBeNull();
  });
});

describe("milestones", () => {
  const RUN: Record<string, string> = { "th-41": "run-1", "th-42": "run-1", "th-50": "run-2" };
  const place: Placer = (t) => RUN[t.thread] ?? null;
  const pick = (h: DispatchHistory, now = NOW, scope?: Scope) => Object.fromEntries([...milestones(movementOf(h, now, scope), place)].map(([id, x]) => [id, [x.e.id, x.more]]));

  it("picks each initiative's newest merge over a newer start, else its newest start, and counts the rest", () => {
    const h = history([start("th-42", 5), start("th-50", 8), merge(7, 20, [tix("th-41")]), start("th-41", 30), merge(9, 40, [tix("th-41")])]);

    expect(pick(h)).toEqual({ "run-1": ["merge:github:acme/widgets#7", 3], "run-2": ["start:th-50", 0] });
  });

  it("leaves an event with no confirmed initiative to the summary, and counts a merge once per initiative it names", () => {
    const h = history([start("th-43", 2), merge(7, 20, [tix("th-41"), tix("th-42"), tix("th-50"), tix("th-43")])]);

    expect(pick(h)).toEqual({ "run-1": ["merge:github:acme/widgets#7", 0], "run-2": ["merge:github:acme/widgets#7", 0] });
    expect(movementOf(h, NOW).events.map((e) => e.id)).toContain("start:th-43");
  });

  it("names none for an empty hour or a failed read", () => {
    expect(pick(history([]))).toEqual({});
    expect(pick(history([start("th-42", 5)], { status: "unavailable", error: "store read failed" }))).toEqual({});
    expect(milestones(null, place).size).toBe(0);
  });

  it("takes only what the filter keeps", () => {
    const h = history([start("th-42", 5), merge(7, 20, [tix("th-41")])]);
    const scope: Scope = { on: true, history: (e) => e.kind === "start" };

    expect(pick(h, NOW, scope)).toEqual({ "run-1": ["start:th-42", 0] });
  });

  it("hands over to the next event as one leaves the hour, with no new snapshot", () => {
    const h = history([start("th-42", 30), merge(7, 50, [tix("th-41")])], { staleAfter: at(-90) });
    const due = nextChange(h, NOW);

    expect(pick(h, due - 1)).toEqual({ "run-1": ["merge:github:acme/widgets#7", 1] });
    expect(pick(h, due)).toEqual({ "run-1": ["start:th-42", 0] });
    expect(pick(h, Date.parse(at(30)) + 60 * MIN + 1000)).toEqual({});
  });

  it("keeps a newer start through a late older one, and lets a late merge take its place", () => {
    const now = history([start("th-42", 5)]);
    const late = history([start("th-42", 5), start("th-41", 25)]);
    const merged = history([start("th-42", 5), start("th-41", 25), merge(7, 40, [tix("th-41")])]);

    expect(pick(now)).toEqual({ "run-1": ["start:th-42", 0] });
    expect(pick(late)).toEqual({ "run-1": ["start:th-42", 1] });
    expect(pick(merged)).toEqual({ "run-1": ["merge:github:acme/widgets#7", 2] });
  });

  it("places a shared merge only on the rows of the tickets the filter keeps", () => {
    const m = movementOf(history([merge(7, 20, [tix("th-41"), tix("th-50")])]), NOW);
    const keep = (_: HistoryEvent, i: number) => i === 0;

    expect([...milestones(m, place, { keep }).keys()]).toEqual(["run-1"]);
  });

  it("prefers an event it can link, then a merge, then the newest", () => {
    const m = movementOf(history([start("th-42", 5), start("th-41", 10), merge(7, 20, [tix("th-41")])]), NOW);
    const by = (linked: (e: HistoryEvent) => boolean) => milestones(m, place, { linked }).get("run-1")?.e.id;

    expect(by((e) => e.id !== "start:th-42")).toBe("merge:github:acme/widgets#7");
    expect(by((e) => e.id === "start:th-41")).toBe("start:th-41");
    expect(by(() => false)).toBe("merge:github:acme/widgets#7");
  });

  it("keeps a held milestone only while its row still has its event, with the row's current count", () => {
    const was = milestones(movementOf(history([start("th-42", 5), start("th-41", 10), merge(7, 20, [tix("th-41"), tix("th-50")])]), NOW), place);
    const held = was.get("run-1")!;
    const newer = milestones(movementOf(history([merge(9, 1, [tix("th-42")]), start("th-42", 5), merge(7, 20, [tix("th-41"), tix("th-50")])], { starts: { total: 3, shown: 1 } }), NOW), place);
    const moved = milestones(movementOf(history([start("th-42", 5), merge(7, 20, [tix("th-50")])]), NOW), place);

    expect(held.e.id).toBe("merge:github:acme/widgets#7");
    expect(heldMile(held, newer.get("run-1"))).toMatchObject({ e: held.e, more: 2, atLeast: true });
    expect(heldMile(held, moved.get("run-1"))?.e.id).toBe("start:th-42");
    expect(heldMile(held, undefined)).toBeNull();
    expect(heldMile(null, newer.get("run-1"))).toBeNull();
  });

  it("gives a held milestone its event's current tickets after the ticket moves to a new thread", () => {
    const launch = (thread: string): HistoryEvent => ({ ...start(thread, 5), id: "start:launch-9" });
    const held = milestones(movementOf(history([launch("th-42")]), NOW), place).get("run-1")!;
    const now = milestones(movementOf(history([launch("th-41")]), NOW), place).get("run-1");

    expect(heldMile(held, now)?.e.tickets.map((t) => t.thread)).toEqual(["th-41"]);
  });

  it("counts the rest as a floor when the hour is listed only in part", () => {
    const events = [start("th-42", 5), start("th-41", 10)];
    const floor = (h: DispatchHistory) => milestones(movementOf(h, NOW), place).get("run-1")?.atLeast;

    expect(floor(history(events))).toBe(false);
    expect(floor(history(events, { starts: { total: 3, shown: 2 } }))).toBe(true);
    expect(floor(history(events, { gaps: [{ kind: "watcher", since: at(20) }] }))).toBe(true);
  });
});
