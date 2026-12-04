import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { LayoutClient } from "../api/layouts";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { boardLayouts, boardState, card } from "../test/fixtures";
import { fakeEventSources } from "../test/fakeEventSource";
import type { PrefStorage, Prefs } from "../theme/prefs";
import { App } from "./App";
import { fakeApi, memoryStorage } from "./harness";
import { setShortcutsOn, SHORTCUTS_KEY } from "./shortcuts";

const DARK: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch" };

function renderApp(state: BoardApi["state"] = () => new Promise<never>(() => {}), opts: { prefs?: Prefs; storage?: PrefStorage | null } = {}) {
  const sources = fakeEventSources();
  const api = fakeApi({ state: vi.fn(state) });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  render(
    <BoardStoreProvider store={store}>
      <App initialPrefs={opts.prefs ?? DARK} storage={opts.storage ?? null} />
    </BoardStoreProvider>,
  );
  return { store, sources };
}

afterEach(() => setShortcutsOn(true));

describe("App shell", () => {
  it("shows a loading line until the first snapshot arrives", () => {
    renderApp();
    expect(screen.getAllByText("Loading the board.")).toHaveLength(4);
    expect(screen.getByText("Connecting")).toBeInTheDocument();
  });

  it("renders the all-clear strip from an empty snapshot", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(screen.getByText("All clear. Nothing is waiting on you.")).toBeInTheDocument();
    expect(screen.getByText("Live")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /execution slots used/ })).toHaveTextContent("1/4 active (3 free) · 1/2 open · 1 worker running");
  });

  it("renders waiting cards with their human headline", async () => {
    const { sources } = renderApp();
    await act(async () =>
      sources.last().emit("state", boardState({ cards: [card(), card({ id: "c2", kind: "blocker", text: "Sign in again" })] })),
    );
    expect(screen.getByRole("heading", { name: "Needs you" })).toBeInTheDocument();
    expect(screen.getByText("Merge PR #81 at d4db97c? Checks are green.")).toBeInTheDocument();
    expect(screen.getByText("Blocked")).toBeInTheDocument();
  });

  it("flags the board as stale while it is offline", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    await act(async () => sources.last().fail());
    expect(screen.getByText("Offline, reconnecting")).toBeInTheDocument();
    expect(screen.getByText("Stale")).toBeInTheDocument();
  });

  it("hides the last session's board once the session is refused", async () => {
    const { store, sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
    vi.mocked(store.layoutClient.list).mockRejectedValueOnce(new ApiError("auth", "Pair this device again.", 401));
    await act(async () => store.refreshLayouts());
    expect(screen.getByRole("alert")).toHaveTextContent("Pair this device again.");
    expect(screen.queryByText("Merge PR #81 at d4db97c? Checks are green.")).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: /execution slots used/ })).not.toBeInTheDocument();
  });

  it("switches theme, density and skin on the root element", async () => {
    const user = userEvent.setup();
    renderApp();
    const root = document.documentElement;
    await user.click(screen.getByRole("button", { name: "Theme: Dark. Switch to Light" }));
    expect(root.dataset.theme).toBe("light");
    expect(screen.getByRole("button", { name: "Theme: Light. Switch to System" })).toBeInTheDocument();
    const compact = screen.getByRole("button", { name: "Compact rows" });
    await user.click(compact);
    expect(root.dataset.density).toBe("compact");
    expect(compact).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Layout: Dispatch. Switch to Workspace" }));
    expect(root.dataset.layout).toBe("workspace");
    expect(screen.getByRole("button", { name: "Layout: Workspace. Switch to Dispatch" })).toBeInTheDocument();
  });

  it("toggles Edit Layout from the top bar and drops it at phone width", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    const edit = screen.getByRole("button", { name: "Edit layout" });
    await user.click(edit);
    expect(edit).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("toolbar", { name: "Edit layout" })).toBeInTheDocument();
    const width = window.innerWidth;
    try {
      window.innerWidth = 390;
      await act(async () => window.dispatchEvent(new Event("resize")));
      expect(screen.queryByRole("button", { name: "Edit layout" })).toBeNull();
      expect(screen.queryByRole("toolbar", { name: "Edit layout" })).toBeNull();
      expect(screen.getByRole("tablist", { name: "Board sections" })).toBeInTheDocument();
      window.innerWidth = width;
      await act(async () => window.dispatchEvent(new Event("resize")));
      expect(screen.getByRole("button", { name: "Edit layout" })).toHaveAttribute("aria-pressed", "false");
    } finally {
      window.innerWidth = width;
    }
  });

  it("switches theme and density from t and d only when a single key is free to act", async () => {
    const user = userEvent.setup();
    renderApp();
    const root = document.documentElement;
    await user.keyboard("t");
    expect(root.dataset.theme).toBe("light");
    await user.keyboard("d");
    expect(root.dataset.density).toBe("compact");
    await user.keyboard("{Control>}t{/Control}");
    expect(root.dataset.theme).toBe("light");
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
    await user.keyboard("t");
    expect(root.dataset.theme).toBe("light");
    field.remove();
    await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));
    await user.keyboard("d");
    expect(root.dataset.density).toBe("compact");
  });

  it("lists the shortcuts in a dialog that ? opens and Escape closes", async () => {
    const user = userEvent.setup();
    renderApp();
    await user.keyboard("?");
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    expect(dialog).toHaveAttribute("open");
    expect(within(dialog).getByRole("checkbox", { name: "Single-key shortcuts" })).toHaveFocus();
    for (const key of ["/", "j / k", "Enter, Space", "Esc", "[", "t", "d", "?"]) expect(within(dialog).getByText(key, { selector: "dt" })).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(dialog).not.toHaveAttribute("open");
  });

  it("turns single-key shortcuts off from the dialog and remembers it", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    renderApp(undefined, { storage });
    await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    const toggle = within(dialog).getByRole("checkbox", { name: "Single-key shortcuts" });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(storage.data.get(SHORTCUTS_KEY)).toBe("off");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    await user.keyboard("t?");
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(dialog).not.toHaveAttribute("open");
  });

  it("reads the shortcuts switch from storage", async () => {
    const user = userEvent.setup();
    renderApp(undefined, { storage: memoryStorage({ [SHORTCUTS_KEY]: "off" }) });
    await user.keyboard("t");
    expect(document.documentElement.dataset.theme).toBe("dark");
    await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));
    expect(screen.getByRole("checkbox", { name: "Single-key shortcuts" })).not.toBeChecked();
  });

  it("links to the full board for the views not on this page yet", () => {
    renderApp();
    expect(screen.getByRole("link", { name: "Full board" })).toHaveAttribute("href", "/");
  });

  it("marks the Workspace sidebar entry for the last pane it revealed", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp(undefined, { prefs: { ...DARK, skin: "workspace" } });
    await act(async () => sources.last().emit("state", boardState({ cards: [card(), card({ id: "c2" })] })));
    const nav = screen.getByRole("navigation", { name: "Workspace" });
    const overview = within(nav).getByRole("button", { name: "Overview" });
    expect(overview).toHaveAttribute("aria-current", "page");
    expect(within(nav).getByText("Inspan")).toBeInTheDocument();
    const needs = within(nav).getByRole("button", { name: "Needs you, 2 waiting" });
    await user.click(needs);
    expect(needs).toHaveAttribute("aria-current", "page");
    expect(overview).not.toHaveAttribute("aria-current");
    await user.click(screen.getByRole("button", { name: "Maximize Needs you" }));
    expect(document.querySelector('[data-pane="needs"]')).toHaveAttribute("data-maximized");
    await user.click(overview);
    expect(overview).toHaveAttribute("aria-current", "page");
    expect(needs).not.toHaveAttribute("aria-current");
    expect(document.querySelector('[data-pane="needs"]')).not.toHaveAttribute("data-maximized");
    expect(document.querySelector('[data-pane="prs"]')).toBeInTheDocument();
  });
});
