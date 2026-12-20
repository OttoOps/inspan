import { act, cleanup, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { DispatchHistory } from "../api/generated/DispatchHistory";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { GlanceContext } from "../layout/context";
import { boardState, card } from "../test/fixtures";
import { at, history, merge, MIN, start, tix } from "../test/history";
import { flowWith, minsAgo, mountPane, node, NOW, rollup, ticket } from "../test/tickets";
import { Initiatives } from "./Initiatives";
import { IDLE_MS } from "./liveEdge";

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const row = (id: string) => document.querySelector<HTMLElement>(`tr[data-init="${id}"]`)!;
const mile = (id: string) => row(id).querySelector<HTMLElement>("td.ini-g-mile")!;
const cell = (id: string, cls: string) => row(id).querySelector<HTMLElement>(`td.${cls}`)!;
const head = () => within(screen.getByRole("region", { name: "Last hour" })).getAllByRole("button")[0]!;

const progress = (done: number, total: number) => ({ ...rollup("x").progress, done, total, ready: 0, graphReady: [], graphDone: Array.from({ length: done }, (_, i) => `acme/widgets#${i + 1}`) });
const FLOW = flowWith(
  [
    rollup("run-1", { name: "Sync engine", progress: progress(3, 9), ticketThreads: ["th-41", "th-42"], epicId: "acme/widgets#100" }),
    rollup("run-2", { name: "Search reindex", progress: progress(0, 4), ticketThreads: ["th-50", "th-51"], epicId: "acme/widgets#200" }),
  ],
  [node(41, "run-1"), node(42, "run-1"), node(50, "run-2"), node(51, "run-2")],
);
const thread = (n: number) => `https://t3.example/thread/th-${n}`;
const TREE = [
  ticket(41, { status: "running", link: thread(41) }),
  ticket(42, { status: "running", link: thread(42) }),
  ticket(50, { lastProgressAt: minsAgo(300), upAt: minsAgo(300) }),
  ticket(51, { lastProgressAt: minsAgo(300), upAt: minsAgo(300) }),
  ticket(43, { repo: "acme/gadgets", issue: "acme/gadgets#43", label: "gadgets#43" }),
];
const CARDS = [
  card({ id: "c1", ticket: "th-41", label: "widgets#41" }),
  card({ id: "c5", ticket: "th-51", label: "widgets#51", snoozedUntil: new Date(NOW + 3_600_000).toISOString() }),
];
const HOUR = history([start("th-42", 5), start("th-43", 8, { label: "gadgets#43", issue: "acme/gadgets#43" }), start("th-41", 12), merge(81, 20, [tix("th-50")])]);

const state = (h: DispatchHistory, rev = 1): BoardState => boardState({ rev, flow: true, tree: TREE, cards: CARDS, history: h });

async function mount(h: DispatchHistory = HOUR) {
  return mountPane(
    <FilterProvider storage={null}>
      <FilterBar />
      <GlanceContext.Provider value={true}>
        <Initiatives />
      </GlanceContext.Provider>
    </FilterProvider>,
    state(h),
    { flow: FLOW },
  );
}

function rowsWithout(cls: string) {
  return [...document.querySelectorAll<HTMLElement>("tr[data-init]")].map((r) => ({
    id: r.dataset.init,
    mark: r.dataset.mark,
    cells: [...r.querySelectorAll<HTMLElement>(`td:not(.${cls})`)].map((td) => [td.className, td.textContent, td.title]),
    bar: [...r.querySelectorAll<HTMLElement>(".ini-bar > span")].map((s) => [s.className, s.style.flexGrow]),
  }));
}

describe("milestones on Glance initiative rows", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("shows each initiative's milestone beside its ask, stall and wait, links it to its evidence, and leaves every other cell alone", async () => {
    await mount(history([]));
    const quiet = rowsWithout("ini-g-mile");
    expect([...document.querySelectorAll("td.ini-g-mile")].every((td) => td.textContent === "")).toBe(true);
    cleanup();

    await mount();
    expect(rowsWithout("ini-g-mile")).toEqual(quiet);
    expect(head()).toHaveTextContent("Last hour · 1 PR merged · 3 tickets started");

    expect(mile("run-1")).toHaveAttribute("data-kind", "start");
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
    expect(within(mile("run-1")).getByRole("link", { name: "Open the thread for widgets#42" })).toHaveAttribute("href", thread(42));
    expect(mile("run-1").title).toMatch(/^widgets#42 · Started .+ · 1 more change on this initiative in the last hour$/);
    expect(mile("run-1").querySelector("time")).toHaveAttribute("datetime", at(5));
    expect(cell("run-1", "ini-g-done")).toHaveTextContent("3/9 done");
    expect(within(cell("run-1", "ini-g-state")).getByRole("button", { name: "View the decision for widgets#41 in Needs you" })).toBeInTheDocument();

    expect(mile("run-2")).toHaveAttribute("data-kind", "merge");
    expect(mile("run-2").textContent).toMatch(/^Mergedwidgets#81\d\d:\d\d$/);
    expect(within(mile("run-2")).getByRole("link", { name: "PR acme/widgets#81 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    expect(mile("run-2").title).toMatch(/^PR acme\/widgets#81 for widgets#50 · Inspan saw it merged .+; merged .+ on GitHub$/);
    expect(cell("run-2", "ini-g-state")).toHaveTextContent(/Silent 5h/);
    expect(cell("run-2", "ini-g-state")).toHaveTextContent(/1 snoozed/);
    expect(cell("run-2", "ini-g-done")).toHaveTextContent("0/4 done");

    expect(mile("repo:acme/gadgets").textContent).toBe("");
  });

  it("never counts a start, a merge or running work toward done", async () => {
    await mount(history([]));
    const before = [cell("run-1", "ini-g-done").textContent, [...row("run-1").querySelectorAll<HTMLElement>(".ini-bar > span")].map((s) => [s.className, s.style.flexGrow])];
    cleanup();
    await mount(history([start("th-42", 5), start("th-41", 12), merge(82, 15, [tix("th-41"), tix("th-42")]), merge(83, 16, [tix("th-41")])]));
    const after = [cell("run-1", "ini-g-done").textContent, [...row("run-1").querySelectorAll<HTMLElement>(".ini-bar > span")].map((s) => [s.className, s.style.flexGrow])];
    expect(after).toEqual(before);
    expect(before[0]).toBe("3/9 done3 of 9 done");
    expect(mile("run-1").textContent).toMatch(/^Mergedwidgets#82\+3, 3 more changes on this initiative in the last hour,\d\d:\d\d$/);
  });

  it("takes the milestone only from what the filter keeps", async () => {
    const { user } = await mount();
    await user.type(screen.getByRole("searchbox", { name: "Search the board" }), "widgets#41");
    await wait(200);
    expect(document.querySelector('tr[data-init="run-2"]')).toBeNull();
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#41\d\d:\d\d$/);
    expect(head()).toHaveTextContent("Last hour · 1 ticket started");
  });

  it("hands each row to its next milestone as one leaves the hour, with no new snapshot", async () => {
    await mount();
    await wait(40 * MIN);
    await wait(1000);
    expect(mile("run-2").textContent).toBe("");
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\+1, at least 1 more change on this initiative in the last hour,\d\d:\d\d$/);
    await wait(8 * MIN);
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\d\d:\d\d$/);
    await wait(7 * MIN);
    await wait(0);
    expect(mile("run-1").textContent).toBe("");
    expect(cell("run-1", "ini-g-done")).toHaveTextContent("3/9 done");
  });

  it("keeps a newer milestone through a late older event and an older response", async () => {
    const { emit } = await mount();
    await emit(state(history([...HOUR.events, start("th-41", 30)], { asOf: at(-1) }), 2));
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
    await emit(state(history([...HOUR.events, merge(84, 50, [tix("th-41")])], { asOf: at(-2) }), 3));
    expect(mile("run-1").textContent).toMatch(/^Mergedwidgets#84\+2, 2 more changes on this initiative in the last hour,\d\d:\d\d$/);
    await emit(state(history([start("th-42", 5)], { asOf: at(3) }), 4));
    expect(mile("run-1").textContent).toMatch(/^Mergedwidgets#84\+2, 2 more changes on this initiative in the last hour,\d\d:\d\d$/);
  });

  it("holds a milestone and its focus while a live refresh changes it, counting the new event, then shows the new one", async () => {
    const { emit } = await mount();
    const link = within(mile("run-1")).getByRole("link", { name: "Open the thread for widgets#42" });
    link.focus();
    await wait(0);
    await emit(state(history([merge(90, 1, [tix("th-42")]), ...HOUR.events], { asOf: at(-1) }), 2));
    expect(document.activeElement).toBe(link);
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\+2, 2 more changes on this initiative in the last hour,\d\d:\d\d$/);
    expect(head()).toHaveTextContent("Last hour · 2 PRs merged · 3 tickets started");

    act(() => link.blur());
    await wait(0);
    await wait(IDLE_MS);
    expect(mile("run-1").textContent).toMatch(/^Mergedwidgets#90\+2, 2 more changes on this initiative in the last hour,\d\d:\d\d$/);
    expect(within(mile("run-1")).getByRole("link", { name: "PR acme/widgets#90 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
  });

  it("drops a held milestone once it leaves the hour or the read fails, brings it back when the read recovers, and keeps each row in place", async () => {
    const order = () => [...document.querySelectorAll<HTMLElement>("tr[data-init]")].map((r) => r.dataset.init);
    const hold = async () => {
      const link = within(mile("run-1")).getByRole("link", { name: "Open the thread for widgets#42" });
      link.focus();
      await wait(0);
      return link;
    };
    await mount();
    const was = order();
    const link = await hold();
    await wait(40 * MIN);
    await wait(1000);
    expect(document.activeElement).toBe(link);
    expect(mile("run-2").textContent).toBe("");
    expect(order()).toEqual(was);
    cleanup();

    const { emit } = await mount();
    await hold();
    await emit(state(history([], { status: "unavailable", error: "store read failed", asOf: at(-1) }), 2));
    expect(head()).toHaveTextContent(/Last hour · Unknown/);
    expect(mile("run-1").textContent).toBe("");
    expect(row("run-1").contains(document.activeElement)).toBe(true);
    expect(order()).toEqual(was);

    await emit(state(history(HOUR.events, { asOf: at(-2) }), 3));
    expect(head()).not.toHaveTextContent(/Unknown/);
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\+1, at least 1 more change on this initiative in the last hour,\d\d:\d\d$/);
    expect(row("run-1").contains(document.activeElement)).toBe(true);
    expect(order()).toEqual(was);
  });

  it("keeps a held row empty once a good read takes its milestone away, then shows the current pick when the rows move", async () => {
    const { emit } = await mount();
    const link = within(mile("run-1")).getByRole("link", { name: "Open the thread for widgets#42" });
    link.focus();
    await wait(0);
    await emit(state(history([merge(81, 20, [tix("th-50")])], { asOf: at(-1) }), 2));
    expect(mile("run-1").textContent).toBe("");
    await emit(state(history([merge(90, 0, [tix("th-42")]), start("th-42", 5), merge(81, 20, [tix("th-50")])], { asOf: at(-2) }), 3));
    expect(mile("run-1").textContent).toBe("");

    act(() => (document.activeElement as HTMLElement).blur());
    await wait(0);
    await wait(IDLE_MS);
    expect(mile("run-1").textContent).toMatch(/^Mergedwidgets#90\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
  });

  it("moves focus to the row's inspect button when a held milestone's link is replaced by another", async () => {
    await mount(history([start("th-42", 5), merge(95, 50, [tix("th-41")])], { staleAfter: at(-90) }));
    const link = within(mile("run-1")).getByRole("link", { name: "PR acme/widgets#95 on GitHub" });
    link.focus();
    await wait(0);
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    await wait(10 * MIN);
    await wait(1000);
    expect(within(mile("run-1")).getByRole("link", { name: "Open the thread for widgets#42" })).toBeInTheDocument();
    expect(link.isConnected).toBe(false);
    expect(document.activeElement).toBe(row("run-1").querySelector(".ini-go"));
    expect(focus).toHaveBeenCalledWith({ preventScroll: true });
    focus.mockRestore();
  });

  it("holds the milestone that replaced a held one, so a newer merge does not take its focus", async () => {
    const { emit } = await mount(history([start("th-42", 5), merge(95, 50, [tix("th-41")])], { staleAfter: at(-90) }));
    within(mile("run-1")).getByRole("link", { name: "PR acme/widgets#95 on GitHub" }).focus();
    await wait(0);
    await emit(state(history([start("th-42", 5)], { asOf: at(-1), staleAfter: at(-90) }), 2));
    const fallback = within(mile("run-1")).getByRole("link", { name: "Open the thread for widgets#42" });
    fallback.focus();
    await wait(0);
    await emit(state(history([merge(96, 0, [tix("th-41")]), start("th-42", 5)], { asOf: at(-2), staleAfter: at(-90) }), 3));
    expect(document.activeElement).toBe(fallback);
    expect(mile("run-1").textContent).toMatch(/^Startedwidgets#42\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
  });

  it("shows no milestones when the read fails, and keeps the rows usable", async () => {
    await mount(history([], { status: "unavailable", error: "store read failed" }));
    expect(head()).toHaveTextContent(/Last hour · Unknown/);
    expect([...document.querySelectorAll("td.ini-g-mile")].every((td) => td.textContent === "")).toBe(true);
    expect(cell("run-1", "ini-g-done")).toHaveTextContent("3/9 done");
  });
});
