import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LayoutClient } from "../api/layouts";
import { QUERY_DELAY_MS } from "../filter/controller";
import { IDLE_MS } from "../panes/liveEdge";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore, type BoardStore } from "../store/store";
import { boardLayouts, boardState, card, pickedBuckets } from "../test/fixtures";
import { NOW, ticket } from "../test/tickets";
import { fakeEventSources } from "../test/fakeEventSource";
import { App } from "./App";
import { fakeApi } from "./harness";
import { setShortcutsOn } from "./shortcuts";
import { GROUPS, ShortcutsDialog } from "./ShortcutsDialog";
import { VIEWS } from "./views";

const stores: BoardStore[] = [];

afterEach(() => {
  cleanup();
  while (stores.length) stores.pop()!.stop();
  setShortcutsOn(true);
  window.history.replaceState(null, "", "/");
});

const KEYS = GROUPS.flatMap((g) => g.rows.map((r) => ({ ...r, goal: g.goal, where: g.where })));
const keyOf = (keys: string, goal?: string) => KEYS.find((r) => r.keys === keys && (!goal || r.goal === goal))?.does;

async function renderApp(state = boardState({ cards: [card()] })) {
  const sources = fakeEventSources();
  const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})) });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  stores.push(store);
  store.start();
  render(
    <BoardStoreProvider store={store}>
      <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "workspace", layout: "workspace", labels: false }} storage={null} />
    </BoardStoreProvider>,
  );
  await act(async () => sources.last().emit("state", state));
  if (state.cards.length) expect(document.querySelector("article.nc[data-card]")).not.toBeNull();
  return { emit: (next: typeof state) => act(async () => sources.last().emit("state", next)) };
}

const handled = (key: string) => !fireEvent.keyDown(document.activeElement ?? document.body, { key });

describe("Keyboard shortcuts dialog", () => {
  it("lists every row as a term and its meaning", () => {
    render(<ShortcutsDialog open onClose={() => {}} />);
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    const terms = within(dialog)
      .getAllByRole("term")
      .map((t) => t.textContent);
    expect(terms).toEqual(KEYS.map((r) => r.keys));
    expect(within(dialog).getAllByRole("definition").map((d) => d.textContent)).toEqual(KEYS.map((r) => r.does));
    expect(dialog).not.toHaveTextContent("full board");
  });

  it("names every view's digit and g key", () => {
    const digits = VIEWS.map((v) => v.digit);
    expect(digits).toEqual(digits.map((_, i) => String(i + 1)));
    expect(keyOf(`1 to ${VIEWS.length}`)).toBe(VIEWS.map((v) => v.title).join(", "));
    expect(keyOf(VIEWS.map((v) => `g ${v.go}`).join(", "))).toBe("The same views, by letter");
  });

  it("lists the full board's card, chord and list keys", () => {
    const terms = KEYS.map((r) => r.keys);
    for (const k of ["r", "1 to 9", "g t, g p", "g i, g s, g r", "Home, End"]) expect(terms).toContain(k);
    expect(keyOf("Esc", "Move, open, back out")).toContain("field to its list");
  });

  it("says Shift+F10 opens actions for a card, a row or a graph issue", () => {
    expect(keyOf("Shift+F10")).toBe("Actions for the focused card, row or graph issue");
  });
});

describe("Keyboard shortcuts dialog groups", () => {
  it("groups every key under what it is for", () => {
    render(<ShortcutsDialog open onClose={() => {}} />);
    const regions = screen.getAllByRole("region").map((r) => r.querySelector("h3")?.textContent?.trim());
    expect(regions).toEqual(GROUPS.map((g) => (g.where ? `${g.goal} ${g.where}` : g.goal)));
    expect(within(screen.getByRole("region", { name: "Answer a decision on a card" })).getAllByRole("term").map((t) => t.textContent)).toEqual(["1 to 9", "r"]);
  });

  it("crosses out the single keys, and only those, once they are off", async () => {
    const user = userEvent.setup();
    render(<ShortcutsDialog open onClose={() => {}} />);
    const off = () => [...document.querySelectorAll(".keys-row[data-off] dt")].map((t) => t.textContent);
    expect(off()).toEqual([]);
    await user.click(screen.getByRole("checkbox", { name: "Single-key shortcuts" }));
    expect(off()).toEqual(KEYS.filter((r) => r.single).map((r) => r.keys));
    expect(screen.getByText("Off: the crossed-out keys do nothing.")).toBeInTheDocument();
  });
});

