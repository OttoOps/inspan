import { describe, expect, it } from "vitest";
import type { RunPreview } from "../api/board";
import type { RunEntry } from "../api/generated/RunEntry";
import { outcomeOf, partial } from "./runOutcome";

const e = (n: number, status: string, why = "", repo = "acme/widgets"): RunEntry => ({ id: `${repo}#${n}`, repo, number: n, label: `${repo.split("/")[1]}#${n}`, url: `https://github.com/${repo}/issues/${n}`, title: `Issue ${n}`, status, why });
const prev = (over: Partial<RunPreview> = {}): RunPreview => ({ slots: 2, free: 1, optIn: [], start: [e(1, "start")], wait: [e(2, "waiting", "waits on widgets#1")], skipped: [], ...over });
const member = (n: number, repo = "acme/widgets") => ({ repo, number: n });

describe("run outcome", () => {
  it("is clean when the run starts as previewed", () => {
    const o = outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(2)] }, optIn: [], preview: prev(), pick: { picked: [{ label: "widgets#1", run: "r1", launched: { ok: true } }] } });
    expect(o).toEqual({ id: "r1", members: 2, lines: [] });
    expect(partial(o)).toBe(false);
  });

  it("names issues that left, joined, moved between lists or took the label after the preview", () => {
    const got = prev({ start: [e(3, "start")], wait: [e(1, "waiting", "Waits on a free run slot.")], optIn: [e(3, "start")], skipped: [e(2, "skipped", "Closed.")] });
    const o = outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(3)] }, optIn: [{ issue: "acme/widgets#3", status: "added" }], preview: got });
    expect(o.lines).toEqual(["The flow changed after the preview: acme/widgets#2 left the run (Closed); acme/widgets#3 joined it; acme/widgets#1 now waits instead of starting (Waits on a free run slot); acme/widgets#3 also took the opt-in label."]);
  });

  it("names a changed wait reason and a label someone else added", () => {
    const shown = prev({ optIn: [e(1, "start")] });
    const got = prev({ optIn: [], wait: [e(2, "waiting", "Waits on widgets#7.")] });
    expect(outcomeOf(shown, { run: { id: "r1", members: [member(1), member(2)] }, optIn: [], preview: got }).lines).toEqual([
      "The flow changed after the preview: acme/widgets#2 now waits for another reason (Waits on widgets#7); acme/widgets#1 no longer needed the opt-in label, so the run did not add it.",
    ]);
  });

  it("reports a failed opt-in once, even for an issue that joined after the preview", () => {
    const got = prev({ wait: [e(2, "waiting", "waits on widgets#1"), e(4, "waiting")], optIn: [e(4, "waiting")] });
    const o = outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(2)] }, optIn: [{ issue: "acme/widgets#4", status: "error", error: "GitHub refused the label" }], preview: got });
    expect(o.lines).toEqual(["acme/widgets#4 could not be opted in, so it stays out of the run: GitHub refused the label."]);
  });

  it("reports the run's own first-pick failures and deferrals", () => {
    const pick = { picked: [{ label: "widgets#1", run: "r1", error: "T3 is not reachable" }, { label: "widgets#9", run: "r0", error: "other run" }, { label: "widgets#2", run: "r1", reason: "another launch of it is under way" }] };
    expect(outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(2)] }, preview: prev(), pick }).lines).toEqual(["widgets#1 could not launch: T3 is not reachable.", "widgets#2 did not launch yet: another launch of it is under way."]);
    expect(outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(2)] }, preview: prev(), pick: { error: "flow read failed" } }).lines).toEqual(["The run's first launch pass failed: flow read failed. The run launches its issues on later passes."]);
    const nested = { picked: [{ label: "widgets#1", run: "r1", launched: { ok: false, error: "T3 refused the thread" } }, { label: "widgets#2", run: "r1", launched: { ok: false, atCap: true, error: "the ticket cap is full" } }, { label: "widgets#3", run: "r1", launched: { ok: true } }] };
    expect(outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(2)] }, preview: prev(), pick: nested }).lines).toEqual(["widgets#1 could not launch: T3 refused the thread.", "widgets#2 did not launch yet: the ticket cap is full. The run tries again."]);
  });

  it("tells two repositories' issues with the same number apart", () => {
    const shown = prev({ start: [e(5, "start"), e(5, "start", "", "beta/widgets")], wait: [] });
    const o = outcomeOf(shown, { run: { id: "r1", members: [member(5)] }, preview: prev({ start: [e(5, "start")], wait: [], skipped: [e(5, "skipped", "Closed.", "beta/widgets")] }) });
    expect(o.lines).toEqual(["The flow changed after the preview: beta/widgets#5 left the run (Closed)."]);
  });

  it("names a first-pick failure by its full reference when two members share a label", () => {
    const pick = { picked: [{ label: "widgets#1", url: "https://github.com/beta/widgets/issues/1", run: "r1", error: "T3 is not reachable" }, { label: "widgets#1", url: "https://github.com/acme/widgets/issues/1", run: "r1", launched: { ok: true } }] };
    expect(outcomeOf(prev(), { run: { id: "r1", members: [member(1), member(2)] }, preview: prev(), pick }).lines).toEqual(["beta/widgets#1 could not launch: T3 is not reachable."]);
  });

  it("summarizes a Jira map run start and reports child changes and launch errors", () => {
    const site = "jira.acme.example/jira";
    const base = "https://jira.acme.example/jira/browse";
    const me = (key: string, status: string, why = "") => ({ site, key, url: `${base}/${key}`, title: `Ticket ${key}`, status, why });
    const shown = {
      target: { kind: "jiraMap" as const, site, key: "PROJ-1", url: `${base}/PROJ-1` },
      children: 2,
      membership: "sha256:abc",
      membershipConfirmed: true,
      verdict: "complete" as const,
      read: { verdict: "complete" as const },
      search: { verdict: "complete" as const },
      slots: 2,
      free: 2,
      start: [me("PROJ-2", "start", "Starts now")],
      wait: [me("PROJ-3", "waiting", "Waits on PROJ-2")],
      skipped: [],
      problems: [],
    };
    const clean = outcomeOf(shown, {
      run: { id: "run-1", members: [], jira: [{ site, key: "PROJ-2" }, { site, key: "PROJ-3" }] },
      preview: shown,
      pick: { picked: [{ label: "PROJ-2", run: "run-1", launched: { ok: true } }] },
    });
    expect(clean).toEqual({ id: "run-1", members: 2, lines: [] });
    expect(partial(clean)).toBe(false);

    const failed = outcomeOf(shown, {
      run: { id: "run-1", members: [], jira: [{ site, key: "PROJ-2" }, { site, key: "PROJ-3" }] },
      preview: { ...shown, start: [], wait: [me("PROJ-2", "ready", "Waits for a free run slot"), me("PROJ-3", "waiting", "Waits on PROJ-2")] },
      pick: { picked: [{ label: "PROJ-2", run: "run-1", error: "T3 is down" }] },
    });
    expect(failed.lines).toEqual([
      "The flow changed after the preview: PROJ-2 now waits instead of starting (Waits for a free run slot).",
      "PROJ-2 could not launch: T3 is down.",
    ]);
  });
});
