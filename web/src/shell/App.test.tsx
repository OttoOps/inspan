import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { LayoutClient } from "../api/layouts";
import type { ThemeClient } from "../api/themes";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardLayouts, boardState, card, flowView, newIssue, pickedBuckets, pickedCache } from "../test/fixtures";
import { ticket } from "../test/tickets";
import { stubShowModal } from "../test/dialog";
import { fakeEventSources } from "../test/fakeEventSource";
import { loadPrefs, PREF_KEYS, type PrefStorage, type Prefs } from "../theme/prefs";
import { App } from "./App";
import { fakeApi, memoryStorage } from "./harness";
import { setShortcutsOn, SHORTCUTS_KEY } from "./shortcuts";

type User = ReturnType<typeof userEvent.setup>;

async function menuItem(user: User, name: string): Promise<HTMLElement> {
  await user.click(screen.getByRole("button", { name: "Menu" }));
  const menu = screen.getByRole("menu", { name: "Menu" });
  return within(menu).queryByRole("menuitemcheckbox", { name }) ?? within(menu).getByRole("menuitem", { name });
}

async function fromMenu(user: User, name: string): Promise<void> {
  await user.click(await menuItem(user, name));
}

const DARK: Prefs = { theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false };

function renderApp(state: BoardApi["state"] = () => new Promise<never>(() => {}), opts: { prefs?: Prefs; storage?: PrefStorage | null; api?: Partial<BoardApi>; themes?: ThemeClient } = {}) {
  const sources = fakeEventSources();
  const api = fakeApi({ state: vi.fn(state), ...opts.api });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  render(
    <BoardStoreProvider store={store}>
      <App initialPrefs={opts.prefs ?? DARK} storage={opts.storage ?? null} themes={opts.themes} />
    </BoardStoreProvider>,
  );
  return { store, sources };
}

async function frames(n: number) {
  for (let i = 0; i < n; i++) await act(async () => new Promise<void>((r) => requestAnimationFrame(() => r())));
}

afterEach(() => setShortcutsOn(true));

