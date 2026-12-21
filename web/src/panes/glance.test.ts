import { describe, expect, it } from "vitest";
import { cardKey } from "../api/board";
import { at, blocked, wait } from "../test/flow";
import { card } from "../test/fixtures";
import { flowWith, minsAgo, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { glanceState, workReason } from "./glance";
import { glanceRows, initRows, investigations } from "./initiatives";
import { FlowIndex } from "./needs";
import { dispatchOf, healthCtx } from "./tickets";

const base = rollup("project", { ticketThreads: ["th-10"] });
const progress = { ...base.progress, graphReady: [], ready: 0 };

function withDependency() {
  return flowWith([{ ...base, progress: { ...progress, graphWaiting: ["acme/widgets#12"] } }], [
    node(10, base.id), node(12, base.id, { ticket: null, blockedBy: ["acme/widgets#90"] }),
    node(90, null, { title: "Migrate storage" }),
  ]);
}

function snapshot(tree = [ticket(10)], flow = flowWith([base], [node(10, base.id)]), cards = [] as ReturnType<typeof card>[], read = NOW, held?: Set<string>) {
  const fx = new FlowIndex(flow);
  const d = dispatchOf(tree, cards, fx, { now: NOW, stallThresholdMins: 120, held });
  const ctx = healthCtx(d, fx, 120, NOW);
  const inv = investigations(d, { ...ctx, now: read, graph: fx, graphGroups: true, graphStale: false, t3Down: false });
  return glanceRows(initRows(d, ctx, true), inv, flow);
}

describe("Glance work summaries", () => {
  it("distinguishes a ticketed group and a queued group from unstarted, standalone and completed work", () => {
    const flow = flowWith([
      base,
      rollup("queued", { progress: { ...progress, graphReady: ["acme/widgets#11"] } }),
      rollup("later", { progress }),
      rollup("finished", { completed: true, progress: { ...progress, total: 2 } }),
    ], [node(10, base.id), node(11, "queued", { ticket: null, ready: true })]);
    const rows = snapshot([ticket(10), ticket(33, { issue: null, repo: null })], flow);
    expect(rows.filter(x => x.current).map(x => x.id)).toEqual(["project", "queued"]);
    expect(rows.map(x => x.id)).toContain("ad_hoc");
    expect(rows).toHaveLength(5);
    expect(glanceState(rows.find(x => x.id === "finished")!)).toBe("done");
    expect(glanceState(rows.find(x => x.id === "later")!)).toBe("waiting");
  });

  it("counts one blocked group while showing its running work and its open dependency", () => {
    const flow = flowWith([{ ...base, progress: { ...progress, graphWaiting: ["acme/widgets#12"] } }], [
      node(10, base.id), node(12, base.id, { ticket: null, blockedBy: ["acme/widgets#1", "acme/widgets#90"] }),
      node(1, null, { state: "closed" }), node(90, null, { title: "Migrate storage" }),
    ]);
    const [row] = snapshot([ticket(10, { title: "Test writes", workers: [worker("w", { status: "running" })] })], flow);
    expect(glanceState(row!)).toBe("blocked");
    expect(workReason(row!)).toContain("Migrate storage");
    expect(workReason(row!)).toContain("Test writes");
    expect(workReason(row!)).not.toContain("Issue 1");
  });

  it("never treats an occupied slot or an old running rollup as current activity", () => {
    const [quiet] = snapshot([ticket(10, { activeSlots: 3, lastProgressAt: minsAgo(4800) })]);
    expect(glanceState(quiet!)).toBe("stalled");
    expect(workReason(quiet!)).toMatch(/80h.*unknown/i);
    const [checking] = snapshot([ticket(10, { readyWait: { pr: "#55", head: "a", since: null } })]);
    expect(glanceState(checking!)).toBe("waiting");
    expect(workReason(checking!)).toContain("Waiting for PR readiness");
    expect(workReason(checking!)).not.toContain("CI");
  });

  it("keeps the merge queue distinct from pending checks", () => {
    const [row] = snapshot([ticket(10, { pr: pr(55, { state: "queued", readiness: { checks: "passed" } }), lastProgressAt: minsAgo(600) })]);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toContain("In the merge queue");
    expect(workReason(row!)).not.toContain("CI");
    expect(row!.waits[0]?.label).toBe("Merge queue");
  });

  it.each([true, false])("keeps last-known CI for the readiness target separate from a queued PR (primary %s)", primary => {
    const checks = pr(55, { head: "abcdef1234567", readiness: { checks: "pending" } });
    const queued = pr(55, { url: "https://github.com/acme/tools/pull/55", state: "queued" });
    const build = worker("build", {
      status: "waiting", readyWait: { pr: "acme/widgets#55", head: "abcdef1", since: null },
      pr: primary ? checks : queued, otherPrs: [primary ? queued : checks],
    });
    const [row] = snapshot([ticket(10, { workers: [build] })]);
    expect(row!.waits[0]?.code).toBe("readiness");
    expect(workReason(row!)).toMatch(/build label.*acme\/widgets#55.*Waiting for PR readiness.*Last known.*CI pending.*acme\/tools#55.*In the merge queue/);
  });

  it.each(["open", "queued"])("keeps a same-commit %s observation separate from the reason for a new wait", state => {
    const build = worker("build", {
      status: "waiting", readyWait: { pr: "acme/widgets#55", head: "abcdef1", since: minsAgo(1) },
      pr: pr(55, { head: "abcdef1", state, readiness: { checks: "pending" } }),
    });
    const [row] = snapshot([ticket(10, { workers: [build] })]);
    expect(row!.waits[0]?.label).toBe("PR readiness");
    expect(workReason(row!)).toContain("Waiting for PR readiness · Last known");
    expect(workReason(row!)).toContain(state === "queued" ? "Queued for merge" : "CI pending");
    expect(workReason(row!)).not.toMatch(/In the merge queue|Waiting for CI/);
  });

  it.each(["7654321", null, ""])("keeps readiness generic when the checks head is %s", head => {
    const [row] = snapshot([ticket(10, {
      readyWait: { pr: "acme/widgets#55", head: "abcdef1", since: null },
      pr: pr(55, { head, readiness: { checks: "pending" } }),
    })]);
    expect(row!.waits[0]?.code).toBe("readiness");
    expect(workReason(row!)).toBe("widgets#10 · Waiting for PR readiness");
  });

  it("does not attribute a different PR's checks to a readiness wait", () => {
    const [row] = snapshot([ticket(10, {
      readyWait: { pr: "acme/widgets#55", head: "a", since: null },
      pr: pr(56, { readiness: { checks: "pending" } }),
    })]);
    expect(workReason(row!)).toMatch(/widgets#55.*Waiting for PR readiness.*widgets#56.*Checks pending/);
    expect(workReason(row!)).not.toContain("Waiting for CI");
  });

  it("shows each distinct snoozed request in wake order without making it due", () => {
    const flow = flowWith([{ ...base, ticketThreads: ["th-10", "th-11"] }], [node(10, base.id), node(11, base.id)]);
    const later = card({ id: "later", ticket: "th-10", label: "Export", readyWhen: "Release window", snoozedUntil: minsAgo(-45) });
    const first = card({ id: "first", ticket: "th-11", label: "Import", readyWhen: "Staging is ready", snoozedUntil: minsAgo(-15) });
    const [row] = snapshot([ticket(10), ticket(11)], flow, [later, first, { ...first }]);
    expect(glanceState(row!)).toBe("waiting");
    expect(row!.asks).toHaveLength(0);
    const reason = workReason(row!);
    expect(reason).toMatch(/Import · Staging is ready · Wakes in 15m.*Export · Release window · Wakes in 45m/);
    expect(reason.match(/Wakes/g)).toHaveLength(2);
  });

  it("keeps a snoozed blocker and its wake condition out of the reply queue", () => {
    const deferred = card({ kind: "blocker", ticket: "th-10", readyWhen: "Staging is back", snoozedUntil: minsAgo(-60) });
    const [row] = snapshot([ticket(10)], undefined, [deferred]);
    expect(row!.word).not.toBe("Blocked on you");
    expect(workReason(row!)).not.toContain("Waiting for your reply");
    expect(workReason(row!)).toMatch(/Staging is back.*Wakes/);
    const awake = { ...deferred, snoozedUntil: null };
    const [due] = snapshot([ticket(10)], undefined, [awake]);
    expect(due!.word).toBe("Blocked on you");
    const [pending] = snapshot([ticket(10)], undefined, [awake], NOW, new Set([cardKey(awake)]));
    expect(pending!.word).not.toBe("Blocked on you");
    expect(workReason(pending!)).toContain("Reply pending");
  });

  it("uses the live ticket after a failure or recovery even while the cached graph lags", () => {
    const [failed] = snapshot([ticket(10, { status: "failed" })]);
    expect(glanceState(failed!)).toBe("blocked");
    expect(workReason(failed!)).toMatch(/failed/i);
    const [resumed] = snapshot([ticket(10, { status: "running", title: "Check delivery", workers: [worker("w", { status: "running" })] })]);
    expect(glanceState(resumed!)).toBe("moving");
    expect(workReason(resumed!)).toContain("Check delivery");
    const [queued] = snapshot([ticket(10, { done: true })]);
    expect(queued!.current).toBe(true);
    expect(glanceState(queued!)).toBe("waiting");
    const [closed] = snapshot([ticket(10, { done: true })], flowWith([{ ...base, progress }], []));
    expect(closed!.current).toBe(false);
    expect(glanceState(closed!)).not.toBe("moving");
  });

  it.each(["idle", "waiting"])("explains checks even after a long %s wait", status => {
    const [row] = snapshot([ticket(10, { status, pr: pr(55, { readiness: { checks: "pending" } }), lastProgressAt: minsAgo(600) })]);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toMatch(/widgets#10.*Waiting for CI/);
  });

  it.each(["idle", "running", "worker"])("does not assert progress or a stall on a stale %s read", status => {
    const statusStale = { since: minsAgo(10), error: "read failed" };
    const stale = status === "worker" ? { workers: [worker("w", { status: "running", statusStale })] } : { status, statusStale };
    const [row] = snapshot([ticket(10, { lastProgressAt: minsAgo(600), ...stale })]);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toMatch(/stale|unconfirmed/i);
  });

  it("marks the last known CI wait on a stale worker", () => {
    const checks = worker("build", { status: "waiting", statusStale: { since: minsAgo(10), error: "read failed" }, pr: pr(55, { readiness: { checks: "pending" } }) });
    const [row] = snapshot([ticket(10, { workers: [checks] })]);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toMatch(/Status unconfirmed.*build label.*Last known.*Waiting for CI/);
  });

  it("names the stall and independent work in the same initiative", () => {
    const stall = card({ kind: "report", ticket: "th-10", watch: { cause: "busyStall", since: minsAgo(180) } });
    const stuck = ticket(10, { status: "running", busySince: minsAgo(180), upAt: minsAgo(400), title: "Old job" });
    const sibling = ticket(11, { status: "running", title: "Running checks" });
    const flow = flowWith([{ ...base, ticketThreads: ["th-10", "th-11"] }], [node(10, base.id), node(11, base.id)]);
    const [row] = snapshot([stuck, sibling], flow, [stall]);
    expect(glanceState(row!)).toBe("stalled");
    expect(workReason(row!)).toMatch(/Stalled 3h.*widgets#10.*Running checks/);
    expect(workReason(row!)).not.toContain("Old job");
  });

  it("names both confirmed stalls when the reports in one initiative are snoozed", () => {
    const flow = flowWith([{ ...base, ticketThreads: ["th-10", "th-11"] }], [node(10, base.id), node(11, base.id)]);
    const stuck = [480, 180].map((m, i) => ticket(10 + i, { status: "running", busySince: minsAgo(m), upAt: minsAgo(600) }));
    const reports = [480, 180].map((m, i) => card({
      id: "report-" + i, kind: "report", ticket: "th-" + (10 + i), label: "widgets#" + (10 + i), snoozedUntil: minsAgo(-30),
      watch: { cause: "busyStall", since: minsAgo(m) },
    }));
    const rows = snapshot(stuck, flow, reports);
    expect(rows.map(glanceState)).toEqual(["stalled"]);
    expect(workReason(rows[0]!)).toContain("Stalled 8h · widgets#10");
    expect(workReason(rows[0]!)).toContain("Stalled 3h · widgets#11");
  });

  it("explains queue blocks using the wait for the same issue", () => {
    const queued = rollup("queue", { ticketThreads: [], progress: { ...progress, waiting: 1, graphWaiting: ["acme/widgets#19"] } });
    const flow = flowWith([queued], [node(19, queued.id, { ticket: null, flowList: "blocked", ready: false })], {
      blocked: [blocked(20, { wait: wait("cycle") }), blocked(19, { wait: wait("openPr", [at.pr(53, { repo: "acme/gizmo" })]) })],
    });
    const [row] = snapshot([], flow);
    expect(workReason(row!)).toMatch(/widgets#19.*open PR.*gizmo#53/i);
  });

  it.each([false, true])("keeps the snooze condition and wake time with a stale read of %s", stale => {
    const statusStale = stale ? { since: minsAgo(10), error: "read failed" } : null;
    const [row] = snapshot([ticket(10, { statusStale })], undefined, [card({ ticket: "th-10", label: "Deploy logs", readyWhen: "Staging catches up", snoozedUntil: minsAgo(-60) })]);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toMatch(/Deploy logs.*Staging catches up.*wakes/i);
    if (stale) expect(workReason(row!)).toMatch(/Status unconfirmed/);
  });

  it("marks a last-known failure without masking a confirmed dependency", () => {
    const statusStale = { since: minsAgo(10), error: "read failed" };
    const tree = [ticket(10, { status: "failed", statusStale })];
    const [stale] = snapshot(tree);
    expect(glanceState(stale!)).toBe("waiting");
    expect(workReason(stale!)).toMatch(/last known.*failed/i);
    const flow = withDependency();
    const [blocked] = snapshot(tree, flow);
    expect(glanceState(blocked!)).toBe("blocked");
    expect(workReason(blocked!)).toMatch(/Migrate storage/);
  });

  it.each(["ci", "review", "running", "done"])("checks the actual waiting worker alongside CI (%s)", other => {
    const flow = flowWith([{ ...base, progress, ticketThreads: ["th-10", "th-11"] }], [node(10, base.id), node(11, base.id)]);
    const ci = { status: "waiting", pr: pr(55, { readiness: { checks: "pending" } }) };
    const state = other === "review" ? { status: "waiting", gate: "review" } : { status: other, done: other === "done" };
    const sibling = worker("other", other === "ci" ? ci : state);
    const first = ticket(10, { workers: [worker("checks", ci), sibling], lastProgressAt: minsAgo(5) });
    const [row] = snapshot([first, ticket(11, { lastProgressAt: minsAgo(480) })], flow);
    if (other === "running") expect(workReason(row!)).toMatch(/1 worker.*checks label.*Waiting for CI/);
    if (other === "review") expect(workReason(row!)).toMatch(/checks label.*Waiting for CI.*other label.*Waiting for review/);
    if (other === "ci" || other === "done") {
      expect(workReason(row!)).toMatch(/widgets#11.*No progress in 8h.*widgets#10.*Waiting for CI/);
    } else {
      expect(row!.sig?.kind).not.toBe("silent");
      expect(glanceState(row!)).not.toBe("stalled");
    }
  });

  it("retains CI evidence for multiple old waits", () => {
    const flow = flowWith([{ ...base, progress, ticketThreads: ["th-10", "th-11"] }], [node(10, base.id), node(11, base.id)]);
    const checks = { pr: pr(55, { readiness: { checks: "pending" } }), lastProgressAt: minsAgo(600) };
    const [row] = snapshot([ticket(10, checks), ticket(11, checks)], flow);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toMatch(/widgets#10.*Waiting for CI.*widgets#11.*Waiting for CI/);
  });

  it.each([["idle", 5, false], ["waiting", 5, false], ["idle", 600, false], ["waiting", 600, true]] as const)("names the silent ticket beside its %s sibling in CI for %im (snoozed %s)", (status, age, snoozed) => {
    const flow = flowWith([{ ...base, progress, ticketThreads: ["th-10", "th-11"] }], [node(10, base.id), node(11, base.id)]);
    const waiting = ticket(10, { status, pr: pr(55, { readiness: { checks: "pending" } }), lastProgressAt: minsAgo(age) });
    const cards = snoozed ? [card({ kind: "report", ticket: "th-10", snoozedUntil: minsAgo(-60) })] : [];
    const [mixed] = snapshot([waiting, ticket(11, { lastProgressAt: minsAgo(480) })], flow, cards);
    expect(glanceState(mixed!)).toBe("stalled");
    expect(workReason(mixed!)).toMatch(/widgets#11.*No progress in 8h.*widgets#10.*Waiting for CI/);
  });

  it.each(["failed", "running"])("keeps a watched parent's stall when its child is %s", status => {
    const stall = card({ kind: "report", ticket: "th-10", watch: { cause: "busyStall", since: minsAgo(180) } });
    const t = ticket(10, { status: "running", title: "Backup", busySince: minsAgo(180), upAt: minsAgo(400), workers: [worker("w", { status, humanTitle: "Validate backups" })] });
    const [row] = snapshot([t], undefined, [stall]);
    expect(glanceState(row!)).toBe(status === "failed" ? "blocked" : "stalled");
    expect(workReason(row!)).toContain("Stalled 3h");
    expect(workReason(row!)).not.toContain("Running · Backup");
    if (status === "failed") expect(workReason(row!)).toContain("Worker failed");
    else expect(workReason(row!)).toContain("Running · Validate backups");
  });

  it.each([false, true])("holds stall time at the last offline snapshot with a failed child of %s", failed => {
    const stall = card({ kind: "report", ticket: "th-10", watch: { cause: "busyStall", since: minsAgo(360) } });
    const t = ticket(10, { status: "running", busySince: minsAgo(360), upAt: minsAgo(400), workers: failed ? [worker("w", { status: "failed" })] : [] });
    const [row] = snapshot([t], undefined, [stall], Date.parse(minsAgo(180)));
    expect(workReason(row!)).toContain("Stalled 3h");
    expect(workReason(snapshot([t], undefined, [stall])[0]!)).toContain("Stalled 6h");
  });

  it("keeps an independent stall and a dependency in one blocked row", () => {
    const stall = card({ kind: "report", ticket: "th-10", watch: { cause: "busyStall", since: minsAgo(180) } });
    const flow = withDependency();
    const [row] = snapshot([ticket(10, { status: "running", busySince: minsAgo(180), upAt: minsAgo(400) })], flow, [stall]);
    expect(glanceState(row!)).toBe("blocked");
    expect(workReason(row!)).toContain("Migrate storage");
    expect(workReason(row!)).toContain("Stalled 3h");
  });

  it("uses the actual snooze instead of a ticketless offer's cached needs-you status", () => {
    const queued = rollup("queue", { ticketThreads: [], health: { state: "needs_you", reason: "Launch offer" }, progress: { ...progress, graphReady: ["acme/widgets#19"] } });
    const flow = flowWith([queued], [node(19, queued.id, { ticket: null, ready: true })]);
    const offer = card({ ticket: null, label: "widgets#19", flow: { repo: "acme/widgets", number: 19, label: "widgets#19", url: "https://github.com/acme/widgets/issues/19", title: "Ship logs", key: "acme/widgets#19" }, readyWhen: "Staging catches up", snoozedUntil: minsAgo(-60) });
    const [row] = snapshot([], flow, [offer]);
    expect(glanceState(row!)).toBe("waiting");
    expect(workReason(row!)).toMatch(/widgets#19.*Staging catches up.*Wakes/);
    const [awake] = snapshot([], flow, [{ ...offer, snoozedUntil: null }]);
    expect(glanceState(awake!)).toBe("needs");
  });

  it("shows a decision separately from work that can keep moving", () => {
    const [row] = snapshot([ticket(10, { workers: [worker("w", { status: "running" })] })], undefined, [card({ ticket: "th-10" })]);
    expect(glanceState(row!)).toBe("needs");
    expect(workReason(row!)).toMatch(/Needs you.*1 worker/);
    expect(row!.asks).toHaveLength(1);
  });
});
