import { act, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { FilterProvider } from "../filter/FilterProvider";
import { useNeedsTally } from "../filter/useNeedsYouCount";
import type { CardSend } from "../store/store";
import { boardState, card } from "../test/fixtures";
import { flowWith, minsAgo, mountPane, node, NOW, rollup, ticket } from "../test/tickets";
import { attentionOf, heldReplies, tallyOf, useAttention, visibleAttention, type Attention } from "./attention";
import { Initiatives, useInitiativesSummary } from "./Initiatives";
import { initRows, investigations, type InvContext } from "./initiatives";
import { IssuesInProgress } from "./IssuesInProgress";
import { FlowIndex } from "./needs";
import { NeedsYou, useNeedsYouSummary } from "./NeedsYou";
import { dispatchOf, healthCtx, healthOf, type TreeWorker } from "./tickets";

const HOUR = 3600_000;
const at = (t: number) => new Date(t).toISOString();
const RELEASE = "epic:acme/widgets#100";
const LEDGER = "repo:acme/ledger";

const tree = [
  ticket(100, { isEpicWatcher: true, lastProgressAt: minsAgo(20) }),
  ticket(12, { parentIssue: "acme/widgets#100", lastProgressAt: minsAgo(20) }),
  ticket(13, { parentIssue: "Acme/Widgets#100", lastProgressAt: minsAgo(20) }),
  ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", lastProgressAt: minsAgo(180) }),
];

const eu = card({
  id: "a1",
  token: "tok-a1",
  label: "widgets#12",
  ticket: "th-12",
  text: "Approve the EU rollout?",
  worker: { thread: "w-12", label: "widgets#12 PR 1/2", link: null, gate: "approval" },
  snoozedUntil: at(NOW + HOUR),
  readyWhen: "EU change window opens",
});
const us = card({ id: "a2", token: "tok-a2", label: "widgets#13", ticket: "th-13", text: "Approve the US rollout?", at: "2026-12-01T10:05:00Z", snoozedUntil: at(NOW + 3 * HOUR) });
const awake = (c: PlacedCard): PlacedCard => ({ ...c, snoozedUntil: null, readyWhen: null });
const urgent = card({ id: "b1", token: "tok-b1", kind: "blocker", label: "widgets#13", ticket: "th-13", text: "Prod deploy is red", options: [], at: "2026-12-01T10:20:00Z" });

const dispatch = (cards: readonly PlacedCard[], now: number, flow: FlowIndex = new FlowIndex(null), held?: ReadonlySet<string>) =>
  dispatchOf(tree, cards, flow, { stallThresholdMins: 120, now, held });
const group = (d: ReturnType<typeof dispatch>, id: string) => d.groups.find((g) => g.id === id)!;
const health = (d: ReturnType<typeof dispatch>, id: string, now: number, cards: readonly PlacedCard[] = d.attention.due) =>
  healthOf(group(d, id), { fx: new FlowIndex(null), cards, stallThresholdMins: 120, now }).state;
const invCtx = (d: ReturnType<typeof dispatch>, now: number, graph = new FlowIndex(null)): InvContext => ({
  fx: graph,
  cards: d.attention.due,
  stallThresholdMins: 120,
  now,
  graph,
  graphStale: false,
  graphGroups: false,
  t3Down: false,
});
const send = (c: PlacedCard, kind: CardSend["kind"], phase: CardSend["phase"]): CardSend => ({ key: cardKey(c), id: c.id, inst: "", kind, text: "merge", phase, ms: 5000, until: 0, error: null });

describe("the shared attention projection", () => {
  it("keeps two snoozes apart with their own target, reason and wake time, and wakes only the first at its deadline", () => {
    const before = attentionOf([eu, us], NOW);
    expect(before.due).toEqual([]);
    expect(before.waits.map((w) => [w.card.id, w.target, w.reason, w.wakes])).toEqual([
      ["a1", "widgets#12 PR 1/2", "EU change window opens", NOW + HOUR],
      ["a2", "widgets#13", null, NOW + 3 * HOUR],
    ]);
    expect(before.nextWake).toBe(NOW + HOUR);
    expect(attentionOf([eu, us], NOW + HOUR - 1).due).toEqual([]);
    const woke = attentionOf([eu, us], NOW + HOUR);
    expect(woke.due.map((c) => c.id)).toEqual(["a1"]);
    expect(woke.waits.map((w) => w.card.id)).toEqual(["a2"]);
    expect(woke.nextWake).toBe(NOW + 3 * HOUR);
    expect(woke.standing.get(cardKey(eu))).toBe("due");
    expect(woke.standing.get(cardKey(us))).toBe("snoozed");
  });

  it("drops a snooze resolved early, wakes one unsnoozed by hand, and lets a new urgent ask through on its own", () => {
    const resolved = attentionOf([eu], NOW);
    expect(resolved.waits.map((w) => w.card.id)).toEqual(["a1"]);
    expect(resolved.nextWake).toBe(NOW + HOUR);
    const unsnoozed = attentionOf([eu, awake(us)], NOW);
    expect(unsnoozed.due.map((c) => c.id)).toEqual(["a2"]);
    expect(unsnoozed.waits.map((w) => w.card.id)).toEqual(["a1"]);
    const asked = attentionOf([eu, us, urgent], NOW);
    expect(asked.due.map((c) => c.id)).toEqual(["b1"]);
    expect(asked.waits.map((w) => w.card.id)).toEqual(["a1", "a2"]);
  });

  it("counts a card listed twice once, by its stable identity", () => {
    const a = attentionOf([eu, us, { ...eu }], NOW);
    expect(a.open).toHaveLength(2);
    expect(a.waits).toHaveLength(2);
    const b = attentionOf([urgent, { ...urgent }], NOW);
    expect(b.due).toHaveLength(1);
    expect(tallyOf(b).due).toBe(1);
  });

  it("separates due, snoozed, pending and filtered counts", () => {
    const gate = card({ id: "g1", token: "tok-g1", ticket: "th-12" });
    const a = attentionOf([eu, us, urgent, gate], NOW, heldReplies([send(gate, "answer", "waiting")]));
    expect(tallyOf(a, () => true, { notices: 2, live: false })).toEqual({ due: 1, snoozed: 2, pending: 1, hidden: 0, notices: 2, nextWake: NOW + HOUR, live: false });
    expect(tallyOf(a, (c) => c.ticket === "th-12")).toEqual({ due: 0, snoozed: 1, pending: 1, hidden: 1, notices: 0, nextWake: NOW + HOUR, live: true });
  });

  it("gives every reader the same held set for the same sends", () => {
    const sends = [send(urgent, "answer", "waiting")];
    expect(heldReplies(sends)).toBe(heldReplies(sends));
  });

  it("hides only due asks under a filter, and keeps snoozed and pending presence", () => {
    const held = heldReplies([send(urgent, "answer", "waiting")]);
    const a = attentionOf([awake(eu), us, urgent], NOW, held);
    const v = visibleAttention(a, (c) => c.id !== "a1");
    expect(v.due).toEqual([]);
    expect(v.snoozed.map((c) => c.id)).toEqual(["a2"]);
    expect(v.pending.map((c) => c.id)).toEqual(["b1"]);
    expect(v.open).toBe(a.open);
    expect(v.awake.map((c) => c.id)).toEqual(["b1"]);
  });

  it("holds an answer or dismissal on its way, keeps a question or a refused reply due", () => {
    const gate = card({ id: "g1", token: "tok-g1" });
    const due = (sends: CardSend[]) => attentionOf([gate], NOW, heldReplies(sends)).due.length;
    expect(due([send(gate, "answer", "waiting")])).toBe(0);
    expect(due([send(gate, "answer", "sending")])).toBe(0);
    expect(due([send(gate, "answer", "sent")])).toBe(0);
    expect(due([send(gate, "dismiss", "waiting")])).toBe(0);
    expect(due([send(gate, "discuss", "waiting")])).toBe(1);
    expect(due([send(gate, "answer", "failed")])).toBe(1);
  });
});

describe("Dispatch on the shared projection", () => {
  it("keeps snoozed asks out of initiative health and ticket indicators, and lets a quiet effort with no ask merit investigation", () => {
    const d = dispatch([eu, us], NOW);
    expect(d.groups.map((g) => g.id).sort()).toEqual([RELEASE, LEDGER].sort());
    expect(group(d, RELEASE).rows.map((r) => [r.t.label, r.st, r.cards.length, r.snoozed.map((c) => c.id)])).toEqual([
      ["widgets#100", "idle", 0, []],
      ["widgets#12", "idle", 0, ["a1"]],
      ["widgets#13", "idle", 0, ["a2"]],
    ]);
    expect(health(d, RELEASE, NOW)).toBe("snoozed");
    expect(health(d, LEDGER, NOW)).toBe("stalled");
    const rows = initRows(d, { fx: new FlowIndex(null), cards: d.attention.due, stallThresholdMins: 120, now: NOW });
    const release = rows.find((r) => r.id === RELEASE)!;
    expect([release.mark, release.word, release.asks, release.attention.text]).toEqual(["idle", "Snoozed", [], "2 snoozed"]);
    const ledger = rows.find((r) => r.id === LEDGER)!;
    expect([ledger.word, ledger.silent, ledger.asks]).toEqual(["Stalled", 180, []]);
    expect(investigations(d, invCtx(d, NOW)).map((x) => [x.key, x.reason, x.mins, x.ask])).toEqual([["silent:repo:acme/ledger", "Silent", 180, null]]);
  });

  it("turns the woken approval into the one decision at its deadline, and never reports a snoozed ticket as silent", () => {
    const later = NOW + HOUR;
    const d = dispatch([eu, us], later);
    expect(d.attention.due.map((c) => c.id)).toEqual(["a1"]);
    expect(health(d, RELEASE, later)).toBe("needs_you");
    const release = initRows(d, { fx: new FlowIndex(null), cards: d.attention.due, stallThresholdMins: 120, now: later }).find((r) => r.id === RELEASE)!;
    expect(release.asks.map((x) => [x.card.id, x.target, x.nth])).toEqual([["a1", "widgets#12", 0]]);
    expect(release.attention.text).toBe("widgets#12 choice gate · 1 snoozed");
    const quietLater = dispatch([eu, us], NOW + 5 * HOUR);
    expect(investigations(quietLater, invCtx(quietLater, NOW + 5 * HOUR)).map((x) => x.key)).toEqual(["silent:repo:acme/ledger"]);
  });

  it("keeps an independent blocker in charge while both approvals stay snoozed", () => {
    const d = dispatch([eu, us, urgent], NOW);
    expect(health(d, RELEASE, NOW)).toBe("blocked_on_operator");
    const r13 = group(d, RELEASE).rows.find((r) => r.t.label === "widgets#13")!;
    expect([r13.st, r13.cards.map((c) => c.id), r13.snoozed.map((c) => c.id)]).toEqual(["blocked", ["b1"], ["a2"]]);
    const release = initRows(d, { fx: new FlowIndex(null), cards: d.attention.due, stallThresholdMins: 120, now: NOW }).find((r) => r.id === RELEASE)!;
    expect([release.mark, release.asks.map((x) => x.card.id), release.attention.text]).toEqual(["fail", ["b1"], "widgets#13 blocked · 2 snoozed"]);
  });

  it("groups children that name their parent two ways once, and counts a listed-twice card once", () => {
    const due = awake(eu);
    const d = dispatch([due, { ...due }], NOW);
    expect(d.groups.filter((g) => g.id === RELEASE)).toHaveLength(1);
    const release = initRows(d, { fx: new FlowIndex(null), cards: d.attention.due, stallThresholdMins: 120, now: NOW }).find((r) => r.id === RELEASE)!;
    expect(release.asks.map((x) => [x.card.id, x.nth])).toEqual([["a1", 0]]);
    expect(group(d, RELEASE).rows.find((r) => r.t.label === "widgets#12")!.cards).toHaveLength(1);
  });

  it("leaves a ticket whose reply is on its way out of Needs you counts", () => {
    const due = awake(eu);
    const d = dispatch([due], NOW, new FlowIndex(null), heldReplies([send(due, "answer", "waiting")]));
    expect(d.attention.pending.map((c) => c.id)).toEqual(["a1"]);
    expect(health(d, RELEASE, NOW)).not.toBe("needs_you");
  });

  it("keeps decision order, numbering on one ticket, and blocker impact", () => {
    const gate = awake(eu);
    const second = card({ id: "a3", token: "tok-a3", label: "widgets#12", ticket: "th-12", at: "2026-12-01T10:15:00Z" });
    const graph = new FlowIndex(flowWith([], [node(13, null, { unlocks: ["acme/widgets#20"] }), node(20, null, { ticket: null })], { enabled: false }));
    const d = dispatch([gate, second, urgent, us], NOW, graph);
    const release = initRows(d, { fx: graph, cards: d.attention.due, stallThresholdMins: 120, now: NOW }).find((r) => r.id === RELEASE)!;
    expect(release.asks.map((x) => [x.card.id, x.target, x.nth])).toEqual([
      ["b1", "widgets#13", 0],
      ["a1", "widgets#12", 1],
      ["a3", "widgets#12", 2],
    ]);
    const inv = investigations(d, invCtx(d, NOW, graph));
    expect(inv.map((x) => [x.key, x.ask, x.impact])).toEqual([
      ["blocker:th-13", "b1", "Holds 1 issue"],
      ["silent:repo:acme/ledger", null, ""],
    ]);
  });
});

describe("investigation evidence beside snoozes and held replies", () => {
  it("keeps a snoozed escalation as investigation evidence while it asks for nothing", () => {
    const esc = card({ id: "e13", token: "tok-e13", kind: "escalate", label: "widgets#13", ticket: "th-13", text: "widgets#13 sat idle", snoozedUntil: at(NOW + HOUR), escalation: { reason: "idle", idleSince: minsAgo(400), nudges: 2, thread: null, recovered: false } });
    const d = dispatch([esc], NOW);
    expect(d.attention.due).toEqual([]);
    expect(investigations(d, invCtx(d, NOW)).map((x) => [x.key, x.ask])).toContainEqual(["escalated:th-13", "e13"]);
  });

  it("never calls a ticket silent while its old card waits out a reply's undo", () => {
    const report = card({ id: "r40", token: "tok-r40", kind: "report", label: "ledger#40", ticket: "th-40", at: minsAgo(200) });
    const d = dispatch([report], NOW, new FlowIndex(null), heldReplies([send(report, "dismiss", "waiting")]));
    expect(group(d, LEDGER).rows[0]!.pending.map((c) => c.id)).toEqual(["r40"]);
    expect(investigations(d, invCtx(d, NOW)).map((x) => x.key)).not.toContain("silent:repo:acme/ledger");
  });

  it("judges a quiet sibling on its own when the other ticket waits on its snoozed ask", () => {
    const quiet = [ticket(100, { isEpicWatcher: true, lastProgressAt: minsAgo(20) }), ticket(12, { parentIssue: "acme/widgets#100", status: "waiting", lastProgressAt: minsAgo(20) }), ticket(13, { parentIssue: "acme/widgets#100", lastProgressAt: minsAgo(300) })];
    const d = dispatchOf(quiet, [eu], new FlowIndex(null), { stallThresholdMins: 120, now: NOW });
    expect(investigations(d, invCtx(d, NOW)).map((x) => [x.key, x.work])).toEqual([[`silent:${RELEASE}`, "widgets#13"]]);
  });

  it("never calls an effort stalled while its only old ticket has a reply on its way", () => {
    const old = [ticket(100, { isEpicWatcher: true, lastProgressAt: minsAgo(300) }), ticket(12, { parentIssue: "acme/widgets#100", lastProgressAt: minsAgo(300) })];
    const ask = card({ id: "r1", token: "tok-r1", label: "widgets#12", ticket: "th-12", text: "Merge it?" });
    const fx = new FlowIndex(null);
    const d = dispatchOf(old, [ask], fx, { stallThresholdMins: 120, now: NOW, held: heldReplies([send(ask, "answer", "waiting")]) });
    expect(healthOf(group(d, RELEASE), healthCtx(d, fx, 120, NOW)).state).toBe("idle");
    expect(initRows(d, healthCtx(d, fx, 120, NOW)).find((x) => x.id === RELEASE)?.aside.text).not.toMatch(/Silent/);
  });

  it("counts a waiting worker with no card of its own as live beside a sibling worker's snoozed ask", () => {
    const two = (workers: TreeWorker[]) => [
      ticket(100, { isEpicWatcher: true, lastProgressAt: minsAgo(300) }),
      ticket(12, { parentIssue: "acme/widgets#100", lastProgressAt: minsAgo(300), workers }),
    ];
    const fx = new FlowIndex(null);
    const state = (workers: TreeWorker[]) => {
      const d = dispatchOf(two(workers), [eu], fx, { stallThresholdMins: 120, now: NOW });
      return healthOf(group(d, RELEASE), healthCtx(d, fx, 120, NOW)).state;
    };
    expect(state([{ thread: "w-12", label: "widgets#12 PR 1/2", status: "waiting" }])).toBe("snoozed");
    expect(state([{ thread: "w-12", label: "widgets#12 PR 1/2", status: "waiting" }, { thread: "w-12b", label: "widgets#12 PR 2/2", status: "waiting" }])).toBe("advancing");
  });

  it("keeps a worker's own card explaining its wait when a filter hides that card", () => {
    const tix = [
      ticket(100, { isEpicWatcher: true, lastProgressAt: minsAgo(300) }),
      ticket(12, { parentIssue: "acme/widgets#100", lastProgressAt: minsAgo(300), workers: [{ thread: "w-12", label: "widgets#12 PR 1/2", status: "waiting" }, { thread: "w-12b", label: "widgets#12 PR 2/2", status: "waiting" }] }),
    ];
    const gate = card({ id: "d1", token: "tok-d1", kind: "gate", label: "widgets#12", ticket: "th-12", text: "Merge PR 2/2?", worker: { thread: "w-12b", label: "widgets#12 PR 2/2", link: null, gate: "approval" } });
    const fx = new FlowIndex(null);
    const a = attentionOf([eu, gate], NOW);
    const d = dispatchOf(tix, [eu, gate], fx, { stallThresholdMins: 120, now: NOW, attention: visibleAttention(a, (c) => c.id !== "d1") });
    expect(healthOf(group(d, RELEASE), healthCtx(d, fx, 120, NOW)).state).toBe("snoozed");
  });

  it("reads an initiative whose only launch offer is snoozed as Snoozed, not Needs you", () => {
    const offer = card({ id: "c9", ticket: null, label: null, text: "Launch widgets#14?", options: ["launch"], snoozedUntil: at(NOW + HOUR), flow: { repo: "acme/widgets", number: 14, label: "widgets#14", url: "", title: "", key: "acme/widgets#14" } });
    const fx = new FlowIndex(flowWith([rollup("run-1")], [node(12, "run-1", { ticket: { thread: "th-12", link: null, status: "idle" } }), node(14, "run-1", { ticket: null })]));
    const d = dispatchOf([ticket(12)], [offer], fx, { stallThresholdMins: 120, now: NOW });
    expect(healthOf(group(d, "run-1"), healthCtx(d, fx, 120, NOW)).state).toBe("snoozed");
    expect(initRows(d, healthCtx(d, fx, 120, NOW)).find((x) => x.id === "run-1")?.aside.text).toContain("1 snoozed");
    const edge = (from: number) => ({ toInitiativeId: "run-1", fromIssue: `acme/widgets#${from}`, toIssue: "acme/widgets#12" });
    const held = new FlowIndex(flowWith([rollup("run-1"), rollup("run-0", { crossGroupEdgesOut: [edge(5), edge(6)] })], [node(12, "run-1", { ticket: { thread: "th-12", link: null, status: "idle" } }), node(14, "run-1", { ticket: null })]));
    const dh = dispatchOf([ticket(12)], [offer], held, { stallThresholdMins: 120, now: NOW });
    expect(initRows(dh, healthCtx(dh, held, 120, NOW)).find((x) => x.id === "run-1")?.aside.text).toMatch(/^1 snoozed · /);
    expect(healthOf(group(d, "run-1"), healthCtx(dispatchOf([ticket(12)], [offer], fx, { stallThresholdMins: 120, now: NOW + HOUR }), fx, 120, NOW + HOUR)).state).toBe("needs_you");
  });
});

function Probe() {
  const t = useNeedsTally();
  const n = useNeedsYouSummary();
  const i = useInitiativesSummary();
  return (
    <>
      <output aria-label="tally">{t ? `due ${t.due} · snoozed ${t.snoozed} · pending ${t.pending} · hidden ${t.hidden} · live ${t.live}` : "-"}</output>
      <output aria-label="needs">{`${n.count} ${n.text}`}</output>
      <output aria-label="initiatives">{`${i.count} ${i.text}`.trim()}</output>
    </>
  );
}

const releaseWord = () => document.querySelector<HTMLElement>(`tr[data-init="${RELEASE}"]`)?.querySelectorAll("td")[1]?.textContent;
const out = (name: string) => screen.getByRole("status", { name }).textContent;
const pill = (n: string) => document.querySelector<HTMLElement>(`.ix-row[data-key="th-${n}"] .mark.spill .mark-w`)?.textContent ?? null;

describe("Dispatch panes on one clock", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const mount = () =>
    mountPane(
      <FilterProvider>
        <Probe />
        <NeedsYou />
        <Initiatives />
        <IssuesInProgress />
      </FilterProvider>,
      boardState({ tree, cards: [eu, us], stallThresholdMins: 120 }),
    );

  it("wakes the first approval in Needs you, initiative health and the counts at its deadline, with no board event", async () => {
    await mount();
    expect(out("tally")).toBe("due 0 · snoozed 2 · pending 0 · hidden 0 · live true");
    expect(out("needs")).toBe("0 All clear");
    expect(releaseWord()).toBe("Snoozed");
    expect(out("initiatives")).toBe("2 1 stalled");
    expect(pill("12")).toBe("Snoozed");
    await act(async () => void (await vi.advanceTimersByTimeAsync(HOUR - 1000)));
    expect(out("tally")).toMatch(/^due 0 · snoozed 2 · pending 0 · hidden 0 · /);
    await act(async () => void (await vi.advanceTimersByTimeAsync(1000)));
    expect(out("tally")).toMatch(/^due 1 · snoozed 1 · pending 0 · hidden 0 · /);
    expect(out("needs")).toBe("1 Waiting");
    expect(releaseWord()).toBe("Needs you");
    expect(out("initiatives")).toBe("2 1 needs you · 1 stalled");
    expect(pill("13")).toBe("Snoozed");
  });

  it("hands every consumer the same projection from one wake timer", async () => {
    const seen: (Attention | undefined)[] = [];
    function Grab() {
      seen.push(useAttention());
      return null;
    }
    await mountPane(
      <>
        <Grab />
        <Grab />
      </>,
      boardState({ tree, cards: [eu, us] }),
    );
    const last = seen.slice(-2);
    expect(last[0]).toBeDefined();
    expect(last[0]).toBe(last[1]);
    await act(async () => void (await vi.advanceTimersByTimeAsync(HOUR)));
    const woke = seen.slice(-2);
    expect(woke[0]).toBe(woke[1]);
    expect(woke[0]!.due.map((c) => c.id)).toEqual(["a1"]);
  });

  it("still wakes it on time while the board is offline, and says the facts are not live", async () => {
    const { sources } = await mount();
    await act(async () => {
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(out("tally")).toBe("due 0 · snoozed 2 · pending 0 · hidden 0 · live false");
    await act(async () => void (await vi.advanceTimersByTimeAsync(HOUR)));
    expect(out("tally")).toBe("due 1 · snoozed 1 · pending 0 · hidden 0 · live false");
    expect(releaseWord()).toBe("Needs you");
  });
});