describe("the listed keys reach a handler", () => {
  const single = KEYS.filter((r) => r.single && !/Triage|graph/.test(r.where ?? "")).flatMap(({ keys: k }) => (k === "j / k" ? ["j", "k"] : k.length === 1 ? [k] : []));

  it("covers the single keys", () => {
    expect(single).toEqual(["/", "f", "?", "r", "l", "a", "j", "k", "[", "t"]);
  });

  it("leaves d unhandled now that density lives in Settings", async () => {
    await renderApp();
    expect(handled("d")).toBe(false);
    expect(document.documentElement.hasAttribute("data-density")).toBe(false);
  });

  it.each(single)("%s", async (key) => {
    await renderApp();
    expect(handled(key)).toBe(true);
  });

  it.each(VIEWS.map((v) => [v.digit, v.id] as const))("%s opens its view", async (digit, id) => {
    await renderApp();
    if (id === "dispatch") handled("2");
    expect(handled(digit)).toBe(true);
    expect(document.querySelector(".app")).toHaveAttribute("data-view", id);
  });

  it.each(VIEWS.map((v) => [v.go, v.id] as const))("g %s opens its view", async (go, id) => {
    await renderApp();
    if (id === "dispatch") handled("2");
    handled("g");
    expect(handled(go)).toBe(true);
    expect(document.querySelector(".app")).toHaveAttribute("data-view", id);
  });
});

const three = () =>
  boardState({
    cards: [card(), card({ id: "c2", label: "widgets#13", ticket: "thread-2", token: "tok-2" }), card({ id: "c3", label: "widgets#14", ticket: "thread-3", token: "tok-3" })],
    tree: [ticket(12), ticket(13, { status: "working" })],
  });
const tile = (id: string) => document.querySelector<HTMLElement>(`article.nc[data-card="${id}"]`) as HTMLElement;
const paneOf = (el: Element | null) => el?.closest<HTMLElement>("[data-pane]")?.dataset.pane;
const view = () => document.querySelector(".app")?.getAttribute("data-view");

