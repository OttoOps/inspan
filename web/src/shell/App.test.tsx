import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { ContextBody } from "../api/generated/ContextBody";
import type { LayoutClient } from "../api/layouts";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { boardLayouts, boardState, card, flowView, usageStats } from "../test/fixtures";
import { fakeEventSources } from "../test/fakeEventSource";
import { App } from "./App";

function renderApp(state: BoardApi["state"] = () => new Promise<never>(() => {})) {
  const sources = fakeEventSources();
  const api: BoardApi = {
    state: vi.fn(state),
    flow: vi.fn(async () => flowView()),
    usageStats: vi.fn(async () => usageStats()),
    answerCard: vi.fn(),
    dismissCard: vi.fn(),
    message: vi.fn(async () => ({ body: "" })),
    cardContext: vi.fn(async () => ({ message: "" })),
    openLink: vi.fn(async () => ({ opened: true })),
    pauseLink: vi.fn(async () => ({ ok: true })),
    closeTicket: vi.fn(async () => ({ ok: true })),
    pendingLaunch: vi.fn(async () => ({})),
    putContext: vi.fn(async (id: string, body: ContextBody) => ({ context: { id, name: body.name ?? id, spec: body.spec ?? {}, createdAt: "", updatedAt: "" }, rev: 2 })),
    deleteContext: vi.fn(async (id: string) => ({ deleted: id, rev: 2 })),
  };
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  render(
    <BoardStoreProvider store={store}>
      <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch" }} storage={null} />
    </BoardStoreProvider>,
  );
  return { store, sources };
}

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
    expect(screen.getByText("1 / 2 slots")).toBeInTheDocument();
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
    expect(screen.queryByText("1 / 2 slots")).not.toBeInTheDocument();
  });

  it("switches theme, density and skin on the root element", async () => {
    const user = userEvent.setup();
    renderApp();
    const root = document.documentElement;
    await user.click(screen.getByRole("button", { name: "Theme: dark" }));
    expect(root.dataset.theme).toBe("light");
    await user.click(screen.getByRole("button", { name: "Compact" }));
    expect(root.dataset.density).toBe("compact");
    await user.click(screen.getByRole("button", { name: "Layout: dispatch" }));
    expect(root.dataset.layout).toBe("workspace");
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
});

