import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { DispatchHistory } from "../api/generated/DispatchHistory";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { GlanceContext } from "../layout/context";
import { hmAt } from "../shell/time";
import { boardState } from "../test/fixtures";
import { at, history, merge, MIN, start, tix } from "../test/history";
import { mountPane, NOW, ticket } from "../test/tickets";
import { Initiatives } from "./Initiatives";

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const section = () => screen.getByRole("region", { name: "Last hour" });
const head = () => within(section()).getAllByRole("button")[0]!;
const rows = () => [...section().querySelectorAll<HTMLElement>("[data-move]")].map((el) => el.dataset.move);
const live = (rows: string[]) => rows.map((r) => r.replace(/^merge:github:/, "merge:"));

const TREE = [ticket(41, { link: "https://t3.example/thread/th-41" }), ticket(42, { link: "https://t3.example/thread/th-42" }), ticket(43, { repo: "acme/gadgets", issue: "acme/gadgets#43", label: "gadgets#43" })];
const HOUR = history([merge(7, 20, [tix("th-41")]), start("th-42", 15), start("th-43", 10, { label: "gadgets#43", issue: "acme/gadgets#43" })]);

function state(h: DispatchHistory | null, rev = 1): BoardState {
  const s = boardState({ rev, tree: TREE, history: h ?? undefined });
  return h ? s : ({ ...s, history: undefined } as unknown as BoardState);
}

async function mount(h: DispatchHistory | null = HOUR) {
  return mountPane(
    <FilterProvider storage={null}>
      <FilterBar />
      <GlanceContext.Provider value={true}>
        <Initiatives />
      </GlanceContext.Provider>
    </FilterProvider>,
    state(h),
  );
}