describe("the card, chord and list keys", () => {
  const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
  const nextFrame = () => wait(16);
  const drainFrames = async (count = 40) => {
    for (let i = 0; i < count; i++) await nextFrame();
  };
  const setupUser = () => userEvent.setup({ delay: null, advanceTimers: (ms) => vi.advanceTimersByTime(ms) });

  async function pushLastFocusedPastFour() {
    const cards = [1, 2, 3, 4].map((n) => card({ id: `c${n}`, label: `widgets#${20 + n}`, ticket: `thread-${n}`, token: `tok-${n}`, at: `2026-12-01T10:0${n}:00Z` }));
    const { emit } = await renderApp(boardState({ cards }));
    act(() => tile("c4").focus());
    act(() => (document.activeElement as HTMLElement).blur());
    await wait(0);
    const blocker = card({ id: "c9", kind: "blocker", label: "widgets#29", ticket: "thread-9", token: "tok-9", text: "CI is red", options: [] });
    await emit(boardState({ rev: 2, cards: [...cards, blocker] }));
    await wait(IDLE_MS);
    expect(tile("c4")).toBeNull();
    return { emit, cards, blocker };
  }

  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });

  afterEach(() => {
    cleanup();
    while (stores.length) stores.pop()!.stop();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("r opens the reply on the focused card, else the card focused last", async () => {
    const user = setupUser();
    await renderApp(three());
    act(() => tile("c2").focus());
    await user.keyboard("r");
    expect(within(tile("c2")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
    await user.keyboard("{Escape}");
    act(() => (document.activeElement as HTMLElement).blur());
    await user.keyboard("r");
    expect(within(tile("c2")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
  });

  it("r opens the reply on the card focused last after a new card pushes it past the first four", async () => {
    const user = setupUser();
    await pushLastFocusedPastFour();
    await user.keyboard("r");
    await nextFrame();
    expect(within(tile("c4")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
    expect(tile("c9").querySelector("textbox, input")).toBeNull();
  });

  it("r does not open the reply of a new card that reuses the last-focused card's id", async () => {
    const user = setupUser();
    const cards = [1, 2, 3, 4].map((n) => card({ id: `c${n}`, label: `widgets#${20 + n}`, ticket: `thread-${n}`, token: `tok-${n}`, at: `2026-12-01T10:0${n}:00Z` }));
    const { emit } = await renderApp(boardState({ cards }));
    act(() => tile("c4").focus());
    act(() => screen.getAllByRole("button").find((b) => !b.closest('[data-pane="needs"]'))!.focus());
    const blocker = card({ id: "c9", kind: "blocker", label: "widgets#29", ticket: "thread-9", token: "tok-9", text: "CI is red", options: [] });
    const reused = card({ id: "c4", label: "widgets#40", ticket: "thread-40", token: "tok-40", at: "2026-12-01T10:09:00Z" });
    await emit(boardState({ rev: 2, cards: [...cards.slice(0, 3), blocker, card({ id: "c5", label: "widgets#25", ticket: "thread-5", token: "tok-5", at: "2026-12-01T10:05:00Z" }), reused] }));
    await wait(IDLE_MS);
    expect(tile("c9")).not.toBeNull();
    expect(tile("c4")).toBeNull();
    await user.keyboard("r");
    expect(within(tile("c9")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
    expect(screen.getByRole("button", { name: "Show all 6" })).toBeInTheDocument();
  });

  it("r opens the first shown card's reply when the card focused last resolved past the first four under a hold", async () => {
    const user = setupUser();
    const { emit, cards, blocker } = await pushLastFocusedPastFour();
    fireEvent.pointerEnter(document.querySelector('[data-pane="needs"] .nc-list')!);
    await emit(boardState({ rev: 3, cards: [...cards.slice(0, 3), blocker] }));
    expect(screen.getByRole("button", { name: "Show all 5" })).toBeInTheDocument();
    await user.keyboard("r");
    expect(within(tile("c9")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
  });

  it("r gives up on a card past the first four that resolves before it renders once focus moves elsewhere", async () => {
    const { emit, cards, blocker } = await pushLastFocusedPastFour();
    fireEvent.keyDown(document.body, { key: "r" });
    fireEvent.pointerEnter(document.querySelector('[data-pane="needs"] .nc-list')!);
    await emit(boardState({ rev: 3, cards: [...cards.slice(0, 3), blocker] }));
    const search = screen.getByPlaceholderText("Search board (/)");
    act(() => search.focus());
    await drainFrames();
    expect(search).toHaveFocus();
    expect(within(document.querySelector<HTMLElement>('[data-pane="needs"]')!).queryByRole("textbox", { name: /Reply to/ })).toBeNull();
  });

  it("r on another card drops an earlier r still waiting for a card past the first four", async () => {
    const { emit, cards, blocker } = await pushLastFocusedPastFour();
    fireEvent.keyDown(document.body, { key: "r" });
    fireEvent.pointerEnter(document.querySelector('[data-pane="needs"] .nc-list')!);
    await emit(boardState({ rev: 3, cards: [...cards.slice(0, 3), blocker] }));
    act(() => tile("c2").focus());
    fireEvent.keyDown(tile("c2"), { key: "r" });
    expect(within(tile("c2")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
    act(() => tile("c2").focus());
    await drainFrames();
    expect(tile("c2")).toHaveFocus();
    expect(within(tile("c9")).queryByRole("textbox", { name: /Reply to/ })).toBeNull();
  });

  it("r opens the first shown card's reply when search hides the card focused last", async () => {
    const user = setupUser();
    await renderApp(three());
    act(() => tile("c1").focus());
    act(() => (document.activeElement as HTMLElement).blur());
    await user.click(screen.getByPlaceholderText("Search board (/)"));
    await user.keyboard("widgets#13");
    await wait(QUERY_DELAY_MS);
    expect(tile("c1")).toBeNull();
    act(() => (document.activeElement as HTMLElement).blur());
    await user.keyboard("r");
    expect(within(tile("c2")).getByRole("textbox", { name: /Reply to/ })).toHaveFocus();
  });

  it("1 to 9 on a card focus that answer and leave the view alone", async () => {
    const user = setupUser();
    await renderApp(three());
    act(() => tile("c1").focus());
    await user.keyboard("2");
    expect(document.activeElement).toBe(tile("c1").querySelector('[data-opt="2"]'));
    expect(document.activeElement).toHaveTextContent("hold");
    await user.keyboard("4");
    expect(document.activeElement).toBe(tile("c1").querySelector('[data-opt="2"]'));
    expect(view()).toBe("dispatch");
  });

  it("g t and g p go to Issues and PRs in progress", async () => {
    const user = setupUser();
    await renderApp(three());
    await user.keyboard("gt");
    await nextFrame();
    expect(paneOf(document.activeElement)).toBe("issues");
    await user.keyboard("gp");
    await nextFrame();
    expect(paneOf(document.activeElement)).toBe("prs");
    await user.keyboard("2");
    await user.keyboard("gt");
    await nextFrame();
    expect(paneOf(document.activeElement)).toBe("issues");
    expect(view()).toBe("dispatch");
  });

  it("g i, g s and g r group Issues in progress", async () => {
    const user = setupUser();
    await renderApp(three());
    const by = () => screen.getByRole("group", { name: "Group issues by" }).querySelector('[aria-pressed="true"]');
    await user.keyboard("gs");
    expect(by()).toHaveTextContent("State");
    expect(screen.getByText("Issues in progress grouped by state.")).toBeInTheDocument();
    await user.keyboard("gr");
    expect(by()).toHaveTextContent("Repo");
    await user.keyboard("gi");
    expect(by()).toHaveTextContent("Initiative");
  });

  it("arrows, Home and End move through a list, with single keys off too", async () => {
    const user = setupUser();
    await renderApp(three());
    setShortcutsOn(false);
    act(() => tile("c1").focus());
    await user.keyboard("{ArrowDown}");
    expect(tile("c2")).toHaveFocus();
    await user.keyboard("{End}");
    expect(tile("c3")).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(tile("c3")).toHaveFocus();
    await user.keyboard("{Home}");
    expect(tile("c1")).toHaveFocus();
    await user.keyboard("{ArrowUp}");
    expect(tile("c1")).toHaveFocus();
  });

  it("Esc goes from a field back to its list", async () => {
    const user = setupUser();
    await renderApp(three());
    act(() => tile("c2").focus());
    await user.keyboard("r");
    await user.keyboard("draft{Escape}");
    expect(tile("c2")).toHaveFocus();
    expect(within(tile("c2")).getByRole("textbox", { name: /Reply to/ })).toHaveValue("draft");
    act(() => within(tile("c3")).getAllByRole("button")[0]?.focus());
    await user.keyboard("{Escape}");
    expect(tile("c3")).toHaveFocus();
    act(() => screen.getByPlaceholderText("Search board (/)").focus());
    await user.keyboard("{Escape}");
    expect(tile("c1")).toHaveFocus();
  });
});
