import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LayoutClient } from "../api/layouts";
import { App } from "../shell/App";
import { fakeApi } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { stubShowModal } from "../test/dialog";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card } from "../test/fixtures";
import { ticket } from "../test/tickets";

describe("Full message from the drawer", () => {
  let width = window.innerWidth;
  let unstub: () => void = () => {};
  beforeEach(() => {
    width = window.innerWidth;
    unstub = stubShowModal();
  });
  afterEach(() => {
    window.innerWidth = width;
    unstub();
  });

  it("answers through the tile's Undo window with Needs you on another phone section", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const answerCard = vi.fn(async () => ({ ok: true }));
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), answerCard });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    window.innerWidth = 390;
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(12, { status: "idle" })], cards: [card({ ticket: "th-12" })] })));
    await user.click(screen.getByRole("tab", { name: /^Issues in progress/ }));
    expect(screen.getByRole("tab", { name: /^Needs you/ })).toHaveAttribute("aria-selected", "false");
    await user.click(await screen.findByRole("button", { name: "Inspect widgets#12: Ticket 12" }));
    const drawer = screen.getByRole("dialog", { name: "Ticket 12" });
    await user.click(within(drawer).getByRole("button", { name: "Full message for card c1 widgets#12" }));
    const msg = await screen.findByRole("dialog", { name: "widgets#12 Ticket 12" });
    await user.click(within(msg).getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    const undo = await screen.findByRole("button", { name: "Undo reply “merge” to c1" });
    await vi.waitFor(() => expect(undo).toHaveFocus());
    expect(screen.getByRole("tab", { name: /^Needs you/ })).toHaveAttribute("aria-selected", "true");
    expect(answerCard).not.toHaveBeenCalled();
  });

  it("closes only the full message on browser Back and keeps the drawer's own Back step", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
    await user.click(screen.getByText("Merge PR #81 at d4db97c? Checks are green."));
    const drawer = await screen.findByRole("dialog", { name: /Merge PR #81/ });
    const full = within(drawer).getByRole("button", { name: "Full message for card c1 widgets#12" });
    await user.click(full);
    await screen.findByRole("dialog", { name: "widgets#12" });
    await act(async () => window.history.back());
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "widgets#12" })).toBeNull());
    expect(drawer).toBeInTheDocument();
    await vi.waitFor(() => expect(full).toHaveFocus());
    await act(async () => window.history.back());
    await vi.waitFor(() => expect(document.querySelector(".insp")).toBeNull());
  });
});
