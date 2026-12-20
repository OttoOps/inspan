import { describe, expect, it } from "vitest";
import type { DispatchHistory } from "../api/generated/DispatchHistory";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { hmAt } from "../shell/time";
import { boardState } from "../test/fixtures";
import { at, history, merge, MIN, start, tix } from "../test/history";
import { NOW, ticket } from "../test/tickets";
import { gapText, moveNotes, moveSay } from "./GlanceMovement";
import { evidenceOf, fresher, movementOf, nextChange, threadLinks } from "./movement";

const ids = (h: DispatchHistory, now = NOW) => movementOf(h, now).events.map((e) => e.id);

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
