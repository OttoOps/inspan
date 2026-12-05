import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LayoutClient } from "../api/layouts";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { boardLayouts, boardState, card } from "../test/fixtures";
import { fakeEventSources } from "../test/fakeEventSource";
import { App } from "./App";
import { fakeApi } from "./harness";
import { setShortcutsOn } from "./shortcuts";
import { KEYS, ShortcutsDialog } from "./ShortcutsDialog";
import { VIEWS } from "./views";

afterEach(() => setShortcutsOn(true));

const keyOf = (dt: string) => KEYS.find(([k]) => k === dt);
const rowFor = (pred: (k: string) => boolean) => KEYS.find(([k]) => pred(k));

async function renderApp() {
  const sources = fakeEventSources();
  const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})) });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  render(
    <BoardStoreProvider store={store}>
      <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "workspace" }} storage={null} />
    </BoardStoreProvider>,
  );
  await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
}

const handled = (key: string) => !fireEvent.keyDown(document.activeElement ?? document.body, { key });

describe("Keyboard shortcuts dialog", () => {
  it("lists every row as a term and its meaning", () => {
    render(<ShortcutsDialog open onClose={() => {}} />);
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    const terms = within(dialog)
      .getAllByRole("term")
      .map((t) => t.textContent);
    expect(terms).toEqual(KEYS.map(([k]) => k));
    for (const [, what] of KEYS) expect(within(dialog).getByText(what, { selector: "dd" })).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent("full board");
  });

  it("names every view's digit and g key", () => {
    const digits = VIEWS.map((v) => v.digit);
    expect(digits).toEqual(digits.map((_, i) => String(i + 1)));
    expect(keyOf(`1 to ${VIEWS.length}`)?.[1]).toBe(VIEWS.map((v) => v.title).join(", "));
    const go = rowFor((k) => k.startsWith("g "));
    expect(go?.[0].split(", ")).toEqual(VIEWS.map((v) => `g ${v.go}`));
    expect(go?.[1]).toBe(`Go to ${VIEWS.map((v) => v.title).join(", ")}`);
  });

  it("leaves out the full board's keys this page does not handle", () => {
    const terms = KEYS.map(([k]) => k);
    for (const k of ["r", "1 to 9 on a card"]) expect(terms).not.toContain(k);
    expect(terms.join(" ")).not.toMatch(/g [tpisr]\b/);
  });
});

describe("the listed keys reach a handler", () => {
  const single = KEYS.flatMap(([k]) => (k === "j / k" ? ["j", "k"] : k.length === 1 ? [k] : []));

  it("covers the single keys", () => {
    expect(single).toEqual(["j", "k", "l", "a", "t", "d", "[", "/", "?"]);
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
