import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { InspectorDrawer } from "../inspector/InspectorDrawer";
import { ACTIVITY_PANE, DISPATCH_PANES, FINISHED_PANE, FLOW_PANE, GRAPH_PANE, NEW_ISSUES_PANE, RUNS_PANE } from "../panes";
import { useInspector, type InspectTarget } from "../panes/inspect";
import { ComponentPanel } from "../settings/ComponentPanel";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { CORPUS, leaks, MARKUP, shownCases, tagged } from "../test/corpus";
import { at, blocked, issue, ref, run, wait } from "../test/flow";
import { history, merge } from "../test/history";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card, exceptionCard, newIssue, pickedCache } from "../test/fixtures";
import { flowWith, minsAgo, mountPane, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { App } from "./App";
import { fakeApi, memoryStorage, renderWithStore } from "./harness";
import { notifyOptions } from "./notify";
import { UpdateButton } from "./ServicePops";

const text = (i: number) => tagged(MARKUP[i % MARKUP.length]!);
const mid = (i: number) => (/(?:\.\.\.|…)$/.test(MARKUP[i]!.source) ? "More words." : text(i));
const all = MARKUP.map((_, i) => i);
const names = MARKUP.map((c) => c.name).sort();

const UNSAFE = /script:|data:|file:/i;

const CARDS: Record<string, (i: number) => PlacedCard> = {
  "a gate": (i) => card({ text: text(i), options: [] }),
  "a gate with an action line": (i) => card({ text: `**ACTION NEEDED:** reply "merge" or "hold" ${mid(i)}, here: https://github.com/acme/widgets/pull/${i + 1}\n\n${mid(i)}\n- "merge": ${mid(i)}\n- "hold": ${text(i)}` }),
  "a blocker with an ask": (i) => card({ kind: "blocker", ask: `${mid(i)}?`, text: `**ACTION NEEDED:** ${mid(i)}?\n\n${text(i)}`, options: ["fix main first", "merge past it"] }),
  "a cause": (i) => card({ kind: "blocker", cause: text(i), text: "Main is red.", options: [] }),
  "a glance": (i) => card({ text: `${mid(i)}\n\nMore words follow here.`, glanceText: `**ACTION NEEDED:** ${text(i)}`, options: [] }),
  "a loose pull request": (i) => card({ kind: "loose_pr", ticket: null, text: text(i), options: [], loosePr: { cause: "failing" as never, repo: "acme/widgets", number: i + 1, head: "d4db97c", action: text(i), reason: text(i) } }),
  "an escalation": (i) => card({ kind: "report", text: text(i), options: [], escalation: { reason: "silent" as never, idleSince: minsAgo(90), nudges: 2, thread: `th-${i}`, recovered: false } }),
  "an exception": (i) => {
    const c = exceptionCard(`th-${i}`);
    const said = UNSAFE.test(text(i)) ? "Run the smoke test" : mid(i);
    return { ...c, exception: { ...c.exception!, scope: { kind: "process", action: said, target: said, reason: said } } };
  },
  "a snoozed gate": (i) => card({ text: text(i), snoozedUntil: minsAgo(-600), readyWhen: text(i) }),
  "an answered question": (i) => card({ text: text(i), options: [], asked: [{ id: `q${i}`, text: text(i), at: minsAgo(5), atLocal: "03:25", answer: { by: "widgets#1", text: text(i), at: minsAgo(4), atLocal: "03:26" } as never }] }),
  "a report": (i) => card({ kind: "report", text: text(i), options: [] }),
};

const numbered = (i: number) => `widgets#${i + 1}`;
const deck = (make: (i: number) => PlacedCard, label = numbered) => all.map((i) => ({ ...make(i), id: `c${i}`, token: `tok-${i}`, handle: `m${i}`, label: label(i), ticket: `th-${i + 1}` }));

function tree(done: boolean, part = all): JsonValue[] {
  return part.map((i) =>
    ticket(i + 1, {
      title: text(i),
      issueTitle: text(i),
      status: done ? "done" : (["running", "idle", "failed", "paused"] as const)[i % 4],
      done,
      last: { handle: `m${i}`, kind: "note", head: text(i), at: "03:20", iso: minsAgo(10) },
      latest: { handle: `m${i}`, kind: "note", head: text(i), at: "03:20", iso: minsAgo(10) },
      gate: i % 3 ? null : text(i),
      pr: pr(i + 1, { title: text(i) }),
      workers: [worker(`w-${i + 1}`, { title: text(i), humanTitle: text(i), status: "running", gate: i % 2 ? null : text(i), pr: pr(100 + i, { title: text(i) }) })],
    }),
  );
}

const reports = () => all.map((i) => newIssue(`n${i}`, "acme/widgets", 200 + i, { title: text(i), note: text(i), threadTitle: text(i), why: text(i) }));

function flow(): FlowView {
  const id = (i: number) => `acme/widgets#${i}`;
  return flowWith(
    [rollup("run-1", { name: text(0), health: { state: "stalled", reason: text(1) } })],
    [
      ...all.map((i) => node(300 + i, "run-1", { ticket: null, title: text(i), flowList: i % 2 ? "queue" : "blocked", ready: i % 2 === 1, blockedBy: i % 2 ? [] : [id(301)], warnings: [{ kind: "cycle", message: text(i) }], milestone: { title: text(i), dueOn: null } })),
    ],
    {
      queue: all.filter((i) => i % 2).map((i) => issue(300 + i, { title: text(i), wait: wait("queued") })),
      blocked: all.filter((i) => !(i % 2)).map((i) => blocked(300 + i, { title: text(i), blockers: [{ ...ref(301), title: text(i + 1) }], wait: wait("openPr", [at.pr(400 + i, { title: text(i) })]) })),
      skipped: all.slice(0, 8).map((i) => issue(500 + i, { title: text(i) })),
      runs: [
        run("run-1", "active", {
          members: all.map((i) => ({ status: "stalled", why: text(i), id: id(300 + i), repo: "acme/widgets", number: 300 + i, label: `widgets#${300 + i}`, url: `https://github.com/acme/widgets/issues/${300 + i}`, title: text(i) })),
        }),
      ],
    },
  );
}

const board = (over: Partial<BoardState> = {}): BoardState => boardState({ flow: true, tree: tree(false), ...over });
const parts = [0, 1, 2, 3].map((k) => all.filter((i) => i % 4 === k));

function clean(root: ParentNode = document.body) {
  expect(leaks(root)).toEqual([]);
}

function expandAll() {
  for (let round = 0; round < 3; round += 1)
    for (const b of document.querySelectorAll<HTMLElement>('button[aria-expanded="false"]:not([aria-haspopup]):not([data-corpus-opened])')) {
      b.dataset.corpusOpened = "";
      act(() => b.click());
    }
  for (const d of document.querySelectorAll("details")) d.open = true;
}

describe("Markdown corpus on mounted surfaces", { timeout: 30_000 }, () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
    localStorage.clear();
  });
  afterEach(() => vi.useRealTimers());

  const paneOf = (id: string) => [...DISPATCH_PANES, NEW_ISSUES_PANE, FLOW_PANE, GRAPH_PANE, RUNS_PANE, ACTIVITY_PANE, FINISHED_PANE].find((p) => p.id === id)!;
  const show = async (id: string, state: BoardState, view: FlowView = flow()) => {
    const Body = paneOf(id).Body;
    await mountPane(<Body />, state, { flow: view });
    clean();
    expandAll();
    clean();
    return [...shownCases(document.body)].sort();
  };

  it.each(Object.entries(CARDS))("Needs you with %s", async (_, make) => {
    const cards = deck(make);
    const causes = all.filter((i) => i % 2 && cards[i]!.cause).map((i) => ({ cause: cards[i]!.cause!, cards: [`c${i - 1}`, `c${i}`] }));
    const shown = await show("needs", board({ cards, causes, tree: [] }));
    const hidden = cards.flatMap((c, i) => ((c.exception && (UNSAFE.test(text(i)) || mid(i) !== text(i))) || (c.cause && !(i % 2)) || (c.glanceText && mid(i) !== text(i)) ? [MARKUP[i]!.name] : []));
    expect(shown).toEqual(names.filter((n) => !hidden.includes(n)));
  });

  it.each([
    ["an issue number and a title", (i: number) => `widgets#${i + 1}: ${text(i)}`],
    ["the request it was launched with", (i: number) => `widgets: ${text(i)}`],
  ])("Needs you with cards labelled by %s", async (_, label) => {
    const plainly = deck(() => card({ text: "Merge #80?", worker: { thread: "w-1", label: "widgets#1 PR 1/1", link: null, gate: "merge" } as never }), label);
    expect(await show("needs", board({ cards: plainly, tree: [] }))).toEqual(names);
  });

  it.each(["issues", "prs"].flatMap((id) => parts.map((part, k) => ({ id, part, k }))))("$id in progress with labels from the request, part $k", async ({ id, part }) => {
    const named = part.map((i) => ticket(i + 1, { label: `widgets: ${text(i)}`, issue: null, title: "Launch it", pr: pr(i + 1), workers: [worker(`w-${i + 1}`, { label: `widgets: ${mid(i)} PR 1/2`, pr: pr(100 + i) })] }));
    expect(await show(id, board({ tree: named }))).toEqual(part.map((i) => MARKUP[i]!.name).sort());
  });

  it("Initiatives", async () => {
    expect((await show("initiatives", board())).length).toBeGreaterThan(0);
  });

  it.each(["issues", "prs"].flatMap((id) => parts.map((part, k) => ({ id, part, k }))))("$id in progress, part $k", async ({ id, part }) => {
    expect(await show(id, board({ tree: tree(false, part) }))).toEqual(part.map((i) => MARKUP[i]!.name).sort());
  });

  it("Triage", async () => {
    expect(await show("newIssues", board({ newIssues: reports(), dismissedIssues: reports().slice(0, 9).map((r) => ({ ...r, id: `d${r.id}`, dismissed: true, dismissedAt: minsAgo(3) })) }))).toEqual(names);
  });

  it("Flow queue", async () => {
    expect(await show("flow", board({ tree: [] }))).toEqual(names);
  });

  it("Dependency graph", async () => {
    expect((await show("graph", board({ tree: [] }))).length).toBeGreaterThan(0);
  });

  it("Flow runs", async () => {
    expect(await show("runs", board({ tree: [] }))).toEqual(names);
  });

  it("Activity", async () => {
    const feed = all.map((i) => ({ handle: `m${i}`, iso: minsAgo(i + 1), at: "03:20", label: `widgets#${i + 1}`, kind: "note", head: text(i), ticket: `th-${i + 1}`, ticketLabel: `widgets#${i + 1}`, ticketTitle: text(i), repo: "acme/widgets" }));
    expect(await show("activity", board({ tree: [], feed, history: history(all.slice(0, 20).map((i) => merge(i + 1, i + 1, [], { pr: { ...merge(i + 1, 1).pr!, title: text(i) } }))) }))).toEqual(names);
  });

  it("Activity with labels from the request", async () => {
    const feed = all.map((i) => ({ handle: `m${i}`, iso: minsAgo(i + 1), at: "03:20", label: `widgets: ${text(i)}`, kind: "note", head: "Checks pass", ticket: `th-${i + 1}`, ticketLabel: `widgets: ${text(i)}`, repo: "acme/widgets" }));
    expect(await show("activity", board({ tree: [], feed }))).toEqual(names);
  });

  it("Finished", async () => {
    const asks = all.map((i) => ({ id: `a${i}`, question: text(i), answer: text(i), answerCut: mid(i) !== text(i), status: "answered", at: minsAgo(9), answeredAt: minsAgo(8) }));
    expect(await show("finished", board({ tree: tree(true), asks, settled: { tickets: tree(true).slice(0, 9), asks: [] } }))).toEqual(names);
  });

  const TARGETS: [string, (i: number) => InspectTarget][] = [
    ["a ticket", (i) => ({ kind: "ticket", key: `th-${i + 1}`, worker: null })],
    ["a card", (i) => ({ kind: "card", key: `c${i}` })],
    ["an issue", (i) => ({ kind: "issue", key: `acme/widgets#${300 + i}` })],
    ["a new issue", (i) => ({ kind: "new", key: `n${i}` })],
  ];

  it.each(TARGETS)("Inspector on %s", async (_, target) => {
    let go: (t: InspectTarget) => void = () => {};
    function Go() {
      const { inspect } = useInspector();
      go = (t) => inspect(t, null);
      return null;
    }
    await mountPane(
      <>
        <Go />
        <InspectorDrawer onGoToCard={() => {}} docked onLeave={() => {}} />
      </>,
      board({ cards: deck(CARDS["a gate with an action line"]!), newIssues: reports() }),
      { flow: flow() },
    );
    const seen = new Set<string>();
    const reasons = new Set<string>();
    for (const i of all) {
      await act(async () => go(target(i)));
      expect(document.querySelector(".insp"), CORPUS[i]?.name).not.toBeNull();
      clean();
      for (const n of shownCases(document.body)) seen.add(n);
      for (const a of document.querySelectorAll<HTMLAnchorElement>(".insp-dc-why a[href]")) reasons.add(a.href);
    }
    expect([...seen].sort()).toEqual(names);
    if (target(0).kind === "card") expect(reasons.size).toBeGreaterThan(3);
  });

  it("Full message", async () => {
    const Body = paneOf("needs").Body;
    const { user } = await mountPane(<Body />, board({ cards: [{ ...deck(CARDS["a gate"]!)[0]!, text: all.map(mid).join("\n\n") }], tree: [] }));
    await user.click(screen.getByRole("button", { name: "More for c0 widgets#1" }));
    await user.click(screen.getByRole("menuitem", { name: /full message/i }));
    const full = await screen.findByRole("dialog");
    clean();
    expect(shownCases(full).size).toBeGreaterThan(40);
  });

  it("Split plan and thread in a full message", async () => {
    const model = { state: "planned", model: "m-1", effort: null, instance: null, pool: null, source: "user", detail: null, fallback: null, warning: text(1) };
    const prs = all.map((i) => ({ n: i + 1, title: text(i), branch: `fix/${i}`, scope: text(i), acceptance: text(i), subIssue: null, dependsOn: [], profile: null, worker: { ...model, warning: text(i) }, reviewer: model, review: null, passes: [], publishing: [], differs: ["worker"] }));
    const plan = { id: "p1", ticket: "th-1", label: `widgets: ${text(1)}`, issue: null, at: minsAgo(5), atLocal: "03:25", prs, lead: model, worker: model, reviewer: model, settings: [], approval: [], warnings: all.map(text), launches: [] };
    const Body = paneOf("needs").Body;
    const { user } = await mountPane(<Body />, board({ cards: [{ ...deck(CARDS["a gate"]!)[0]!, plan }], tree: [] }));
    await user.click(screen.getByRole("button", { name: "More for c0 widgets#1" }));
    await user.click(screen.getByRole("menuitem", { name: /full message/i }));
    const section = await screen.findByRole("region", { name: "Split plan" });
    clean();
    expect([...shownCases(section)].sort()).toEqual(names);
    for (const i of all) expect([...section.querySelectorAll<HTMLAnchorElement>(`[data-pr="${i + 1}"] > strong a`)].map((a) => a.getAttribute("href")), MARKUP[i]!.name).toEqual(MARKUP[i]!.links);
  });

  it.each(all)("Component settings %i", async (i) => {
    const item = { installed: "1.0.0", running: null, required: null, latest: "1.1.0", checkedAt: null, action: "blocked", automatic: false, reason: text(i), error: text(i) };
    const view = { machine: "desk", user: "sam", checksEnabled: true, components: [{ ...item, id: "inspan" }, { ...item, id: "drawbar" }], routes: [], drawbar: { capable: true, busy: false, result: text(i) } };
    renderWithStore(<ComponentPanel choose={() => {}} />, { api: { components: vi.fn(async () => view) as unknown as BoardApi["components"] } });
    await waitFor(() => expect(shownCases(document.body)).toEqual(new Set([MARKUP[i]!.name])));
    clean();
  });

  it.each(all)("A failed update's next step %i", async (i) => {
    const view = { machine: "desk", user: "sam", checksEnabled: true, components: [{ id: "inspan", installed: "1.0.0", running: null, required: null, latest: "1.1.0", checkedAt: null, action: "blocked", automatic: false, reason: null, error: null }], routes: [], drawbar: null };
    const { emit } = renderWithStore(<><UpdateButton storage={memoryStorage()} session={memoryStorage()} /><ComponentPanel choose={() => {}} /></>, { api: { components: vi.fn(async () => view) as unknown as BoardApi["components"] } });
    await screen.findByRole("button", { name: /^Automatic updates/ });
    const progress = { id: "u1", stage: "failed", from: "1.0.0", to: "1.1.0", error: "Local is busy", note: null, nextStep: text(i), at: minsAgo(1), automatic: false, windowStart: minsAgo(2) };
    for (const now of [{ ...progress, stage: "downloading", nextStep: undefined }, progress])
      await emit({ service: { ...boardState().service, update: { current: "1.0.0", latest: "1.1.0", available: true, notes: null, command: "inspan update", progress: now } } as never });
    act(() => screen.getByRole("button", { name: "Update to 1.1.0 failed" }).click());
    const said = new Set([MARKUP[i]!.name]);
    expect(shownCases(screen.getByRole("group", { name: "inspan update" }))).toEqual(said);
    expect(shownCases(document.querySelector(".component-review")!)).toEqual(said);
    clean();
  });

  it.each(all)("Notification %i", (i) => {
    expect(notifyOptions(card({ text: text(i) })).body).toBe(`Case${CORPUS.indexOf(MARKUP[i]!)} ${MARKUP[i]!.plain}`);
  });

  async function app(hash: string, api: Partial<BoardApi> = {}, storage = memoryStorage()) {
    window.location.hash = hash;
    const sources = fakeEventSources();
    const layouts = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api: fakeApi({ flow: vi.fn(async () => flow()), ...api }), layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={storage} />
      </BoardStoreProvider>,
    );
    const few = all.filter((i) => i % 3 === 0);
    const cards = Object.values(CARDS).flatMap((make, k) => deck(make).filter((_, i) => i % 11 === k).map((c) => ({ ...c, id: `${c.id}-${k}` })));
    const feed = few.map((i) => ({ handle: `m${i}`, iso: minsAgo(i + 1), at: "03:20", label: `widgets#${i + 1}`, kind: "note", head: text(i), ticket: `th-${i + 1}`, ticketLabel: `widgets#${i + 1}`, ticketTitle: text(i), repo: "acme/widgets" }));
    const asks = few.map((i) => ({ id: `a${i}`, question: text(i), answer: text(i), answerCut: mid(i) !== text(i), status: "answered", at: minsAgo(9), answeredAt: minsAgo(8) }));
    const events = few.map((i) => merge(i + 1, i + 1, [], { pr: { ...merge(i + 1, 1).pr!, title: text(i) } }));
    const state = board({ cards, tree: tree(false, few), feed, asks, newIssues: reports().slice(0, 20), history: history(events) });
    await act(async () => sources.last().emit("state", state));
    return { state, emit: (over: Partial<BoardState>) => act(async () => sources.last().emit("state", { ...state, rev: 2, ...over })) };
  }

  it.each([
    ["Dispatch at a glance", "#dispatch", undefined],
    ["Dispatch stacked", "#dispatch", memoryStorage(pickedCache())],
    ["Triage", "#issues", undefined],
    ["Queue", "#queue", undefined],
    ["Activity", "#activity", undefined],
  ])("The whole board on %s", async (_, hash, storage) => {
    const { state, emit } = await app(hash, {}, storage);
    clean();
    expect(shownCases(document.body).size).toBeGreaterThan(2);
    await emit({ cards: state.cards.slice(0, 5), newIssues: state.newIssues.slice(0, 3), feed: [] });
    clean();
    window.location.hash = "";
  });

  it("Launch results, questions and answers", async () => {
    const results = all.map((i) =>
      i % 2
        ? { issue: `acme/widgets#${i}`, ok: false, error: text(i), resolution: "ref" }
        : { issue: `acme/widgets#${i}`, ok: false, resolution: "clarify", question: text(i), options: [{ issue: `acme/widgets#${i}`, project: "p-widgets", title: text(i) }] },
    );
    await app("#dispatch", { launch: vi.fn(async () => ({ results })) as unknown as BoardApi["launch"] });
    const user = userEvent.setup();
    await user.click(document.querySelector<HTMLElement>('.top [data-composer="launch"]')!);
    await user.type(screen.getByRole("textbox", { name: "Issues to launch, one per line" }), "acme/widgets#1");
    await user.click(document.getElementById("launch-btn")!);
    const drawer = screen.getByRole("dialog", { name: /Launch tickets/ });
    await waitFor(() => expect([...shownCases(drawer)].sort()).toEqual(names));
    clean();
    await user.click(document.querySelector<HTMLElement>('[role="tab"][data-tab="ask"], .top [data-composer="ask"]')!);
    expect(within(document.body).getByRole("list", { name: "Answers" })).toBeInTheDocument();
    expandAll();
    clean();
  });
});
