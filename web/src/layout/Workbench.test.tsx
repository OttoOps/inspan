import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import type { LayoutClient } from "../api/layouts";
import { DISPATCH_PANES } from "../panes";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card, flowView, usageStats } from "../test/fixtures";
import { stackedDispatch } from "./stackedDispatch";
import { Workbench } from "./Workbench";

function renderWorkbench({ sidebar = false } = {}) {
  const sources = fakeEventSources();
  const api: BoardApi = {
    state: vi.fn(() => new Promise<never>(() => {})),
    flow: vi.fn(async () => flowView()),
    usageStats: vi.fn(async () => usageStats()),
    answerCard: vi.fn(),
    dismissCard: vi.fn(),
  };
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  const view = render(
    <BoardStoreProvider store={store}>
      <input aria-label="Search" />
      <Workbench panes={DISPATCH_PANES} arrangement={stackedDispatch} sidebar={sidebar} />
    </BoardStoreProvider>,
  );
  const emit = (cards = [card()]) => act(async () => sources.last().emit("state", boardState({ cards })));
  return { ...view, emit };
}

function pane(id: string): HTMLElement {
  const el = document.querySelector<HTMLElement>(`[data-pane="${id}"]`);
  if (!el) throw new Error(`no pane ${id}`);
  return el;
}

describe("Workbench", () => {
  it("lays the panes out as Stacked Dispatch with no group headers", async () => {
    const { emit } = renderWorkbench();
    await emit();
    const titles = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(titles).toEqual(["Needs you", "Initiatives", "Issues in progress", "PRs in progress"]);
    expect(within(pane("needs")).getByText("Merge #81 at d4db97c?")).toBeInTheDocument();
    expect(within(pane("initiatives")).getByText(/not on \/v2 yet/)).toBeInTheDocument();
    const headers = document.querySelectorAll<HTMLElement>(".dv-tabs-and-actions-container");
    expect(headers.length).toBe(4);
    for (const header of headers) expect(header.style.display).toBe("none");
    expect(document.querySelector("[draggable='true']")).toBeNull();
  });

  it("names every border as a focusable separator", () => {
    renderWorkbench();
    const names = screen.getAllByRole("separator").map((s) => s.getAttribute("aria-label"));
    expect(names).toEqual(
      expect.arrayContaining([
        "Resize Needs you and Initiatives",
        "Resize Initiatives and Issues in progress, PRs in progress",
        "Resize Issues in progress and PRs in progress",
      ]),
    );
    for (const sash of screen.getAllByRole("separator")) expect(sash).toHaveAttribute("tabindex", "0");
  });

  it("collapses a pane to its summary bar and keeps its counts live", async () => {
    const user = userEvent.setup();
    const { emit } = renderWorkbench();
    await emit([card()]);
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    const needs = pane("needs");
    expect(needs).toHaveAttribute("data-folded", "height");
    expect(needs.querySelector(".pane-body")).not.toBeVisible();
    expect(screen.getByRole("button", { name: "Expand Needs you" })).toHaveAttribute("aria-expanded", "false");
    expect(within(needs).getByText("1")).toBeInTheDocument();
    expect(within(needs).getByText("Waiting")).toBeInTheDocument();

    await emit([card(), card({ id: "c2", kind: "blocker", text: "Sign in again" })]);
    expect(within(needs).getByText("2")).toBeInTheDocument();
    expect(within(needs).getByText("1 blocker")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Expand Needs you" }));
    expect(needs).not.toHaveAttribute("data-folded");
    expect(within(needs).getByText("Sign in again")).toBeVisible();
  });

  it("collapses a side-by-side pane across its width", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse PRs in progress" }));
    expect(pane("prs")).toHaveAttribute("data-folded", "width");
  });

  it("folds a whole row to one-line bars when its last open pane collapses", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse Issues in progress" }));
    expect(pane("issues")).toHaveAttribute("data-folded", "width");
    await user.click(screen.getByRole("button", { name: "Collapse PRs in progress" }));
    expect(pane("issues")).toHaveAttribute("data-folded", "height");
    expect(pane("prs")).toHaveAttribute("data-folded", "height");

    await user.click(screen.getByRole("button", { name: "Expand PRs in progress" }));
    expect(pane("prs")).not.toHaveAttribute("data-folded");
    expect(pane("issues")).toHaveAttribute("data-folded", "width");
  });

  it("keeps the last open pane of the workbench from collapsing", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    await user.click(screen.getByRole("button", { name: "Collapse Initiatives" }));
    await user.click(screen.getByRole("button", { name: "Collapse Issues in progress" }));
    expect(screen.getByRole("button", { name: "Collapse PRs in progress" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Expand Needs you" }));
    expect(screen.getByRole("button", { name: "Collapse PRs in progress" })).toBeEnabled();
  });

  it("never leaves only a height-capped pane open", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    await user.click(screen.getByRole("button", { name: "Collapse Issues in progress" }));
    expect(screen.getByRole("button", { name: "Collapse PRs in progress" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Expand Needs you" }));
    await user.click(screen.getByRole("button", { name: "Collapse PRs in progress" }));
    expect(screen.getByRole("button", { name: "Collapse Needs you" })).toBeDisabled();
  });

  it("maximizes a pane and restores it on Esc", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Maximize Initiatives" }));
    const restore = screen.getByRole("button", { name: "Restore Initiatives" });
    expect(restore).toHaveAttribute("aria-pressed", "true");
    expect(pane("initiatives")).toHaveAttribute("data-maximized");
    expect(screen.getByRole("button", { name: "Collapse Initiatives" })).toBeDisabled();

    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "Maximize Initiatives" })).toHaveAttribute("aria-pressed", "false");
    expect(pane("initiatives")).not.toHaveAttribute("data-maximized");
  });

  it("expands a collapsed pane before maximizing it", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse Issues in progress" }));
    await user.click(screen.getByRole("button", { name: "Maximize Issues in progress" }));
    expect(pane("issues")).not.toHaveAttribute("data-folded");
    expect(pane("issues")).toHaveAttribute("data-maximized");
  });

  it("folds the Workspace sidebar to an icon rail on [", async () => {
    const user = userEvent.setup();
    renderWorkbench({ sidebar: true });
    const nav = screen.getByRole("navigation", { name: "Workspace" });
    expect(nav).not.toHaveAttribute("data-rail");
    await user.keyboard("[[");
    expect(nav).toHaveAttribute("data-rail");
    expect(within(nav).getByRole("button", { name: "Expand sidebar" })).toHaveAttribute("aria-expanded", "false");
    await user.click(screen.getByRole("textbox", { name: "Search" }));
    await user.keyboard("[[");
    expect(nav).toHaveAttribute("data-rail");
    await user.click(within(nav).getByRole("button", { name: "Expand sidebar" }));
    expect(nav).not.toHaveAttribute("data-rail");
  });

  it("brings back a collapsed pane from its sidebar entry", async () => {
    const user = userEvent.setup();
    const { emit } = renderWorkbench({ sidebar: true });
    await emit([card(), card({ id: "c2" })]);
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    const nav = screen.getByRole("navigation", { name: "Workspace" });
    const entry = within(nav).getByRole("button", { name: /Needs you/ });
    expect(within(entry).getByText("2")).toHaveAttribute("data-urgency", "gate");
    await user.click(entry);
    expect(pane("needs")).not.toHaveAttribute("data-folded");
  });
});