describe("App shell", () => {
  it("shows a loading line until the first snapshot arrives", () => {
    renderApp(undefined, { storage: memoryStorage(pickedCache()) });
    expect(screen.getAllByText("Loading the board.")).toHaveLength(4);
    expect(screen.getByText("Connecting")).toBeInTheDocument();
  });

  it("renders the all-clear strip from an empty snapshot", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(1)] })));
    expect(screen.getByText("No decisions due.")).toBeInTheDocument();
    expect(screen.getByText("Live")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Capacity:/ })).toHaveTextContent("1 worker running · 1 issue in progress · room for 1");
  });

  it("renders waiting cards with their human headline", async () => {
    const { sources } = renderApp();
    await act(async () =>
      sources.last().emit("state", boardState({ cards: [card(), card({ id: "c2", kind: "blocker", text: "Sign in again" })] })),
    );
    expect(screen.getByRole("heading", { name: "Needs you" })).toBeInTheDocument();
    expect(screen.getByText("Merge PR #81 at d4db97c? Checks are green.")).toBeInTheDocument();
    expect(screen.getByText("Blocker")).toBeInTheDocument();
  });

  it("flags the board as stale while it is offline", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(document.querySelector(".app")).not.toHaveAttribute("data-offline");
    await act(async () => sources.last().fail());
    expect(screen.getByText("Offline, reconnecting")).toBeInTheDocument();
    expect(screen.getByText("Stale")).toBeInTheDocument();
    expect(document.querySelector(".app")).toHaveAttribute("data-offline");
  });

  it("hides the last session's board once the session is refused", async () => {
    const { store, sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
    vi.mocked(store.layoutClient.list).mockRejectedValueOnce(
      new ApiError("auth", "pairing session required", 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } }),
    );
    await act(async () => store.refreshLayouts());
    expect(screen.getByRole("heading", { level: 1, name: "Session expired or revoked" })).toHaveFocus();
    expect(screen.getByRole("alert")).toHaveTextContent("Session expired or revoked. This browser's remote session is no longer valid. Pair this device again to continue.");
    expect(screen.getByRole("link", { name: "Open pairing page" })).toHaveAttribute("href", "/pair");
    expect(screen.getByText("pairing session required")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Settings" })).not.toBeInTheDocument();
    expect(screen.queryByText("Merge PR #81 at d4db97c? Checks are green.")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Capacity:/ })).not.toBeInTheDocument();
  });

  it("switches the theme from the top bar, which has no density or layout button", async () => {
    const user = userEvent.setup();
    renderApp();
    const root = document.documentElement;
    await fromMenu(user, "Theme: Dark. Switch to System");
    await fromMenu(user, "Theme: System. Switch to Light");
    expect(root.dataset.theme).toBe("light");
    expect(await menuItem(user, "Theme: Light. Switch to Dark")).toHaveAttribute("aria-keyshortcuts", "t");
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "Menu" })).toHaveFocus();
    expect(screen.queryByRole("button", { name: "Compact rows" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Layout:/ })).not.toBeInTheDocument();
  });

  it("sets density and layout for this browser from Settings", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    const { sources } = renderApp(undefined, { storage });
    await act(async () => sources.last().emit("state", boardState()));
    const root = document.documentElement;
    await fromMenu(user, "Settings");
    await user.click(await screen.findByRole("tab", { name: "This browser" }));
    const compact = await screen.findByRole("switch", { name: "Compact rows" });
    expect(compact).not.toBeChecked();
    await user.click(compact);
    expect(root.dataset.density).toBe("compact");
    expect(storage.data.get(PREF_KEYS.density)).toBe("compact");
    const layout = screen.getByRole("combobox", { name: "Layout" });
    expect(layout).toHaveValue("");
    expect(within(layout).getByRole("option", { name: "Board default (Dispatch)" })).toBeInTheDocument();
    await user.selectOptions(layout, "workspace");
    expect(root.dataset.layout).toBe("workspace");
    expect(storage.data.get(PREF_KEYS.skin)).toBe("workspace");
    await user.selectOptions(layout, "");
    expect(root.dataset.layout).toBe("dispatch");
    expect(storage.data.has(PREF_KEYS.skin)).toBe(false);
  });

  it("follows density and layout changes made in another tab", async () => {
    const storage = memoryStorage();
    const { sources } = renderApp(undefined, { storage });
    await act(async () => sources.last().emit("state", boardState()));
    const root = document.documentElement;
    storage.data.set(PREF_KEYS.skin, "workspace");
    storage.data.set(PREF_KEYS.density, "compact");
    act(() => void window.dispatchEvent(new StorageEvent("storage", { key: PREF_KEYS.skin })));
    act(() => void window.dispatchEvent(new StorageEvent("storage", { key: PREF_KEYS.density })));
    expect(root.dataset.layout).toBe("workspace");
    expect(root.dataset.density).toBe("compact");
    storage.data.delete(PREF_KEYS.skin);
    act(() => void window.dispatchEvent(new StorageEvent("storage", { key: PREF_KEYS.skin })));
    expect(root.dataset.layout).toBe("dispatch");
    act(() => void window.dispatchEvent(new StorageEvent("storage", { key: "toString" })));
    expect(root.dataset.layout).toBe("dispatch");
    expect(root.dataset.density).toBe("compact");
    const user = userEvent.setup();
    await fromMenu(user, "Settings");
    await user.click(await screen.findByRole("tab", { name: "This browser" }));
    expect(await screen.findByRole("combobox", { name: "Layout" })).toHaveValue("");
  });

  it("keeps an unsaved choice when another tab changes a different pref", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    const write = storage.setItem;
    storage.setItem = (k, v) => {
      if (k === PREF_KEYS.density) throw new Error("quota");
      write(k, v);
    };
    const { sources } = renderApp(undefined, { storage });
    await act(async () => sources.last().emit("state", boardState()));
    const root = document.documentElement;
    await fromMenu(user, "Settings");
    await user.click(await screen.findByRole("tab", { name: "This browser" }));
    await user.click(await screen.findByRole("switch", { name: "Compact rows" }));
    expect(root.dataset.density).toBe("compact");
    expect(storage.data.has(PREF_KEYS.density)).toBe(false);
    storage.data.set(PREF_KEYS.skin, "workspace");
    act(() => void window.dispatchEvent(new StorageEvent("storage", { key: PREF_KEYS.skin })));
    expect(root.dataset.layout).toBe("workspace");
    expect(root.dataset.density).toBe("compact");
  });

  it("shows a stored layout as this browser's pick and clears it back to the board default", async () => {
    const user = userEvent.setup();
    document.head.insertAdjacentHTML("beforeend", '<meta name="inspan-layout" content="workspace">');
    try {
      const storage = memoryStorage({ [PREF_KEYS.skin]: "dispatch" });
      const { sources } = renderApp(undefined, { storage, prefs: loadPrefs(storage, "workspace") });
      await act(async () => sources.last().emit("state", boardState()));
      const root = document.documentElement;
      expect(root.dataset.layout).toBe("dispatch");
      await fromMenu(user, "Settings");
      await user.click(await screen.findByRole("tab", { name: "This browser" }));
      const layout = await screen.findByRole("combobox", { name: "Layout" });
      expect(layout).toHaveValue("dispatch");
      expect(within(layout).getByRole("option", { name: "Board default (Workspace)" })).toBeInTheDocument();
      await user.selectOptions(layout, "");
      expect(root.dataset.layout).toBe("workspace");
      expect(storage.data.has(PREF_KEYS.skin)).toBe(false);
    } finally {
      document.head.querySelector('meta[name="inspan-layout"]')?.remove();
    }
  });

  it("shows text labels on icon buttons from the top bar and keeps the choice", async () => {
    const user = userEvent.setup();
    const data: Record<string, string> = {};
    const storage: PrefStorage = { getItem: (k) => data[k] ?? null, setItem: (k, v) => void (data[k] = v), removeItem: (k) => void delete data[k] };
    renderApp(undefined, { storage });
    const root = document.documentElement;
    const labels = await menuItem(user, "Show text labels");
    expect(labels).toHaveAttribute("aria-checked", "false");
    expect(root.hasAttribute("data-labels")).toBe(false);
    await user.click(labels);
    expect(await menuItem(user, "Show text labels")).toHaveAttribute("aria-checked", "true");
    await user.keyboard("{Escape}");
    expect(root.dataset.labels).toBe("on");
    expect(data[PREF_KEYS.labels]).toBe("on");
    expect(loadPrefs(storage).labels).toBe(true);
    await fromMenu(user, "Show text labels");
    expect(root.hasAttribute("data-labels")).toBe(false);
    expect(data[PREF_KEYS.labels]).toBe("off");
  });

  it("keeps all four views, live counts and the last Dispatch section in reach on phones", async () => {
    const width = window.innerWidth;
    const unstub = stubShowModal();
    const user = userEvent.setup();
    try {
      window.innerWidth = 390;
      const { sources } = renderApp();
      await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
      const views = within(screen.getByRole("tablist", { name: "Board views" }));
      await user.click(views.getByRole("tab", { name: /^Dispatch/ }));
      await user.click(screen.getByRole("tab", { name: /^PRs in progress/ }));
      await user.click(views.getByRole("tab", { name: /^Triage/ }));
      await user.click(views.getByRole("tab", { name: /^Queue/ }));
      const queue = document.querySelector<HTMLElement>(".stack")!;
      Object.defineProperty(queue, "clientHeight", { value: 400 });
      fireEvent.scroll(queue, { target: { scrollTop: 172 } });
      await user.click(views.getByRole("tab", { name: /^Activity/ }));
      expect(screen.getByRole("group", { name: "Whole board" })).toHaveTextContent("1 due");
      expect(screen.getByRole("group", { name: "Whole board" })).toHaveTextContent(/1 worker running$/);
      await act(async () => sources.last().emit("state", boardState({ cards: [card(), card({ id: "w-broke", kind: "blocker" })] })));
      expect(screen.getByRole("group", { name: "Whole board" })).toHaveTextContent(/^1 blocker1 decision/);
      const broken = [ticket(12, { status: "failed" }), ticket(13)];
      await act(async () => sources.last().emit("state", boardState({ tree: broken, cards: [card({ ticket: "th-13" })] })));
      expect(screen.getByRole("group", { name: "Whole board" })).toHaveTextContent(/^1 due1 initiative blocked/);
      await act(async () => sources.last().emit("state", boardState({ tree: broken, cards: [card({ ticket: "th-12", kind: "blocker" })] })));
      expect(screen.getByRole("group", { name: "Whole board" })).toHaveTextContent(/^1 blocker\d* ?worker/);
      const alone = ticket(12, { status: "failed", repo: null, project: null, issue: null });
      await act(async () => sources.last().emit("state", boardState({ tree: [alone, ticket(13)], cards: [card({ ticket: "th-13" })] })));
      expect(screen.getByRole("group", { name: "Whole board" })).toHaveTextContent(/^1 due\d* ?worker/);
      await user.click(views.getByRole("tab", { name: /^Queue/ }));
      await waitFor(() => expect(document.querySelector(".stack")?.scrollTop).toBe(172));
      await user.click(views.getByRole("tab", { name: /^Dispatch/ }));
      expect(document.querySelector(".phone-pane:not([hidden])")).toHaveAttribute("data-pane", "prs");
      await user.keyboard("/");
      const search = screen.getByRole("searchbox", { name: "Search the board" });
      expect(search).toHaveFocus();
      await user.type(search, "something{Enter}");
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(screen.getByRole("button", { name: /Search and filters, 1 on/ })).toBeVisible();
    } finally {
      unstub();
      window.innerWidth = width;
    }
  });

  it("toggles Edit Layout from the top bar and drops it at phone width", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    await fromMenu(user, "Edit layout");
    expect(screen.getByRole("toolbar", { name: "Edit layout" })).toBeInTheDocument();
    expect(await menuItem(user, "Edit layout")).toHaveAttribute("aria-checked", "true");
    await user.keyboard("{Escape}");
    const width = window.innerWidth;
    try {
      window.innerWidth = 390;
      await act(async () => window.dispatchEvent(new Event("resize")));
      await user.click(screen.getByRole("button", { name: "Menu" }));
      expect(screen.queryByRole("menuitemcheckbox", { name: "Edit layout" })).toBeNull();
      expect(screen.getByRole("menuitemcheckbox", { name: "Show text labels" })).toBeInTheDocument();
      await user.keyboard("{Escape}");
      expect(screen.queryByRole("toolbar", { name: "Edit layout" })).toBeNull();
      expect(screen.getByRole("tab", { name: /Dispatch, Needs you/ })).toHaveAttribute("aria-haspopup", "dialog");
      window.innerWidth = width;
      await act(async () => window.dispatchEvent(new Event("resize")));
      expect(await menuItem(user, "Edit layout")).toHaveAttribute("aria-checked", "false");
    } finally {
      window.innerWidth = width;
    }
  });

  it("switches the theme from t only when a single key is free to act, and d leaves the density alone", async () => {
    const user = userEvent.setup();
    renderApp();
    const root = document.documentElement;
    await user.keyboard("tt");
    expect(root.dataset.theme).toBe("light");
    await user.keyboard("d");
    expect(root.hasAttribute("data-density")).toBe(false);
    await user.keyboard("{Control>}t{/Control}");
    expect(root.dataset.theme).toBe("light");
    const field = document.createElement("input");
    document.body.append(field);
    field.focus();
    await user.keyboard("t");
    expect(root.dataset.theme).toBe("light");
    field.remove();
    await fromMenu(user, "Keyboard shortcuts");
    await user.keyboard("t");
    expect(root.dataset.theme).toBe("light");
  });

  it("opens the theme picker from Shift+T while t keeps cycling the mode, and Escape returns to its button", async () => {
    const user = userEvent.setup();
    const themes: ThemeClient = {
      list: vi.fn(async () => ({ version: 1, defaultTheme: "dispatch", maxThemes: 50, builtins: [], themes: [], pick: null, active: { light: null, dark: null }, rev: null, discarded: [] })),
      save: vi.fn(),
      remove: vi.fn(),
      pick: vi.fn(),
      describe: vi.fn(),
    };
    renderApp(undefined, { themes });
    await user.keyboard("{Shift>}T{/Shift}");
    const dialog = screen.getByRole("dialog", { name: "Themes" });
    expect(within(dialog).getByRole("combobox", { name: "Search themes" })).toHaveFocus();
    expect(themes.list).toHaveBeenCalledTimes(1);
    await user.keyboard("t");
    expect(document.documentElement.dataset.theme).toBe("dark");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Themes" })).toBeNull();
    expect(screen.getByRole("button", { name: "Menu" })).toHaveFocus();
    await user.keyboard("t");
    expect(await menuItem(user, "Theme: System. Switch to Light")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await user.keyboard("t");
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("opens the theme picker from Shift+D with focus in Describe a change, whatever Caps Lock does, and Shift+T still opens it on the search box", async () => {
    const user = userEvent.setup();
    const themes: ThemeClient = {
      list: vi.fn(async () => ({ version: 1, defaultTheme: "dispatch", maxThemes: 50, builtins: [], themes: [], pick: null, active: { light: null, dark: null }, rev: null, discarded: [] })),
      save: vi.fn(),
      remove: vi.fn(),
      pick: vi.fn(),
      describe: vi.fn(),
    };
    renderApp(undefined, { themes });
    await user.keyboard("{Shift>}D{/Shift}");
    const dialog = screen.getByRole("dialog", { name: "Themes" });
    expect(within(dialog).getByRole("textbox", { name: "Describe a change" })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Themes" })).toBeNull();
    expect(screen.getByRole("button", { name: "Menu" })).toHaveFocus();
    await user.keyboard("{Shift>}T{/Shift}");
    expect(within(screen.getByRole("dialog", { name: "Themes" })).getByRole("combobox", { name: "Search themes" })).toHaveFocus();
    await user.keyboard("{Escape}");
    fireEvent.keyDown(document.body, { key: "D" });
    expect(screen.queryByRole("dialog", { name: "Themes" })).toBeNull();
    fireEvent.keyDown(document.body, { key: "d", shiftKey: true });
    expect(within(screen.getByRole("dialog", { name: "Themes" })).getByRole("textbox", { name: "Describe a change" })).toHaveFocus();
  });

  it("opens the theme picker from Settings and keeps the mode in step with t", async () => {
    const user = userEvent.setup();
    const themes: ThemeClient = {
      list: vi.fn(async () => ({ version: 1, defaultTheme: "dispatch", maxThemes: 50, builtins: [], themes: [], pick: null, active: { light: null, dark: null }, rev: null, discarded: [] })),
      save: vi.fn(),
      remove: vi.fn(),
      pick: vi.fn(),
      describe: vi.fn(),
    };
    const { sources } = renderApp(undefined, { themes });
    await act(async () => sources.last().emit("state", boardState()));
    await fromMenu(user, "Settings");
    await user.click(await screen.findByRole("tab", { name: "This browser" }));
    await user.click(await screen.findByRole("button", { name: "Choose themes…" }));
    const dialog = await screen.findByRole("dialog", { name: "Themes" });
    expect(document.getElementById("settings-dlg")).not.toHaveAttribute("open");
    expect(within(dialog).getByRole("combobox", { name: "Search themes" })).toHaveFocus();
    const mode = within(dialog).getByRole("group", { name: "Mode" });
    expect(within(mode).getByRole("radio", { name: "Dark" })).toBeChecked();
    await user.click(within(mode).getByRole("radio", { name: "System" }));
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "Menu" })).toHaveFocus();
    await user.keyboard("t");
    expect(document.documentElement.dataset.theme).toBe("light");
    await user.keyboard("{Shift>}T{/Shift}");
    expect(within(screen.getByRole("group", { name: "Mode" })).getByRole("radio", { name: "Light" })).toBeChecked();
  });

  it("lists the shortcuts in a dialog that ? opens and Escape closes", async () => {
    const user = userEvent.setup();
    renderApp();
    await user.keyboard("?");
    const dialog = screen.getByRole("dialog", { name: "Keyboard shortcuts" });
    expect(dialog).toHaveAttribute("open");
    expect(within(dialog).getByRole("checkbox", { name: "Single-key shortcuts" })).toHaveFocus();
    for (const key of ["/", "j / k", "Enter, Space", "Esc", "[", "t", "?"]) expect(within(dialog).getAllByText((_, el) => el?.tagName === "DT" && el.textContent === key).length).toBeGreaterThan(0);
    expect(within(dialog).queryByText((_, el) => el?.tagName === "DT" && el.textContent === "d")).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(dialog).not.toHaveAttribute("open");
  });

  it("turns single-key shortcuts off from the dialog and remembers it", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    renderApp(undefined, { storage });
    await fromMenu(user, "Keyboard shortcuts");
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
    await fromMenu(user, "Keyboard shortcuts");
    expect(screen.getByRole("checkbox", { name: "Single-key shortcuts" })).not.toBeChecked();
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

describe("Board views", () => {
  afterEach(() => window.history.replaceState(null, "", "/"));

  const withIssues = () => {
    const base = boardState({ cards: [card()], newIssues: [newIssue("n1"), newIssue("n2", "acme/gizmo", 7)] });
    return { ...base, counts: { ...base.counts, newIssues: 2 } };
  };

  it("switches between Dispatch and Triage from the tabs and remembers it", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    const { sources } = renderApp(undefined, { storage });
    await act(async () => sources.last().emit("state", withIssues()));
    const tabs = screen.getByRole("tablist", { name: "Board views" });
    const dispatch = within(tabs).getByRole("tab", { name: "Dispatch, 1 waiting on you" });
    expect(dispatch).toHaveAttribute("aria-selected", "true");
    const issues = within(tabs).getByRole("tab", { name: "Triage, 2 to triage" });
    await user.click(issues);
    expect(issues).toHaveAttribute("aria-selected", "true");
    expect(dispatch).toHaveAttribute("tabindex", "-1");
    expect(document.querySelector('[data-pane="newIssues"]')).toBeInTheDocument();
    expect(document.querySelector('[data-pane="needs"]')).toBeNull();
    expect(document.querySelector("main")).toHaveAttribute("id", "view-issues");
    expect(window.location.hash).toBe("#issues");
    expect(storage.data.get("t3board.view")).toBe("issues");
    expect(screen.queryByRole("button", { name: "Edit layout" })).toBeNull();
    expect(screen.getByRole("link", { name: "Skip to Triage" })).toBeInTheDocument();
    const list = () => screen.getByRole("list", { name: "Triage" });
    list().scrollTop = 120;
    fireEvent.scroll(list());
    await user.click(dispatch);
    expect(dispatch).toHaveAttribute("aria-selected", "true");
    expect(document.querySelector('[data-pane="needs"]')).toBeInTheDocument();
    await user.click(issues);
    expect(list().scrollTop).toBe(120);
  });

  it("goes to a view with its digit, g keys and the hash", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", withIssues()));
    const selected = () => screen.getByRole("tablist", { name: "Board views" }).querySelector('[aria-selected="true"]');
    await user.keyboard("2");
    expect(selected()).toHaveTextContent("Triage");
    await user.keyboard("1");
    expect(selected()).toHaveTextContent("Dispatch");
    await user.keyboard("gn");
    expect(selected()).toHaveTextContent("Triage");
    await user.keyboard("gd");
    expect(selected()).toHaveTextContent("Dispatch");
    await frames(1);
    expect(document.activeElement?.closest("#view-dispatch")).not.toBeNull();
    (document.activeElement as HTMLElement).blur();
    await user.keyboard("3");
    expect(selected()).toHaveTextContent("Queue");
    await user.keyboard("gd");
    await user.keyboard("gq");
    expect(selected()).toHaveTextContent("Queue");
    await act(async () => {
      window.history.replaceState(null, "", "#issues");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(selected()).toHaveTextContent("Triage");
    setShortcutsOn(false);
    await user.keyboard("1");
    expect(selected()).toHaveTextContent("Triage");
  });

  it("shows the Queue view with its flow queue, runs and routing panes", async () => {
    const user = userEvent.setup();
    const flow = flowView({
      queue: [{ repo: "acme/widgets", number: 3, label: "widgets#3", url: "https://github.com/acme/widgets/issues/3", title: "Ready one", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] }],
      runs: [{ id: "r1", target: { kind: "lane", lane: "a" }, slots: 1, state: "active", startedAt: "", updatedAt: "", progress: { total: 1, running: 1, blocked: 0, ready: 0, waiting: 0, skipped: 0, stalled: 0, done: 0 }, members: [] }],
    });
    const { sources } = renderApp(undefined, { api: { flow: vi.fn(async () => flow) } });
    await act(async () => sources.last().emit("state", boardState({ flow: true, routing: { mode: "pool", pool: "claude", members: [] } })));
    const queue = screen.getByRole("tab", { name: "Queue & graph, 1 ready in the flow queue" });
    await user.click(queue);
    expect(document.querySelector("main")).toHaveAttribute("id", "view-queue");
    expect(window.location.hash).toBe("#queue");
    expect([...document.querySelectorAll<HTMLElement>("[data-pane]")].map((p) => p.dataset.pane)).toEqual(["flow", "graph", "runs", "routing"]);
    expect(screen.queryByRole("link", { name: /on the full board/ })).toBeNull();
    expect(document.querySelector('[data-pane="graph"]')).toHaveTextContent("No open tickets or issues to draw.");
    expect(screen.getByRole("list", { name: "Ready queue" })).toHaveTextContent(/widgets#3.*Ready one/);
    expect(screen.getByRole("link", { name: "Skip to Launch routing" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Edit layout" })).toBeNull();
  });

  it("lands a Queue skip link on the pane or says it has nothing to show", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp(undefined, { storage: memoryStorage({ "t3board.view": "queue" }) });
    await act(async () => sources.last().emit("state", boardState({ flow: true, routing: { mode: "pool", pool: "claude", members: [] } })));
    await user.click(screen.getByRole("link", { name: "Skip to Launch routing" }));
    await frames(2);
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Show launch routing" }));
    await user.click(screen.getByRole("link", { name: "Skip to Flow runs" }));
    await frames(25);
    expect(document.activeElement).toBe(document.querySelector("main"));
    expect(screen.getByText("Flow runs has nothing to show.")).toBeInTheDocument();
  });

  it("opens launch routing in the Queue view from the routing popover", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () =>
      sources.last().emit("state", boardState({ routing: { mode: "pool", pool: "claude", strategy: "weighted", members: [{ instanceId: "claude-a", status: "ready", share: 1 }] } })),
    );
    expect(document.querySelector("main")).toHaveAttribute("id", "view-dispatch");
    await user.click(screen.getByRole("button", { name: /^Launch routing/ }));
    await user.click(screen.getByRole("link", { name: "Launch routing panel in Queue" }));
    expect(document.querySelector("main")).toHaveAttribute("id", "view-queue");
    expect(screen.queryByRole("group", { name: "Launch routing" })).toBeNull();
    expect(screen.getByRole("button", { name: "Hide launch routing" })).toHaveAttribute("aria-expanded", "true");
    await act(async () => {});
    expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Launch routing" }));
  });

  it("moves between view tabs with the arrow keys, Home and End", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", withIssues()));
    const tabs = screen.getByRole("tablist", { name: "Board views" });
    const dispatch = within(tabs).getByRole("tab", { name: /^Dispatch/ });
    const issues = within(tabs).getByRole("tab", { name: /^Triage/ });
    const queue = within(tabs).getByRole("tab", { name: /^Queue/ });
    const activity = within(tabs).getByRole("tab", { name: /^Activity/ });
    dispatch.focus();
    await user.keyboard("{ArrowRight}");
    expect(issues).toHaveAttribute("aria-selected", "true");
    expect(document.activeElement).toBe(issues);
    await user.keyboard("{ArrowRight}");
    expect(queue).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{ArrowRight}");
    expect(activity).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{ArrowRight}");
    expect(dispatch).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{End}");
    expect(document.activeElement).toBe(activity);
    await user.keyboard("{Home}");
    expect(document.activeElement).toBe(dispatch);
    await user.keyboard("{ArrowLeft}");
    expect(activity).toHaveAttribute("aria-selected", "true");
  });

  it("steps from the focused view tab, not the selected one", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", withIssues()));
    const tabs = screen.getByRole("tablist", { name: "Board views" });
    const dispatch = within(tabs).getByRole("tab", { name: /^Dispatch/ });
    const issues = within(tabs).getByRole("tab", { name: /^Triage/ });
    expect(dispatch).toHaveAttribute("aria-selected", "true");
    issues.focus();
    await user.keyboard("{ArrowLeft}");
    expect(dispatch).toHaveAttribute("aria-selected", "true");
    expect(document.activeElement).toBe(dispatch);
    issues.focus();
    await user.keyboard("{ArrowRight}");
    expect(within(tabs).getByRole("tab", { name: /^Queue/ })).toHaveAttribute("aria-selected", "true");
  });

  it("counts the Triage tab from the service's count to triage, not the list", async () => {
    const { sources } = renderApp();
    const routed = newIssue("n3", "acme/widgets", 23, { disposition: "routed", reason: "pr", why: "PR #90 is open.", route: { kind: "pr", label: "PR #90", url: null, thread: null, link: null, id: null } });
    const closed = newIssue("n4", "acme/widgets", 24, { disposition: "closed", reason: "closed", why: "Closed on GitHub." });
    const base = withIssues();
    await act(async () => sources.last().emit("state", { ...base, newIssues: [...base.newIssues, routed, closed] }));
    expect(within(screen.getByRole("tablist", { name: "Board views" })).getByRole("tab", { name: "Triage, 2 to triage" })).toBeInTheDocument();
  });

  it("labels the view panel by its tab", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", withIssues()));
    expect(screen.getByRole("tabpanel", { name: /^Dispatch/ })).toHaveAttribute("id", "view-dispatch");
    await user.keyboard("2");
    const panel = screen.getByRole("tabpanel", { name: "Triage, 2 to triage" });
    expect(panel).toHaveAttribute("id", "view-issues");
    expect(screen.getByRole("tab", { name: "Triage, 2 to triage" })).toHaveAttribute("aria-controls", "view-issues");
  });

  it("counts the dismissed list against a search while it shows", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    const dismissedIssues = [newIssue("n3", "acme/ledger", 3, { dismissed: true }), newIssue("n4", "acme/widgets", 4, { dismissed: true })];
    await act(async () => sources.last().emit("state", { ...withIssues(), dismissedIssues }));
    await user.keyboard("2");
    await frames(1);
    await user.click(screen.getByRole("button", { name: "Show 2 dismissed issues" }));
    const pane = document.querySelector<HTMLElement>('[data-pane="newIssues"]')!;
    expect(pane.querySelector(".pane-bar")).toHaveTextContent("2 dismissed");
    await user.type(screen.getByRole("searchbox", { name: "Search the board" }), "ledger");
    await act(async () => new Promise((r) => setTimeout(r, 250)));
    expect(pane.querySelector(".pane-bar")).toHaveTextContent("1/2");
    expect(pane.querySelector(".pane-bar")).toHaveTextContent("1 of 2 dismissed");
  });

  it("keeps the tab counts on the whole board while a search filters it", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", withIssues()));
    await user.type(screen.getByRole("searchbox", { name: "Search the board" }), "gizmo");
    await act(async () => new Promise((r) => setTimeout(r, 250)));
    const tabs = screen.getByRole("tablist", { name: "Board views" });
    expect(within(tabs).getByRole("tab", { name: "Triage, 2 to triage" })).toBeInTheDocument();
    expect(within(tabs).getByRole("tab", { name: "Dispatch, 1 waiting on you" })).toBeInTheDocument();
  });

  it("lands keyboard focus in the view a key switched to", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", withIssues()));
    await user.keyboard("gn");
    await act(async () => new Promise((r) => requestAnimationFrame(() => r())));
    expect(document.activeElement).toBe(document.querySelector('[data-pane="newIssues"] .ni-row .ni-t'));
  });

  it("lets a new g prefix outlive the timer of an earlier one", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    try {
      const user = userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTime(ms) });
      const { sources } = renderApp();
      await act(async () => sources.last().emit("state", withIssues()));
      const selected = () => screen.getByRole("tablist", { name: "Board views" }).querySelector('[aria-selected="true"]');
      await user.keyboard("g");
      act(() => vi.advanceTimersByTime(1000));
      await user.keyboard("dg");
      act(() => vi.advanceTimersByTime(1000));
      await user.keyboard("n");
      expect(selected()).toHaveTextContent("Triage");
      await user.keyboard("g");
      act(() => vi.advanceTimersByTime(1600));
      await user.keyboard("d");
      expect(selected()).toHaveTextContent("Triage");
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });

  it("opens on the view the hash or storage names", async () => {
    window.history.replaceState(null, "", "#issues");
    const { sources } = renderApp(undefined, { storage: memoryStorage({ "t3board.view": "dispatch" }) });
    await act(async () => sources.last().emit("state", withIssues()));
    expect(screen.getByRole("tablist", { name: "Board views" }).querySelector('[aria-selected="true"]')).toHaveTextContent("Triage");
  });

  it("shows Activity beside Finished on 4, g a and the hash", async () => {
    window.history.replaceState(null, "", "#dispatch");
    const user = userEvent.setup();
    const { sources } = renderApp();
    const feed = [{ handle: "m1", label: "widgets#12", ticket: "th-12", ticketLabel: "widgets#12", head: "built the parser", iso: "2026-12-01T10:00:00Z" }];
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(12, { done: true })], feed: feed as unknown as JsonValue[] })));
    const tab = screen.getByRole("tab", { name: "Activity & Settled, 1 to settle" });
    expect(tab).toHaveAttribute("aria-keyshortcuts", "4");
    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard("4");
    expect(tab).toHaveAttribute("aria-selected", "true");
    expect(document.querySelector("main")).toHaveAttribute("id", "view-activity");
    expect(screen.getByRole("heading", { name: "Activity" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Finished" })).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Activity" })).toHaveTextContent("Built the parser");
    expect(screen.getByRole("button", { name: "Settle widgets#12" })).toBeInTheDocument();
    expect(window.location.hash).toBe("#activity");
    expect(screen.getByRole("link", { name: "Skip to Finished" })).toBeInTheDocument();
    await user.keyboard("gd");
    expect(document.querySelector("main")).toHaveAttribute("id", "view-dispatch");
    await user.keyboard("ga");
    expect(document.querySelector("main")).toHaveAttribute("id", "view-activity");
    await user.click(screen.getByRole("tab", { name: "Settled" }));
    expect(window.location.hash).toBe("#activity-settled");
  });

  it("opens Activity on its Settled tab from the hash", async () => {
    window.history.replaceState(null, "", "#activity-settled");
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(document.querySelector("main")).toHaveAttribute("id", "view-activity");
    expect(screen.getByRole("tab", { name: "Settled" })).toHaveAttribute("aria-selected", "true");
    expect(window.location.hash).toBe("#activity-settled");
  });

  it("keeps the Settled tab in the link when Activity is left and opened again", async () => {
    window.history.replaceState(null, "", "#activity");
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    await user.click(screen.getByRole("tab", { name: "Settled" }));
    expect(window.location.hash).toBe("#activity-settled");
    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard("1");
    expect(window.location.hash).toBe("#dispatch");
    await user.keyboard("4");
    expect(window.location.hash).toBe("#activity-settled");
    expect(screen.getByRole("tab", { name: "Settled" })).toHaveAttribute("aria-selected", "true");
    await act(async () => {
      window.history.replaceState(null, "", "#activity");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(screen.getByRole("tab", { name: "Done" })).toHaveAttribute("aria-selected", "true");
  });

  it("follows a #activity link from Dispatch after Settled was picked", async () => {
    window.history.replaceState(null, "", "#activity");
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    await user.click(screen.getByRole("tab", { name: "Settled" }));
    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard("1");
    expect(window.location.hash).toBe("#dispatch");
    await act(async () => {
      window.history.replaceState(null, "", "#activity");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(screen.getByRole("tab", { name: "Done" })).toHaveAttribute("aria-selected", "true");
    expect(window.location.hash).toBe("#activity");
  });

  it("comes back to Dispatch to reveal a card from Triage", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp(undefined, { storage: memoryStorage({ "t3board.view": "issues" }) });
    await act(async () => sources.last().emit("state", withIssues()));
    expect(screen.getByRole("tablist", { name: "Board views" }).querySelector('[aria-selected="true"]')).toHaveTextContent("Triage");
    await user.click(screen.getByRole("link", { name: "Skip to Triage" }));
    await user.keyboard("1");
    expect(document.querySelector('[data-pane="needs"]')).toBeInTheDocument();
  });
});

describe("shell parity with the full board", () => {
  afterEach(() => {
    document.title = "Inspan";
    window.history.replaceState(null, "", "/");
  });

  it("announces theme, density and layout changes", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    const said = () => document.querySelector('.app > p[role="status"]')?.textContent;
    await user.keyboard("t");
    expect(said()).toBe("Theme: System.");
    await fromMenu(user, "Show text labels");
    expect(said()).toBe("Text labels shown.");
    await fromMenu(user, "Settings");
    await user.click(await screen.findByRole("tab", { name: "This browser" }));
    await user.click(await screen.findByRole("switch", { name: "Compact rows" }));
    expect(said()).toBe("Compact rows.");
    await user.selectOptions(screen.getByRole("combobox", { name: "Layout" }), "workspace");
    expect(said()).toBe("Layout: Workspace.");
    await user.selectOptions(screen.getByRole("combobox", { name: "Layout" }), "");
    expect(said()).toBe("Layout: board default.");
  });

  it("counts the waiting cards in the page title", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState({ cards: [card(), card({ id: "c2" })] })));
    expect(document.title).toBe("(2) Inspan");
    await act(async () => sources.last().emit("state", boardState({ rev: 2 })));
    expect(document.title).toBe("Inspan");
  });

  it("leaves snoozed cards out of the page title", async () => {
    const { sources } = renderApp();
    const later = new Date(Date.now() + 3600_000).toISOString();
    await act(async () => sources.last().emit("state", boardState({ cards: [card(), card({ id: "c2", snoozedUntil: later })] })));
    expect(document.title).toBe("(1) Inspan");
    expect(screen.getByRole("tab", { name: "Dispatch, 1 waiting on you" })).toBeInTheDocument();
    await act(async () => sources.last().emit("state", boardState({ rev: 2, cards: [card(), card({ id: "c2" })] })));
    expect(document.title).toBe("(2) Inspan");
  });

  it("alerts and marks the view busy while the board is offline", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(document.querySelector("main.main")).not.toHaveAttribute("aria-busy");
    await act(async () => sources.last().fail());
    expect(document.querySelector('.app > p[role="alert"]')).toHaveTextContent("Disconnected from the board. Reconnecting.");
    expect(document.querySelector("main.main")).toHaveAttribute("aria-busy", "true");
  });

  it("asks before leaving while an answer is in its undo window", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
    const leave = () => {
      const e = new Event("beforeunload", { cancelable: true });
      window.dispatchEvent(e);
      return e.defaultPrevented;
    };
    expect(leave()).toBe(false);
    await user.click(await screen.findByRole("button", { name: /^merge, reply to/ }));
    expect(leave()).toBe(true);
  });

  it("g keys close Launch and go", async () => {
    const user = userEvent.setup();
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    await user.keyboard("l");
    expect(document.getElementById("composer")).not.toHaveAttribute("hidden");
    act(() => (document.activeElement as HTMLElement).blur());
    await user.keyboard("gn");
    expect(document.getElementById("composer")).toHaveAttribute("hidden");
    expect(document.querySelector(".app")).toHaveAttribute("data-view", "issues");
  });

  it("follows an older link to Settled from a board already open", async () => {
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(document.querySelector(".app")).toHaveAttribute("data-view", "dispatch");
    act(() => {
      window.history.replaceState(null, "", "/#tickets-settled");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(document.querySelector(".app")).toHaveAttribute("data-view", "activity");
    expect(window.location.hash).toBe("#activity-settled");
    expect(await screen.findByRole("tab", { name: /^Settled/ })).toHaveAttribute("aria-selected", "true");
  });

  it("follows an older link to Settled from Activity", async () => {
    window.history.replaceState(null, "", "/#activity");
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(await screen.findByRole("tab", { name: /^Done/ })).toHaveAttribute("aria-selected", "true");
    act(() => {
      window.history.replaceState(null, "", "/#tickets-settled");
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    });
    expect(window.location.hash).toBe("#activity-settled");
    expect(screen.getByRole("tab", { name: /^Settled/ })).toHaveAttribute("aria-selected", "true");
  });

  it("opens the full board's older links", async () => {
    window.history.replaceState(null, "", "/#tickets-settled");
    const { sources } = renderApp();
    await act(async () => sources.last().emit("state", boardState()));
    expect(document.querySelector(".app")).toHaveAttribute("data-view", "activity");
    expect(await screen.findByRole("tab", { name: /^Settled/ })).toHaveAttribute("aria-selected", "true");
  });
});