describe("the last hour in Glance", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("sums the hour on one line and opens it from the keyboard to each event's time, work item and evidence", async () => {
    const { user } = await mount();
    expect(head()).toHaveTextContent(/^▸Last hour · 1 PR merged · 2 tickets started · as of \d\d:\d\d$/);
    expect(head()).toHaveAttribute("aria-expanded", "false");
    expect(head().title).toMatch(/^Merges inspan saw and tickets that started since \d\d:\d\d\. Each time is when inspan saw the change, read at \d\d:\d\d\.$/);
    expect(section().querySelector("ol")).toBeNull();

    head().focus();
    await user.keyboard("{Enter}");
    expect(head()).toHaveAttribute("aria-expanded", "true");
    const list = within(section()).getByRole("list", { name: "Changes in the last hour" });
    expect(head()).toHaveAttribute("aria-controls", list.parentElement!.id);
    const items = within(list).getAllByRole("listitem");
    expect(items.map((li) => li.textContent?.replace(/^\d\d:\d\d/, ""))).toEqual(["Startedgadgets#43", "Startedwidgets#42", "Mergedacme/widgets#7 · widgets#41"]);
    expect(items[0]!.querySelector("time")).toHaveAttribute("datetime", at(10));
    expect(within(items[2]!).getByRole("link", { name: "PR acme/widgets#7 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/7");
    expect(items[2]!.querySelector("time")!.title).toMatch(/^Inspan saw it merged .+; merged .+ on GitHub$/);
    expect(within(items[1]!).getByRole("link", { name: "Open the thread for widgets#42" })).toHaveAttribute("href", "https://t3.example/thread/th-42");
    expect(within(items[0]!).getByRole("link", { name: "Issue gadgets#43" })).toHaveAttribute("href", "https://github.com/acme/gadgets/issues/43");

    await user.tab();
    expect(document.activeElement).toBe(within(items[0]!).getByRole("link"));
    head().focus();
    await user.keyboard(" ");
    expect(head()).toHaveAttribute("aria-expanded", "false");
    expect(section().querySelector("ol")).toBeNull();
  });

  it("drops each event as it passes the hour, on its own timer and with no new snapshot", async () => {
    await mount();
    fireEvent.click(head());
    expect(live(rows() as string[])).toEqual(["start:th-43", "start:th-42", "merge:acme/widgets#7"]);
    await wait(40 * MIN);
    expect(live(rows() as string[])).toEqual(["start:th-43", "start:th-42", "merge:acme/widgets#7"]);
    await wait(1000);
    expect(live(rows() as string[])).toEqual(["start:th-43", "start:th-42"]);
    expect(head()).toHaveTextContent("Last hour · 2 tickets started");
    await wait(10 * MIN);
    await wait(0);
    expect(head()).toHaveTextContent(/^▸Last hour · No recorded changes · partial · as of/);
    expect(section()).toHaveTextContent(/No merges or ticket starts recorded since \d\d:\d\d\./);
  });

  it("adds a late update in place by when inspan saw it", async () => {
    const { emit } = await mount();
    fireEvent.click(head());
    await emit(state(history([...HOUR.events, merge(9, 25), merge(5, 61)], { asOf: at(-1) }), 2));
    expect(live(rows() as string[])).toEqual(["start:th-43", "start:th-42", "merge:acme/widgets#7", "merge:acme/widgets#9"]);
    expect(head()).toHaveTextContent("Last hour · 2 PRs merged · 2 tickets started");
  });

  it("keeps the newer read when an older response arrives after it", async () => {
    const { emit } = await mount();
    await emit(state(history([start("th-42", 15)], { asOf: at(5) }), 2));
    expect(head()).toHaveTextContent("Last hour · 1 PR merged · 2 tickets started");
    await emit(state(history([start("th-42", 15)], { asOf: at(-1) }), 3));
    expect(head()).toHaveTextContent("Last hour · 1 ticket started");
  });

  it("counts only what the filter keeps, and says so when it keeps nothing", async () => {
    const { user } = await mount();
    const box = screen.getByRole("searchbox", { name: "Search the board" });
    await user.type(box, "gadgets");
    await wait(200);
    expect(head()).toHaveTextContent("Last hour · 1 ticket started");
    fireEvent.click(head());
    expect(live(rows() as string[])).toEqual(["start:th-43"]);
    expect(section()).toHaveTextContent("2 more hidden by the filter.");
    await user.clear(box);
    await user.type(box, "nothing-matches");
    await wait(200);
    expect(head()).toHaveTextContent("Last hour · No changes match the filter · 3 hidden");
    expect(rows()).toEqual([]);
  });

  it("reads Unknown for a failed read and keeps initiatives usable", async () => {
    await mount(history([], { status: "unavailable", error: "store read failed" }));
    expect(head()).toHaveTextContent(/^▸Last hour · Unknown · as of/);
    expect(section()).toHaveAttribute("data-state", "unknown");
    fireEvent.click(head());
    expect(section()).toHaveTextContent("Inspan could not read what moved in the last hour: store read failed. Decisions and initiatives are not affected.");
    expect(document.querySelector("table.ini-glance tr[data-init]")).toBeInTheDocument();
  });

  it("drops a held list once the read fails, so no event reads as gone when nothing is known", async () => {
    const { emit } = await mount();
    fireEvent.click(head());
    within(section()).getByRole("link", { name: "Open the thread for widgets#42" }).focus();
    await wait(0);
    await emit(state(history([], { status: "unavailable", error: "store read failed", asOf: at(-1) }), 2));
    expect(rows()).toEqual([]);
    expect(section()).toHaveTextContent("Inspan could not read what moved in the last hour: store read failed.");
  });

  it("reads Unknown with no history at all and No recorded changes for a verified empty hour", async () => {
    const { emit } = await mount(null);
    expect(head()).toHaveTextContent(/^▸Last hour · Unknown$/);
    await emit(state(history([]), 2));
    expect(head()).toHaveTextContent(/^▸Last hour · No recorded changes · as of/);
    expect(section()).not.toHaveAttribute("data-partial");
  });

  it("marks a partial hour and says what is missing", async () => {
    await mount(history([start("th-42", 15)], { recordedSince: at(20), gaps: [{ kind: "recording", since: at(20) }] }));
    expect(head()).toHaveTextContent(/^▸Last hour · 1 ticket started · partial · as of/);
    fireEvent.click(head());
    expect(section()).toHaveTextContent(/Recording started at \d\d:\d\d, so changes before then are not counted\./);
  });

  it("holds the open list and its focus while an event arrives, then shows it from N new", async () => {
    const { emit } = await mount();
    fireEvent.click(head());
    const link = within(section()).getByRole("link", { name: "Open the thread for widgets#42" });
    link.focus();
    await wait(0);
    await emit(state(history([start("th-44", 1), ...HOUR.events.filter((e) => e.id !== "start:th-43")], { asOf: at(-1) }), 2));
    expect(document.activeElement).toBe(link);
    expect(live(rows() as string[])).toEqual(["start:th-43", "start:th-42", "merge:acme/widgets#7"]);
    expect(section().querySelector('[data-move="start:th-43"]')).toHaveAttribute("data-gone");
    expect(section().querySelector('[data-move="start:th-43"]')).toHaveTextContent(/· no longer listed$/);
    expect(head()).toHaveTextContent("Last hour · 1 PR merged · 2 tickets started");
    await wait(40 * MIN);
    await wait(1000);
    await wait(0);
    expect(document.activeElement).toBe(link);
    expect(section().querySelector('[data-move="merge:github:acme/widgets#7"]')).toHaveTextContent(/· no longer in the last hour$/);
    const more = within(section()).getByRole("button", { name: "Show 1 new in Last hour" });
    fireEvent.click(more);
    expect(live(rows() as string[])).toEqual(["start:th-44", "start:th-42"]);
    expect(document.activeElement).toBe(section().querySelector('[data-move="start:th-44"] a'));
  });

  it("keeps a held start's link and focus when its ticket moves to another thread", async () => {
    const { emit } = await mount();
    fireEvent.click(head());
    const link = within(section()).getByRole("link", { name: "Open the thread for widgets#42" });
    link.focus();
    await wait(0);
    const moved = { ...start("th-45", 15, { label: "widgets#42", issue: "acme/widgets#42" }), id: "start:th-42" };
    const tree = [TREE[0]!, TREE[2]!, ticket(45, { link: "https://t3.example/thread/th-45" })];
    await emit(boardState({ rev: 2, tree, history: history([start("th-44", 1), moved, ...HOUR.events.filter((e) => e.kind === "merge")], { asOf: at(-1) }) }));
    expect(document.activeElement).toBe(link);
    expect(link).toHaveAttribute("href", "https://t3.example/thread/th-45");
    expect(within(section()).getByRole("button", { name: "Show 1 new in Last hour" })).toBeInTheDocument();
    await emit(boardState({ rev: 3, tree, history: history([start("th-44", 1), ...HOUR.events.filter((e) => e.kind === "merge")], { asOf: at(-2) }) }));
    expect(section().querySelector('[data-move="start:th-42"]')).toHaveAttribute("data-gone");
    expect(document.activeElement).toBe(link);
    expect(link).toHaveAttribute("href", "https://t3.example/thread/th-45");
  });

  it("opens a thread link in T3 and leaves an issue link to the browser", async () => {
    const service = { ...boardState().service, openLinks: "desktop" as const };
    const tree = [TREE[0]!, ticket(42, { link: "https://app.t3.codes/threads/p/th-42" }), TREE[2]!];
    const { api } = await mountPane(
      <FilterProvider storage={null}>
        <GlanceContext.Provider value={true}>
          <Initiatives />
        </GlanceContext.Provider>
      </FilterProvider>,
      boardState({ rev: 1, service, tree, history: HOUR }),
    );
    fireEvent.click(head());
    fireEvent.click(within(section()).getByRole("link", { name: "Open the thread for widgets#42" }));
    expect(api.openLink).toHaveBeenCalledWith("https://app.t3.codes/threads/p/th-42");
    fireEvent.click(within(section()).getByRole("link", { name: "Issue gadgets#43" }));
    expect(api.openLink).toHaveBeenCalledTimes(1);
  });

  it("keeps a held start's focus when its thread link falls back to its issue", async () => {
    const { emit } = await mount();
    fireEvent.click(head());
    const link = within(section()).getByRole("link", { name: "Open the thread for widgets#42" });
    link.focus();
    await wait(0);
    await emit(boardState({ rev: 2, tree: [TREE[0]!, TREE[2]!], history: history([start("th-44", 1), ...HOUR.events], { asOf: at(-1) }) }));
    expect(document.activeElement).toBe(link);
    expect(link).toHaveAttribute("href", "https://github.com/acme/widgets/issues/42");
    expect(link).toHaveAccessibleName("Issue widgets#42");
  });

  it("marks the hour partial while the board is offline, from when it went offline", async () => {
    const { sources } = await mount(history([]));
    expect(section()).not.toHaveAttribute("data-partial");
    for (let i = 0; i < 4; i++) {
      await wait(MIN / 2);
      await act(async () => sources.last().emit("ping", ""));
    }
    await act(async () => sources.last().fail());
    expect(head()).toHaveTextContent(/^▸Last hour · No recorded changes · partial · as of/);
    fireEvent.click(head());
    expect(section()).toHaveTextContent(`The board has been offline since ${hmAt(NOW + 2 * MIN)}; changes after ${hmAt(NOW)} are not shown.`);
  });
});
