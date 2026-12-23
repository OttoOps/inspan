import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { BoardLayouts } from "../api/generated/BoardLayouts";
import type { BoardState } from "../api/generated/BoardState";
import type { ContextBody } from "../api/generated/ContextBody";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { defaultPresetFor, STACKED_DISPATCH, type Bucket, type LayoutClient } from "../api/layouts";
import { DISPATCH_PANES, DOCKABLE_PANES } from "../panes";
import { PaneMemoryProvider } from "../panes/memory";
import { PhoneBar } from "../shell/PhoneBar";
import { stubShowModal } from "../test/dialog";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card, flowView, newIssue, pickedBuckets, pickedCache, usageStats } from "../test/fixtures";
import { ticket } from "../test/tickets";
import { BUILTIN_ARRANGEMENTS } from "./presets";
import type { PrefStorage } from "../theme/prefs";
import { CACHE_PREFIX } from "./document";
import { PaneNavContext } from "./nav";
import { SummaryView } from "./PaneFrame";
import { TriageFocusContext } from "./triageFocus";
import type { DockviewApi } from "dockview-react";
import { WorkbenchController } from "./controller";
import type { LayoutStore } from "./useLayoutStore";
import { watchFit, Workbench, type WorkbenchProps } from "./Workbench";
import { composerFakes, settingsFakes } from "../test/apiFakes";

interface Setup {
  sidebar?: boolean;
  bucket?: Bucket;
  editing?: boolean;
  storage?: PrefStorage | null;
  preset?: string | null;
  layouts?: Partial<LayoutClient>;
  dock?: boolean;
  reveal?: (id: string) => void;
  lost?: () => void;
}

function Harness({ initial, lost, ...props }: Omit<WorkbenchProps, "editing" | "onEditingChange"> & { initial: boolean; lost: () => void }) {
  const [editing, setEditing] = useState(initial);
  const [on, setOn] = useState(false);
  const focus = {
    on,
    can: true,
    toggle: () => setOn((was) => !was),
    leave: () => setOn(false),
    lost: () => {
      lost();
      setOn(false);
    },
  };
  return (
    <TriageFocusContext.Provider value={focus}>
      <button type="button" onClick={() => setEditing(true)}>
        Start editing
      </button>
      <button type="button" data-testid="focus-toggle" onClick={focus.toggle} />
      {props.bucket === "phone" ? (
        <PaneMemoryProvider>
          <PhoneBar view="dispatch" onPick={() => true} storage={props.storage} unread={false}>{null}</PhoneBar>
          <Workbench {...props} editing={editing} onEditingChange={setEditing} />
        </PaneMemoryProvider>
      ) : <Workbench {...props} editing={editing} onEditingChange={setEditing} />}
    </TriageFocusContext.Provider>
  );
}

function renderWorkbench({ sidebar = false, bucket = "desktop", editing = false, storage: given, preset = STACKED_DISPATCH, layouts: client = {}, dock = false, reveal = () => {}, lost = () => {} }: Setup = {}) {
  const storage = given === undefined ? (preset ? memoryStorage(pickedCache(preset)) : null) : given;
  const sources = fakeEventSources();
  const api: BoardApi = {
    state: vi.fn(() => new Promise<never>(() => {})),
    flow: vi.fn(async () => flowView()),
    usageStats: vi.fn(async () => usageStats()),
    models: vi.fn(async () => ({ instanceLabels: {} })),
    runAction: vi.fn(async () => ({})),
    startTriage: vi.fn(async () => null),
    applyTriage: vi.fn(async () => ({ ok: true })),
    dismissTriage: vi.fn(async () => ({ dismissed: true })),
    syncLinks: vi.fn(async () => ({ ok: true })),
    editEdge: vi.fn(async () => ({ ok: true })),
    editIssue: vi.fn(async () => ({ ok: true })),
    optIn: vi.fn(async () => ({ ok: true })),
    bulkFlow: vi.fn(async () => ({ ok: true, action: "addToFlow", results: [], flow: null })),
    runPreview: vi.fn(async () => ({ slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] })),
    runStart: vi.fn(async () => ({})),
    closeEmptyOffer: vi.fn(async () => ({ closed: true })),
    answerCard: vi.fn(),
    discussCard: vi.fn(),
    dismissCard: vi.fn(),
    snoozeCard: vi.fn(),
    wakeCard: vi.fn(),
    message: vi.fn(async () => ({ body: "" })),
    cardContext: vi.fn(async () => ({ message: "" })),
    plan: vi.fn(async () => { throw new Error("no split plan"); }),
    openLink: vi.fn(async () => ({ opened: true })),
    pauseLink: vi.fn(async () => ({ ok: true })),
    closeTicket: vi.fn(async () => ({ ok: true })),
    settleTicket: vi.fn(async () => ({ ok: true })),
    settleAsk: vi.fn(async () => ({ ok: true })),
    settleDone: vi.fn(async () => ({ ok: true })),
    pendingLaunch: vi.fn(async () => ({})),
    newIssue: vi.fn(async () => ({})),
    putContext: vi.fn(async (id: string, body: ContextBody) => ({ context: { id, name: body.name ?? id, spec: body.spec ?? {}, createdAt: "", updatedAt: "" }, rev: 2 })),
    deleteContext: vi.fn(async (id: string) => ({ deleted: id, rev: 2 })),
    ...composerFakes(),
    ...settingsFakes(),
  };
  const layouts: LayoutClient = {
    list: vi.fn(async () => boardLayouts(preset ? { buckets: pickedBuckets(preset) } : {})),
    saveBucket: vi.fn(async (b: Bucket, save) => ({ bucket: b, active: save.preset, defaultPreset: defaultPresetFor(b), layout: save.layout ?? null, updatedAt: null })),
    savePreset: vi.fn(async (id: string, save) => ({ id, name: save.name, builtin: false, bucket: null, layout: save.layout, updatedAt: null })),
    remove: vi.fn(),
    ...client,
  };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
  store.start();
  const tree = (b: Bucket) => (
    <BoardStoreProvider store={store}>
      <input aria-label="Search" />
      <PaneNavContext.Provider value={reveal}>
        <Harness panes={DISPATCH_PANES} dock={dock ? DOCKABLE_PANES : undefined} presets={BUILTIN_ARRANGEMENTS} sidebar={sidebar} bucket={b} initial={editing} storage={storage} lost={lost} />
      </PaneNavContext.Provider>
    </BoardStoreProvider>
  );
  const view = render(tree(bucket));
  const emit = (cards = [card()], tree: JsonValue[] = []) => act(async () => sources.last().emit("state", boardState({ cards, tree })));
  const emitState = (state: BoardState) => act(async () => sources.last().emit("state", state));
  const setBucket = (b: Bucket) => view.rerender(tree(b));
  return { ...view, api, emit, emitState, layouts, setBucket };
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
    expect(within(pane("needs")).getByText("Merge PR #81 at d4db97c? Checks are green.")).toBeInTheDocument();
    expect(within(pane("issues")).getByText("No open tickets. Launch an issue to start one.")).toBeInTheDocument();
    expect(within(pane("initiatives")).getByText("No active initiatives")).toBeInTheDocument();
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
    expect(within(needs).getByRole("img", { name: "1 blocker" })).toBeInTheDocument();
    expect(within(needs).getByRole("img", { name: "1 decision" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Expand Needs you" }));
    expect(needs).not.toHaveAttribute("data-folded");
    expect(within(needs).getByText("Sign in again")).toBeVisible();
  });

  it("lets go of a card hover once Needs you collapses, so a card that arrives shows on Expand", async () => {
    const user = userEvent.setup();
    const { emit } = renderWorkbench();
    await emit([card()]);
    const needs = pane("needs");
    await user.hover(needs.querySelector(".nc-hold article")!);
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    expect(needs).toHaveAttribute("data-folded", "height");
    await emit([card(), card({ id: "c2", kind: "blocker", text: "Sign in again" })]);
    await user.click(screen.getByRole("button", { name: "Expand Needs you" }));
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

  it("expands a collapsed Needs you and focuses the card a ticket row jumps to", async () => {
    const user = userEvent.setup();
    const { emit } = renderWorkbench();
    await emit([card()], [ticket(12, { thread: "thread-1" })]);
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    expect(pane("needs")).toHaveAttribute("data-folded");
    await user.click(within(pane("issues")).getByRole("button", { name: /View the decision for widgets#12 in Needs you/ }));
    await waitFor(() => expect(document.querySelector('[data-card="c1"]')).toHaveFocus());
    expect(pane("needs")).not.toHaveAttribute("data-folded");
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

  it("lets Initiatives take the whole height and keeps it as the last open pane", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    await user.click(screen.getByRole("button", { name: "Collapse Issues in progress" }));
    await user.click(screen.getByRole("button", { name: "Collapse PRs in progress" }));
    expect(pane("prs")).toHaveAttribute("data-folded", "height");
    expect(screen.getByRole("button", { name: "Collapse Initiatives" })).toBeDisabled();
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

  describe("triage focus", () => {
    it("maximizes Needs you and puts the layout back when focus ends", async () => {
      const user = userEvent.setup();
      const { layouts } = renderWorkbench();
      const focus = screen.getByRole("button", { name: "Focus on Needs you" });
      expect(focus).toHaveAttribute("aria-pressed", "false");
      expect(within(pane("initiatives")).queryByRole("button", { name: /^Focus on/ })).toBeNull();
      await user.click(focus);
      expect(focus).toHaveAttribute("aria-pressed", "true");
      expect(pane("needs")).toHaveAttribute("data-maximized");
      await user.keyboard("{Escape}");
      expect(focus).toHaveAttribute("aria-pressed", "false");
      expect(pane("needs")).not.toHaveAttribute("data-maximized");
      expect(layouts.saveBucket).not.toHaveBeenCalled();
    });

    it("brings back the pane that was maximized before", async () => {
      const user = userEvent.setup();
      renderWorkbench();
      await user.click(screen.getByRole("button", { name: "Maximize Issues in progress" }));
      await user.click(screen.getByRole("button", { name: "Focus on Needs you" }));
      expect(pane("needs")).toHaveAttribute("data-maximized");
      await user.click(screen.getByRole("button", { name: "Focus on Needs you" }));
      expect(pane("issues")).toHaveAttribute("data-maximized");
      expect(pane("needs")).not.toHaveAttribute("data-maximized");
    });

    it("ends focus without moving anything when the user restores Needs you", async () => {
      const user = userEvent.setup();
      const lost = vi.fn();
      renderWorkbench({ lost });
      await user.click(screen.getByRole("button", { name: "Focus on Needs you" }));
      await user.click(screen.getByRole("button", { name: "Restore Needs you" }));
      expect(lost).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("button", { name: "Focus on Needs you" })).toHaveAttribute("aria-pressed", "false");
      expect(document.querySelector("[data-maximized]")).toBeNull();
    });

    it("refuses focus while Needs you is hidden", async () => {
      const user = userEvent.setup();
      const lost = vi.fn();
      renderWorkbench({ lost, editing: true });
      await user.click(within(screen.getByRole("group", { name: "Panes on the board" })).getByRole("button", { name: "Needs you" }));
      await user.keyboard("{Escape}");
      expect(document.querySelector('[data-pane="needs"]')).toBeNull();
      expect(screen.queryByRole("button", { name: "Focus on Needs you" })).toBeNull();
      act(() => screen.getByTestId("focus-toggle").click());
      expect(lost).toHaveBeenCalledTimes(1);
      expect(document.querySelector("[data-maximized]")).toBeNull();
    });

    it("ends focus when editing starts and keeps the control off while editing", async () => {
      const user = userEvent.setup();
      const lost = vi.fn();
      renderWorkbench({ lost });
      await user.click(screen.getByRole("button", { name: "Focus on Needs you" }));
      await user.click(screen.getByRole("button", { name: "Start editing" }));
      expect(lost).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("button", { name: "Focus on Needs you" })).toBeDisabled();
    });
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
    expect(within(nav).getByRole("button", { name: "Inspan version" })).toBeInTheDocument();
    await user.keyboard("[[");
    expect(nav).toHaveAttribute("data-rail");
    expect(within(nav).queryByRole("button", { name: "Inspan version" })).toBeNull();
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

function memoryStorage(entries: Record<string, string> = {}): PrefStorage & { data: Map<string, string> } {
  const data = new Map(Object.entries(entries));
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
}

function headers(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>(".dv-tabs-and-actions-container"));
}

function toggles() {
  return within(screen.getByRole("group", { name: "Panes on the board" }));
}

async function savedLayout(layouts: LayoutClient): Promise<unknown> {
  await waitFor(() => expect(layouts.saveBucket).toHaveBeenCalled());
  const calls = vi.mocked(layouts.saveBucket).mock.calls;
  return calls[calls.length - 1]?.[1].layout;
}

describe("Edit Layout", () => {
  it("shows every group's tab while editing and hides them again on Done", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    for (const header of headers()) expect(header.style.display).toBe("none");
    await user.click(screen.getByRole("button", { name: "Start editing" }));
    expect(screen.getByRole("toolbar", { name: "Edit layout" })).toBeInTheDocument();
    for (const header of headers()) expect(header.style.display).not.toBe("none");
    expect(screen.getByRole("button", { name: "Maximize Needs you" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Collapse Needs you" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("toolbar", { name: "Edit layout" })).toBeNull();
    for (const header of headers()) expect(header.style.display).toBe("none");
  });

  it("leaves Edit Layout on Esc", async () => {
    const user = userEvent.setup();
    renderWorkbench({ editing: true });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("toolbar", { name: "Edit layout" })).toBeNull();
  });

  it("expands folded panes when Edit Layout starts", async () => {
    const user = userEvent.setup();
    renderWorkbench();
    await user.click(screen.getByRole("button", { name: "Collapse Needs you" }));
    await user.click(screen.getByRole("button", { name: "Start editing" }));
    expect(pane("needs")).not.toHaveAttribute("data-folded");
  });

  it("hides and restores a pane and saves the bucket each time", async () => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({ editing: true });
    await user.click(toggles().getByRole("button", { name: "Initiatives" }));
    expect(document.querySelector('[data-pane="initiatives"]')).toBeNull();
    expect(toggles().getByRole("button", { name: "Initiatives" })).toHaveAttribute("aria-pressed", "false");
    expect(await savedLayout(layouts)).toMatchObject({ inspan: { schema: 1, hidden: ["initiatives"] } });
    expect(vi.mocked(layouts.saveBucket).mock.calls[0]?.[0]).toBe("desktop");
    expect(vi.mocked(layouts.saveBucket).mock.calls[0]?.[1].preset).toBe("stacked-dispatch");

    vi.mocked(layouts.saveBucket).mockClear();
    await user.click(toggles().getByRole("button", { name: "Initiatives" }));
    expect(pane("initiatives")).toBeInTheDocument();
    expect(await savedLayout(layouts)).toMatchObject({ inspan: { hidden: [] } });
  });

  it("never hides the last pane", async () => {
    const user = userEvent.setup();
    renderWorkbench({ editing: true });
    for (const name of ["Needs you", "Initiatives", "Issues in progress"]) await user.click(toggles().getByRole("button", { name }));
    expect(toggles().getByRole("button", { name: "PRs in progress" })).toBeDisabled();
  });

  it("switches to a built-in preset and saves the bucket on it", async () => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({ editing: true });
    await user.selectOptions(screen.getByLabelText("Presets"), "Split Triage");
    expect(document.querySelector('[data-pane="initiatives"]')).toBeNull();
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    expect(pane("needs")).toBeInTheDocument();
    expect(pane("issues")).toBeInTheDocument();
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenCalledWith("desktop", { preset: "split-triage", layout: null }));
    expect(screen.getByLabelText("Presets")).toHaveValue("split-triage");
  });

  it("switches to Glance with Needs you over Initiatives and the decision area in one line", async () => {
    const user = userEvent.setup();
    const { layouts, emit } = renderWorkbench({ editing: true });
    await emit([card({ snoozedUntil: "2999-01-01T00:00:00Z" })]);
    expect(document.querySelector(".nc-glance")).toBeNull();
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    expect(document.querySelector('[data-pane="issues"]')).toBeNull();
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    expect(pane("initiatives")).toBeInTheDocument();
    expect(document.querySelector(".bench")).toHaveAttribute("data-preset", "glance");
    expect(pane("needs").querySelector(".nc-glance")).toHaveTextContent("Nothing needs you now");
    expect(within(pane("needs")).getByRole("button", { name: "1 snoozed" })).toBeInTheDocument();
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenCalledWith("desktop", { preset: "glance", layout: null }));
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    expect(document.querySelector(".nc-glance")).toBeNull();
    expect(pane("issues")).toBeInTheDocument();
  });

  it("keeps Issues in progress and PRs in progress behind Initiatives in Glance, and Escape brings Initiatives back", async () => {
    const user = userEvent.setup();
    const { emit } = renderWorkbench({ editing: true });
    await emit();
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    await user.click(screen.getByRole("button", { name: "Done" }));
    const tab = (name: string) => screen.getByRole("tab", { name });
    expect(screen.getAllByRole("tab").map((t) => t.getAttribute("aria-label"))).toEqual(["Initiatives", "Issues in progress", "PRs in progress"]);
    expect(tab("Initiatives")).toHaveAttribute("aria-selected", "true");
    expect(document.querySelector('[data-pane="issues"]')).toBeNull();
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    expect(pane("needs")).toBeInTheDocument();

    await user.click(tab("Issues in progress"));
    expect(pane("issues")).toBeInTheDocument();
    expect(document.querySelector('[data-pane="initiatives"]')).toBeNull();
    screen.getByLabelText("Search").focus();
    await user.keyboard("{Escape}");
    expect(pane("issues")).toBeInTheDocument();
    within(pane("issues")).getByRole("button", { name: "Maximize Issues in progress" }).focus();
    await user.keyboard("{Escape}");
    expect(pane("initiatives")).toBeInTheDocument();
    expect(document.querySelector('[data-pane="issues"]')).toBeNull();
    expect(tab("Issues in progress")).toHaveFocus();
    expect(tab("Initiatives")).toHaveAttribute("aria-selected", "true");
    await user.keyboard("{Escape}");
    expect(pane("initiatives")).toBeInTheDocument();
    expect(tab("Issues in progress")).toHaveFocus();
  });

  it("adds the Glance tabs to a Glance layout saved before them, and keeps them off once taken off", async () => {
    const user = userEvent.setup();
    const first = renderWorkbench({ editing: true });
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    await user.click(toggles().getByRole("button", { name: "Issues in progress" }));
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    await waitFor(() => expect(vi.mocked(first.layouts.saveBucket).mock.lastCall?.[1]).toMatchObject({ preset: "glance", layout: { inspan: { rev: 2, hidden: ["issues", "prs"] } } }));
    const chosen = vi.mocked(first.layouts.saveBucket).mock.lastCall?.[1].layout as { inspan: Record<string, unknown> };
    first.unmount();
    const stored = (layout: unknown) => ({ list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "glance", defaultPreset: "glance", layout: layout as never, updatedAt: null }] })) });

    const kept = renderWorkbench({ layouts: stored(chosen) });
    await kept.emit();
    await waitFor(() => expect(document.querySelector(".bench")).toHaveAttribute("data-preset", "glance"));
    expect(screen.queryAllByRole("tab")).toHaveLength(0);
    expect(pane("initiatives")).toBeInTheDocument();
    kept.unmount();

    const { rev: _rev, ...legacy } = chosen.inspan;
    const old = renderWorkbench({ layouts: stored({ ...chosen, inspan: legacy }) });
    await old.emit();
    await waitFor(() => expect(screen.getAllByRole("tab").map((t) => t.getAttribute("aria-label"))).toEqual(["Initiatives", "Issues in progress", "PRs in progress"]));
    expect(screen.getByRole("tab", { name: "Initiatives" })).toHaveAttribute("aria-selected", "true");
    expect(old.layouts.saveBucket).not.toHaveBeenCalled();
  });

  it("gives a Glance layout saved before the tabs, with Initiatives taken off, the two lists in their own tabs and keeps Initiatives off", async () => {
    const user = userEvent.setup();
    const first = renderWorkbench({ editing: true });
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    for (const name of ["Initiatives", "Issues in progress", "PRs in progress"]) await user.click(toggles().getByRole("button", { name }));
    await waitFor(() => expect(vi.mocked(first.layouts.saveBucket).mock.lastCall?.[1]).toMatchObject({ layout: { inspan: { hidden: ["initiatives", "issues", "prs"] } } }));
    const chosen = vi.mocked(first.layouts.saveBucket).mock.lastCall?.[1].layout as { inspan: Record<string, unknown> };
    first.unmount();
    const { rev: _rev, ...legacy } = chosen.inspan;

    const old = renderWorkbench({ layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "glance", defaultPreset: "glance", layout: { ...chosen, inspan: legacy } as never, updatedAt: null }] })) } });
    await old.emit();
    await waitFor(() => expect(screen.getAllByRole("tab").map((t) => t.getAttribute("aria-label"))).toEqual(["Issues in progress", "PRs in progress"]));
    expect(screen.getByRole("tab", { name: "Issues in progress" })).toHaveAttribute("aria-selected", "true");
    expect(pane("needs")).toBeInTheDocument();
    expect(document.querySelector('[data-pane="initiatives"]')).toBeNull();
    expect(old.layouts.saveBucket).not.toHaveBeenCalled();
  });

  it.each([
    ["Issues in progress", "issues", "PRs in progress", "prs"],
    ["PRs in progress", "prs", "Issues in progress", "issues"],
  ])("adds the other list behind %s in a Glance layout saved before the tabs with Initiatives off, and leaves Needs you in front", async (kept, keptId, other, otherId) => {
    const user = userEvent.setup();
    const first = renderWorkbench({ editing: true });
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    for (const name of ["Initiatives", other]) await user.click(toggles().getByRole("button", { name }));
    await waitFor(() => expect(vi.mocked(first.layouts.saveBucket).mock.lastCall?.[1]).toMatchObject({ layout: { inspan: { hidden: ["initiatives", otherId] } } }));
    type Node = { type: string; data: Node[] | { id: string; views: string[] } };
    const chosen = vi.mocked(first.layouts.saveBucket).mock.lastCall?.[1].layout as { inspan: Record<string, unknown>; grid: { root: Node } };
    first.unmount();
    const groupOf = (node: Node, view: string): string | undefined =>
      Array.isArray(node.data) ? node.data.map((n) => groupOf(n, view)).find(Boolean) : node.data.views.includes(view) ? node.data.id : undefined;
    const needs = groupOf(chosen.grid.root, "needs");
    expect(needs).toBeTruthy();
    const { rev: _rev, ...legacy } = chosen.inspan;

    const old = renderWorkbench({ layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "glance", defaultPreset: "glance", layout: { ...chosen, activeGroup: needs, inspan: legacy } as never, updatedAt: null }] })) } });
    await old.emit();
    await waitFor(() => expect(screen.getAllByRole("tab").map((t) => t.getAttribute("aria-label"))).toEqual([kept, other]));
    expect(screen.getByRole("tab", { name: kept })).toHaveAttribute("aria-selected", "true");
    expect(pane("needs")).toBeInTheDocument();
    expect(pane(keptId)).toBeInTheDocument();
  });

  it.each([
    ["browser storage", () => memoryStorage()],
    ["no browser storage", () => null],
  ])("brings back a preset's own changes after a trip to Glance, and Reset drops them, with %s", async (_, storage) => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({ editing: true, storage: storage() });
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    expect(await savedLayout(layouts)).toMatchObject({ inspan: { hidden: ["prs"] } });
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "glance", layout: null }));
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    expect(pane("issues")).toBeInTheDocument();
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    await waitFor(() => expect(vi.mocked(layouts.saveBucket).mock.lastCall?.[1]).toMatchObject({ preset: "stacked-dispatch", layout: { inspan: { hidden: ["prs"] } } }));
    await user.click(screen.getByRole("button", { name: "Reset" }));
    expect(pane("prs")).toBeInTheDocument();
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "stacked-dispatch", layout: null }));
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    expect(pane("prs")).toBeInTheDocument();
  });

  it("brings the preset a save started from back with its own arrangement", async () => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({ editing: true });
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    expect(await savedLayout(layouts)).toMatchObject({ inspan: { hidden: ["prs"] } });
    await user.selectOptions(screen.getByLabelText("Presets"), "Glance");
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    await user.click(screen.getByRole("button", { name: "Save preset" }));
    await user.type(screen.getByLabelText("Preset name"), "Morning focus{Enter}");
    await waitFor(() => expect(vi.mocked(layouts.saveBucket).mock.lastCall?.[1]).toMatchObject({ preset: expect.stringMatching(/^morning-focus-/), layout: null }));
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    expect(pane("prs")).toBeInTheDocument();
  });

  it("tells a saved preset named like a built-in apart from the built-in", async () => {
    const saved = (id: string, name: string) => ({ id, name, builtin: false, bucket: null, layout: null, updatedAt: "2026-12-01T00:00:00Z" });
    const presets = [...boardLayouts().presets, saved("glance-ab12c", "Glance"), saved("later-x1y2z", "Glance  (saved)"), saved("twin-q7w8e", "glance ")];
    renderWorkbench({ editing: true, layouts: { list: vi.fn(async () => boardLayouts({ presets })) } });
    const picker = screen.getByLabelText("Presets");
    await waitFor(() => expect(within(picker).getByRole("option", { name: "Glance (saved) (saved)" })).toHaveValue("glance-ab12c"));
    expect(within(picker).getByRole("option", { name: "Glance (saved)" })).toHaveValue("later-x1y2z");
    expect(within(picker).getByRole("option", { name: "Glance" })).toHaveValue("glance");
    const labels = within(picker).getAllByRole("option").map((o) => (o.textContent ?? "").trim().replace(/\s+/g, " ").toLowerCase());
    expect(new Set(labels).size).toBe(labels.length);
  });

  it("saves a named preset with the current layout and follows it", async () => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({ editing: true });
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    await user.click(screen.getByRole("button", { name: "Save preset" }));
    await user.type(screen.getByLabelText("Preset name"), "Morning focus{Enter}");
    await waitFor(() => expect(layouts.savePreset).toHaveBeenCalled());
    const [id, save] = vi.mocked(layouts.savePreset).mock.calls[0] ?? [];
    expect(id).toMatch(/^morning-focus-[a-z0-9]{5}$/);
    expect(save).toMatchObject({ name: "Morning focus", layout: { inspan: { hidden: ["prs"] } } });
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: id, layout: null }));
    expect(screen.queryByLabelText("Preset name")).toBeNull();
  });

  it("keeps an edit made while a preset was being saved", async () => {
    const user = userEvent.setup();
    let finish: () => void = () => {};
    const savePreset = vi.fn(
      (id: string, save: { name: string; layout: unknown }) =>
        new Promise<never>((resolve) => {
          finish = () => resolve({ id, name: save.name, builtin: false, bucket: null, layout: save.layout, updatedAt: null } as never);
        }),
    );
    const { layouts } = renderWorkbench({ editing: true, layouts: { savePreset } });
    await user.click(screen.getByRole("button", { name: "Save preset" }));
    await user.type(screen.getByLabelText("Preset name"), "Focus{Enter}");
    await user.click(toggles().getByRole("button", { name: "Initiatives" }));
    await act(async () => finish());
    const id = savePreset.mock.calls[0]?.[0];
    await waitFor(() => expect(vi.mocked(layouts.saveBucket).mock.calls.at(-1)?.[1].preset).toBe(id));
    expect(vi.mocked(layouts.saveBucket).mock.calls.at(-1)?.[1].layout).toMatchObject({ inspan: { hidden: ["initiatives"] } });
  });

  it("keeps a named preset's layout in the first-paint cache when it is chosen", async () => {
    const user = userEvent.setup();
    const layout = { grid: { root: { type: "branch", data: [{ type: "leaf", data: { views: ["needs"] } }] } }, panels: { needs: { id: "needs", contentComponent: "needs" } }, inspan: { schema: 1, hidden: [] } };
    const storage = memoryStorage();
    const { emit, layouts } = renderWorkbench({
      editing: true,
      storage,
      layouts: {
        list: vi.fn(async () =>
          boardLayouts({ presets: [...boardLayouts().presets, { id: "focus-abcde", name: "Focus", builtin: false, bucket: null, layout: layout as never, updatedAt: null }] }),
        ),
      },
    });
    await emit();
    await user.selectOptions(await screen.findByLabelText("Presets"), "Focus");
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenCalledWith("desktop", { preset: "focus-abcde", layout: null }));
    await waitFor(() => expect(JSON.parse(storage.data.get(`${CACHE_PREFIX}desktop`) ?? "null")).toEqual({ preset: "focus-abcde", layout }));
  });

  it("does not offer to close a pane from its tab", async () => {
    const user = userEvent.setup();
    renderWorkbench({ editing: true });
    expect(document.querySelector(".dv-default-tab-action")).toBeNull();
    const tab = document.querySelector<HTMLElement>(".dv-tab");
    if (!tab) throw new Error("no tab");
    tab.focus();
    await user.keyboard("{Delete}{Backspace}");
    expect(screen.getAllByRole("heading", { level: 2 })).toHaveLength(4);
  });

  it("does not let a preset save that finishes after a remount undo a newer edit", async () => {
    const user = userEvent.setup();
    let finish: () => void = () => {};
    const savePreset = vi.fn(
      (id: string, save: { name: string; layout: unknown }) =>
        new Promise<never>((resolve) => {
          finish = () => resolve({ id, name: save.name, builtin: false, bucket: null, layout: save.layout, updatedAt: null } as never);
        }),
    );
    const { layouts, setBucket } = renderWorkbench({ editing: true, layouts: { savePreset } });
    await user.click(screen.getByRole("button", { name: "Save preset" }));
    await user.type(screen.getByLabelText("Preset name"), "Focus{Enter}");
    setBucket("phone");
    setBucket("desktop");
    await user.click(screen.getByRole("button", { name: "Start editing" }));
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenCalled());
    await act(async () => finish());
    await act(async () => {});
    const last = vi.mocked(layouts.saveBucket).mock.calls.at(-1)?.[1];
    expect(last?.preset).toBe("stacked-dispatch");
    expect(last?.layout).toMatchObject({ inspan: { hidden: ["prs"] } });
  });

  it("keeps a preset chosen while a named preset was being saved", async () => {
    const user = userEvent.setup();
    let finish: () => void = () => {};
    const savePreset = vi.fn(
      (id: string, save: { name: string; layout: unknown }) =>
        new Promise<never>((resolve) => {
          finish = () => resolve({ id, name: save.name, builtin: false, bucket: null, layout: save.layout, updatedAt: null } as never);
        }),
    );
    const { layouts } = renderWorkbench({ editing: true, layouts: { savePreset } });
    await user.click(screen.getByRole("button", { name: "Save preset" }));
    await user.type(screen.getByLabelText("Preset name"), "Focus{Enter}");
    await user.selectOptions(screen.getByLabelText("Presets"), "Split Triage");
    await act(async () => finish());
    await act(async () => {});
    expect(vi.mocked(layouts.saveBucket).mock.calls.at(-1)?.[1]).toEqual({ preset: "split-triage", layout: null });
    expect(screen.getByLabelText("Presets")).toHaveValue("split-triage");
  });

  it("paints its own saved layout after a remount that comes before the server's copy", async () => {
    const user = userEvent.setup();
    const list = vi.fn().mockResolvedValueOnce(boardLayouts()).mockImplementation(() => new Promise<never>(() => {}));
    const storage = memoryStorage();
    const { emit, layouts, setBucket } = renderWorkbench({ editing: true, storage, layouts: { list } });
    await emit();
    await waitFor(() => expect(list).toHaveBeenCalledTimes(1));
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenCalled());
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
    setBucket("phone");
    setBucket("desktop");
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
  });

  it("says why a preset was not saved and keeps the form open", async () => {
    const user = userEvent.setup();
    renderWorkbench({
      editing: true,
      layouts: { savePreset: vi.fn(async () => Promise.reject(new ApiError("http", 'a layout preset named "Focus" exists', 409, null))) },
    });
    await user.click(screen.getByRole("button", { name: "Save preset" }));
    await user.type(screen.getByLabelText("Preset name"), "Focus{Enter}");
    expect(await screen.findByText('a layout preset named "Focus" exists')).toHaveAttribute("role", "alert");
    expect(screen.getByLabelText("Preset name")).toHaveAttribute("aria-invalid", "true");
  });

  it("says when a layout change could not be saved", async () => {
    const user = userEvent.setup();
    renderWorkbench({ editing: true, layouts: { saveBucket: vi.fn(async () => Promise.reject(new ApiError("network", "inspan is unreachable", 0, null))) } });
    await user.click(toggles().getByRole("button", { name: "Initiatives" }));
    expect(await screen.findByText("Layout not saved: inspan is unreachable", {}, { timeout: 2000 })).toHaveAttribute("role", "alert");
  });
});

describe("saved layouts", () => {
  it("does not save a border press that moved nothing while the saved layout arrived", async () => {
    const { emit, layouts } = renderWorkbench({
      layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "split-triage", defaultPreset: "glance", layout: null, updatedAt: null }] })) },
    });
    const sash = document.querySelector<HTMLElement>(".dv-sash");
    if (!sash) throw new Error("no sash");
    await act(async () => sash.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientX: 5, clientY: 5 })));
    await emit();
    await waitFor(() => expect(document.querySelector('[data-pane="prs"]')).toBeNull());
    await act(async () => document.dispatchEvent(new MouseEvent("pointerup", { bubbles: true, clientX: 5, clientY: 5 })));
    expect(layouts.saveBucket).not.toHaveBeenCalled();
  });

  it("reports a save that failed while the workbench was away", async () => {
    const user = userEvent.setup();
    let fail: () => void = () => {};
    const saveBucket = vi.fn(
      () =>
        new Promise<never>((_resolve, reject) => {
          fail = () => reject(new ApiError("http", "inspan is restarting", 503, null));
        }),
    );
    const { setBucket } = renderWorkbench({ editing: true, layouts: { saveBucket } });
    await user.click(toggles().getByRole("button", { name: "Initiatives" }));
    setBucket("phone");
    setBucket("desktop");
    await act(async () => fail());
    expect(await screen.findByText("Layout not saved: inspan is restarting")).toHaveAttribute("role", "alert");
    setBucket("phone");
    setBucket("desktop");
    expect(screen.getByText("Layout not saved: inspan is restarting")).toHaveAttribute("role", "alert");
  });

  it("asks the server again after a save fails, so a remount sees what it kept", async () => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({
      editing: true,
      layouts: { saveBucket: vi.fn(async () => Promise.reject(new ApiError("http", "bad layout", 400, null))) },
    });
    await user.click(toggles().getByRole("button", { name: "Initiatives" }));
    await waitFor(() => expect(vi.mocked(layouts.list).mock.calls.length).toBeGreaterThanOrEqual(2));
  });

  it("does not save when a border is clicked without moving", async () => {
    const { layouts } = renderWorkbench();
    const sash = document.querySelector<HTMLElement>(".dv-sash");
    if (!sash) throw new Error("no sash");
    await act(async () => {
      sash.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
      document.dispatchEvent(new MouseEvent("pointerup", { bubbles: true }));
    });
    expect(layouts.saveBucket).not.toHaveBeenCalled();
  });

  async function savedDoc(): Promise<unknown> {
    const user = userEvent.setup();
    const first = renderWorkbench({ editing: true });
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    const layout = await savedLayout(first.layouts);
    first.unmount();
    return layout;
  }

  it("restores the bucket's saved layout from the server", async () => {
    const layout = await savedDoc();
    const { emit } = renderWorkbench({
      layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "stacked-dispatch", defaultPreset: "glance", layout: layout as never, updatedAt: null }] })) },
    });
    expect(pane("prs")).toBeInTheDocument();
    await emit();
    await waitFor(() => expect(document.querySelector('[data-pane="prs"]')).toBeNull());
    expect(pane("needs")).toBeInTheDocument();
  });

  it("paints from the cached layout before the server answers", async () => {
    const layout = await savedDoc();
    const storage = memoryStorage({ [`${CACHE_PREFIX}desktop`]: JSON.stringify({ preset: "stacked-dispatch", layout }) });
    renderWorkbench({ storage, layouts: { list: vi.fn(() => new Promise<never>(() => {})) } });
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    expect(pane("issues")).toBeInTheDocument();
  });

  it("falls back to Stacked Dispatch when the saved layout is unreadable", async () => {
    const broken = { grid: { root: { type: "branch", data: [] } }, panels: { needs: { id: "needs" } }, inspan: { schema: 99, hidden: [] } };
    const storage = memoryStorage({ [`${CACHE_PREFIX}desktop`]: JSON.stringify({ preset: "split-triage", layout: broken }) });
    renderWorkbench({ storage });
    const titles = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(titles).toEqual(["Needs you", "Initiatives", "Issues in progress", "PRs in progress"]);
  });

  it("keeps the server's answer in the first-paint cache", async () => {
    const storage = memoryStorage();
    const { emit } = renderWorkbench({
      storage,
      layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "split-triage", defaultPreset: "glance", layout: null, updatedAt: null }] })) },
    });
    await emit();
    await waitFor(() => expect(storage.data.get(`${CACHE_PREFIX}desktop`)).toBe(JSON.stringify({ preset: "split-triage", layout: null })));
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
  });
});

describe("the default for a bucket with nothing saved", () => {
  const preset = () => document.querySelector(".bench")?.getAttribute("data-preset");
  const unset = (bucket: Bucket) => ({ bucket, active: defaultPresetFor(bucket), defaultPreset: defaultPresetFor(bucket), layout: null, updatedAt: null });

  it.each(["tablet", "desktop", "ultrawide"] as const)("opens an unset %s bucket in Glance and saves nothing until you change it", async (bucket) => {
    const { emit, layouts } = renderWorkbench({ bucket, preset: null });
    expect(preset()).toBe("glance");
    await emit();
    await waitFor(() => expect(layouts.list).toHaveBeenCalled());
    expect(preset()).toBe("glance");
    expect(pane("initiatives")).toBeInTheDocument();
    expect(layouts.saveBucket).not.toHaveBeenCalled();
  });

  it("keeps an unset desktop bucket on Glance through Reset, and Stacked Dispatch is one pick away", async () => {
    const user = userEvent.setup();
    const { emit, layouts } = renderWorkbench({ editing: true, preset: null });
    await emit();
    expect(screen.getByLabelText("Presets")).toHaveValue("glance");
    await user.click(screen.getByRole("button", { name: "Reset" }));
    expect(preset()).toBe("glance");
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "glance", layout: null }));
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    expect(preset()).toBe("stacked-dispatch");
    expect(pane("issues")).toBeInTheDocument();
    expect(pane("prs")).toBeInTheDocument();
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "stacked-dispatch", layout: null }));
  });

  it("brings back an explicit Stacked Dispatch pick after a reload, and Reset keeps it", async () => {
    const user = userEvent.setup();
    const storage = memoryStorage();
    const first = renderWorkbench({ editing: true, preset: null, storage });
    await first.emit();
    await user.selectOptions(screen.getByLabelText("Presets"), "Stacked Dispatch");
    await waitFor(() => expect(first.layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "stacked-dispatch", layout: null }));
    first.unmount();

    const saved = { ...unset("desktop"), active: "stacked-dispatch", updatedAt: "2026-12-03T10:00:00Z" };
    const again = renderWorkbench({ editing: true, preset: null, storage, layouts: { list: vi.fn(async () => boardLayouts({ buckets: [saved] })) } });
    expect(preset()).toBe("stacked-dispatch");
    await again.emit();
    await waitFor(() => expect(again.layouts.list).toHaveBeenCalled());
    expect(preset()).toBe("stacked-dispatch");
    await user.click(screen.getByRole("button", { name: "Reset" }));
    expect(preset()).toBe("stacked-dispatch");
    await waitFor(() => expect(again.layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "stacked-dispatch", layout: null }));
  });

  it("waits for the saved layouts before Reset can save, so a Stacked Dispatch pick this browser never cached stays", async () => {
    const user = userEvent.setup();
    let answer: (layouts: BoardLayouts) => void = () => {};
    const list = vi.fn(() => new Promise<BoardLayouts>((resolve) => (answer = resolve)));
    const { emit, layouts } = renderWorkbench({ editing: true, preset: null, layouts: { list } });
    await emit();
    expect(preset()).toBe("glance");
    expect(screen.getByRole("button", { name: "Reset" })).toBeDisabled();
    await act(async () => answer(boardLayouts({ buckets: [{ ...unset("desktop"), active: "stacked-dispatch", updatedAt: "2026-12-03T10:00:00Z" }] })));
    await waitFor(() => expect(preset()).toBe("stacked-dispatch"));
    await user.click(screen.getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "stacked-dispatch", layout: null }));
    expect(layouts.saveBucket).toHaveBeenCalledTimes(1);
  });

  it("waits for the saved layouts before Reset can save, so an older board's cached Stacked Dispatch never pins an unset bucket", async () => {
    const user = userEvent.setup();
    let answer: (layouts: BoardLayouts) => void = () => {};
    const list = vi.fn(() => new Promise<BoardLayouts>((resolve) => (answer = resolve)));
    const storage = memoryStorage({ [`${CACHE_PREFIX}desktop`]: JSON.stringify({ preset: "stacked-dispatch", layout: null }) });
    const { emit, layouts } = renderWorkbench({ editing: true, preset: null, storage, layouts: { list } });
    await emit();
    expect(preset()).toBe("stacked-dispatch");
    expect(screen.getByRole("button", { name: "Reset" })).toBeDisabled();
    await act(async () => answer(boardLayouts({ buckets: [unset("desktop")] })));
    await waitFor(() => expect(preset()).toBe("glance"));
    await user.click(screen.getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "glance", layout: null }));
    expect(layouts.saveBucket).toHaveBeenCalledTimes(1);
  });

  it("says why Reset waits when the saved layouts did not load, and Try again brings it back", async () => {
    const user = userEvent.setup();
    const saved = { ...unset("desktop"), active: "stacked-dispatch", updatedAt: "2026-12-03T10:00:00Z" };
    const list = vi.fn<() => Promise<BoardLayouts>>().mockRejectedValueOnce(new ApiError("http", "inspan is restarting", 503, null)).mockResolvedValue(boardLayouts({ buckets: [saved] }));
    const { emit, layouts } = renderWorkbench({ editing: true, preset: null, layouts: { list } });
    await emit();
    const bar = within(screen.getByRole("toolbar", { name: "Edit layout" }));
    expect(await bar.findByRole("alert")).toHaveTextContent("Reset waits for the saved layouts, which did not load: inspan is restarting");
    expect(bar.getByRole("button", { name: "Reset" })).toBeDisabled();
    await user.click(bar.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(preset()).toBe("stacked-dispatch"));
    expect(bar.queryByRole("alert")).toBeNull();
    await user.click(bar.getByRole("button", { name: "Reset" }));
    await waitFor(() => expect(layouts.saveBucket).toHaveBeenLastCalledWith("desktop", { preset: "stacked-dispatch", layout: null }));
  });

  it("moves a bucket an older board cached as Stacked Dispatch to Glance once the server says nothing is saved", async () => {
    const storage = memoryStorage({ [`${CACHE_PREFIX}desktop`]: JSON.stringify({ preset: "stacked-dispatch", layout: null }) });
    const { emit, layouts } = renderWorkbench({ preset: null, storage, layouts: { list: vi.fn(async () => boardLayouts({ buckets: [unset("desktop")] })) } });
    expect(preset()).toBe("stacked-dispatch");
    await emit();
    await waitFor(() => expect(preset()).toBe("glance"));
    expect(storage.data.get(`${CACHE_PREFIX}desktop`)).toBe(JSON.stringify({ preset: "glance", layout: null }));
    expect(layouts.saveBucket).not.toHaveBeenCalled();
  });

  it("keeps a Stacked Dispatch layout an older board saved and cached", async () => {
    const user = userEvent.setup();
    const first = renderWorkbench({ editing: true });
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    const layout = await savedLayout(first.layouts);
    first.unmount();
    const storage = memoryStorage({ [`${CACHE_PREFIX}desktop`]: JSON.stringify({ preset: "stacked-dispatch", layout }) });
    const saved = { ...unset("desktop"), active: "stacked-dispatch", layout: layout as never, updatedAt: "2026-12-03T10:00:00Z" };
    const { emit, layouts } = renderWorkbench({ preset: null, storage, layouts: { list: vi.fn(async () => boardLayouts({ buckets: [saved] })) } });
    expect(preset()).toBe("stacked-dispatch");
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    await emit();
    await waitFor(() => expect(layouts.list).toHaveBeenCalled());
    expect(preset()).toBe("stacked-dispatch");
    expect(document.querySelector('[data-pane="prs"]')).toBeNull();
    expect(pane("issues")).toBeInTheDocument();
    expect(layouts.saveBucket).not.toHaveBeenCalled();
  });
});

describe("docking panes from other views", () => {
  const docks = () => within(screen.getByRole("group", { name: "Dock panes from other views" }));

  it("keeps dock panes off the built-in presets and offers them in Edit Layout", async () => {
    const { emit } = renderWorkbench({ dock: true, editing: true });
    await emit();
    const titles = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(titles).toEqual(["Needs you", "Initiatives", "Issues in progress", "PRs in progress"]);
    expect(docks().getAllByRole("button").map((b) => [b.textContent, b.getAttribute("aria-pressed")])).toEqual([
      ["Triage", "false"],
      ["Activity", "false"],
      ["Finished", "false"],
      ["Flow queue", "false"],
      ["Dependency graph", "false"],
      ["Flow runs", "false"],
      ["Launch routing", "false"],
    ]);
  });

  it("docks Activity, Triage and Launch routing and saves them in the layout", async () => {
    const user = userEvent.setup();
    const { layouts } = renderWorkbench({ dock: true, editing: true });
    await user.click(docks().getByRole("button", { name: "Activity" }));
    expect(pane("activity")).toBeInTheDocument();
    await user.click(docks().getByRole("button", { name: "Triage" }));
    await user.click(docks().getByRole("button", { name: "Launch routing" }));
    expect(docks().getByRole("button", { name: "Launch routing" })).toHaveAttribute("aria-pressed", "true");
    const doc = (await savedLayout(layouts)) as { panels: Record<string, unknown>; inspan: { hidden: string[] } };
    expect(Object.keys(doc.panels).sort()).toEqual(["activity", "initiatives", "issues", "needs", "newIssues", "prs", "routing"]);
    expect(doc.inspan.hidden).toEqual([]);

    vi.mocked(layouts.saveBucket).mockClear();
    await user.click(docks().getByRole("button", { name: "Activity" }));
    expect(document.querySelector('[data-pane="activity"]')).toBeNull();
    const after = (await savedLayout(layouts)) as { panels: Record<string, unknown> };
    expect(Object.keys(after.panels)).not.toContain("activity");
  });

  it("brings docked panes back from a saved layout and leaves the rest off", async () => {
    const user = userEvent.setup();
    const first = renderWorkbench({ dock: true, editing: true });
    await user.click(docks().getByRole("button", { name: "Activity" }));
    const layout = await savedLayout(first.layouts);
    first.unmount();
    const { emit } = renderWorkbench({
      dock: true,
      layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "stacked-dispatch", defaultPreset: "glance", layout: layout as never, updatedAt: null }] })) },
    });
    await emit();
    await waitFor(() => expect(document.querySelector('[data-pane="activity"]')).toBeInTheDocument());
    expect(document.querySelector('[data-pane="newIssues"]')).toBeNull();
    expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toContain("Initiatives");
  });

  it("does not dock panes from a layout saved before they could be docked", async () => {
    const user = userEvent.setup();
    const first = renderWorkbench({ editing: true });
    await user.click(toggles().getByRole("button", { name: "PRs in progress" }));
    const layout = await savedLayout(first.layouts);
    first.unmount();
    const { emit } = renderWorkbench({
      dock: true,
      layouts: { list: vi.fn(async () => boardLayouts({ buckets: [{ bucket: "desktop", active: "stacked-dispatch", defaultPreset: "glance", layout: layout as never, updatedAt: null }] })) },
    });
    await emit();
    await waitFor(() => expect(document.querySelector('[data-pane="prs"]')).toBeNull());
    for (const id of ["newIssues", "activity", "finished", "flow", "runs", "routing"]) expect(document.querySelector(`[data-pane="${id}"]`)).toBeNull();
  });

  it("sends a reveal for a pane it does not hold to the app", async () => {
    const user = userEvent.setup();
    const reveal = vi.fn();
    const { emitState } = renderWorkbench({ dock: true, editing: true, reveal });
    await user.click(docks().getByRole("button", { name: "Finished" }));
    await emitState(boardState({ dismissedIssues: [newIssue("n4", "acme/ledger", 3, { dismissed: true })] }));
    await user.click(screen.getByRole("button", { name: "Show 1 dismissed issue" }));
    expect(reveal).toHaveBeenCalledWith("newIssues");
  });

  it("lists a docked pane in the Workspace sidebar", async () => {
    const user = userEvent.setup();
    renderWorkbench({ dock: true, editing: true, sidebar: true });
    const side = within(screen.getByRole("navigation", { name: "Workspace" }));
    expect(side.queryByRole("button", { name: /^Activity/ })).toBeNull();
    await user.click(docks().getByRole("button", { name: "Activity" }));
    expect(side.getByRole("button", { name: /^Activity/ })).toBeInTheDocument();
  });
});

describe("phone tab bar", () => {
  beforeEach(() => stubShowModal());
  const dispatch = () => screen.getByRole("tab", { name: /^Dispatch/ });
  it("shows one pane at a time under a tab bar and saves nothing", async () => {
    const user = userEvent.setup();
    const { emit, layouts } = renderWorkbench({ bucket: "phone" });
    await emit([card(), card({ id: "c2" })]);
    expect(document.querySelector(".dv-dockview")).toBeNull();
    await user.click(dispatch());
    const needs = screen.getByRole("tab", { name: /^Needs you/ });
    expect(needs).toHaveAttribute("aria-selected", "true");
    expect(needs).toHaveAccessibleName(/Needs you, 2/);
    expect(screen.getByRole("tabpanel")).toHaveAttribute("data-pane", "needs");

    await user.click(screen.getByRole("tab", { name: /Issues in progress/ }));
    expect(screen.getByRole("tabpanel")).toHaveAttribute("data-pane", "issues");
    await user.click(dispatch());
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("tab", { name: /PRs in progress/ })).toHaveFocus();
    await user.keyboard("{Home}");
    expect(screen.getByRole("tab", { name: "Glance" })).toHaveFocus();
    await user.keyboard("{Enter}");
    const glance = within(screen.getByRole("tabpanel", { name: "Glance" }));
    expect(glance.getByRole("region", { name: /Needs you/ })).toBe(pane("needs"));
    expect(glance.getByRole("region", { name: /Initiatives/ })).toBe(pane("initiatives"));
    expect(pane("needs").querySelector(".nc-glance")).toHaveTextContent("2 due");
    await user.click(dispatch());
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("tab", { name: /^Needs you/ })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(pane("needs").querySelector(".nc-glance")).toBeNull();
    expect(layouts.saveBucket).not.toHaveBeenCalled();
  });

  it("keeps a reply that was not sent on the Dispatch tab after you leave Needs you", async () => {
    const user = userEvent.setup();
    const { api, emitState } = renderWorkbench({ bucket: "phone" });
    vi.mocked(api.answerCard).mockRejectedValue(new Error("no connection"));
    const board = boardState({ cards: [card()], tree: [] });
    await emitState({ ...board, service: { ...board.service, undoSecs: 0.01 } });
    await user.click(screen.getByRole("button", { name: /^merge, reply to/ }));
    await waitFor(() => expect(dispatch()).toHaveAccessibleName(/1 reply not sent$/));
    await user.click(dispatch());
    await user.click(screen.getByRole("tab", { name: /Issues in progress/ }));
    expect(document.querySelector('[data-pane="needs"]')).toBeNull();
    expect(dispatch()).toHaveAccessibleName("Dispatch, Issues, choose section, 1 reply not sent");
    expect(document.querySelector(".phone-tab-news[data-urgent]")).toBeInTheDocument();
  });

  it("switches to the Needs you tab when a ticket row jumps to its card", async () => {
    const user = userEvent.setup();
    const { emit } = renderWorkbench({ bucket: "phone" });
    await emit([card()], [ticket(12, { thread: "thread-1" })]);
    await user.click(dispatch());
    await user.click(screen.getByRole("tab", { name: /Issues in progress/ }));
    await user.click(screen.getByRole("button", { name: /View the decision for widgets#12 in Needs you/ }));
    expect(screen.getByRole("tabpanel")).toHaveAttribute("data-pane", "needs");
    await waitFor(() => expect(document.querySelector('[data-card="c1"]')).toHaveFocus());
  });
});


describe("SummaryView", () => {
  it("names its signal in a title so the width rail, which hides the word, still says it", () => {
    render(<SummaryView summary={{ count: 0, text: "1 to check", urgency: "blocker" }} />);
    const word = screen.getByText("1 to check");
    expect(word.closest(".pane-signal")).toHaveAttribute("title", "1 to check");
    const css = readFileSync(resolve(__dirname, "workbench.css"), "utf8");
    expect(css).not.toMatch(/\[data-folded="width"\] \.pane-signal-word[^{]*\{ display: none/);
    for (const rule of css.matchAll(/[^{}]*\.pane-signal-word[^{}]*\{[^}]*display: none/g)) expect(rule[0]).toMatch(/:not\(\[data-folded(="width")?\]\)/);
  });

  it("keeps a height-folded header's words in a narrow column, where its body no longer says them", () => {
    const css = readFileSync(resolve(__dirname, "workbench.css"), "utf8");
    for (const rule of css.matchAll(/@container pane \(max-width: \d+px\) \{[^@]*/g))
      for (const hide of rule[0].matchAll(/[^{}]*\.pane-(summary-text|signal-word)[^{}]*\{[^}]*display: none/g)) expect(hide[0]).toMatch(/:not\(\[data-folded(="height")?\]\)/);
  });
});

describe("fitting Needs you around the pointer and focus", () => {
  let stop = () => {};
  afterEach(() => {
    stop();
    vi.restoreAllMocks();
    delete (document as { elementFromPoint?: unknown }).elementFromPoint;
  });

  function fitBench() {
    const root = document.createElement("div");
    root.innerHTML = `<div data-pane="needs"><div class="pane-body"><button type="button">In Needs you</button></div></div><div data-pane="issues"><div class="pane-body"><button type="button">In Issues</button><a href="#t">A link in Issues</a></div></div>`;
    document.body.append(root);
    const fit = vi.fn((): "fitted" => "fitted");
    let fitting: string | null = "needs";
    const layout = { fitting: () => fitting, fit } as unknown as LayoutStore;
    const controller = new WorkbenchController([]);
    const watch = watchFit(root, { width: 800, height: 600 } as DockviewApi, controller, () => layout);
    const frame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));
    const lower = within(root).getByRole("button", { name: "In Issues" });
    stop = () => {
      watch.stop();
      root.remove();
    };
    return { watch, fit, frame, lower, controller, noFit: () => (fitting = null) };
  }

  it("lets go of held space and fits in one step, once the pointer leaves the pane below", async () => {
    const { fit, frame, lower, controller } = fitBench();
    await frame();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    const release = vi.fn(() => expect(fit).not.toHaveBeenCalled());
    controller.releaseWithFit(release);
    await frame();
    await frame();
    expect(release).not.toHaveBeenCalled();
    expect(fit).not.toHaveBeenCalled();
    lower.closest("[data-pane]")!.parentElement!.dispatchEvent(new PointerEvent("pointerleave"));
    await frame();
    expect(release).toHaveBeenCalledTimes(1);
    expect(fit).toHaveBeenCalledTimes(1);
    await frame();
    expect(release).toHaveBeenCalledTimes(1);
  });

  it("lets go of held space with focus left in Needs you, even when the pane is scrolled", async () => {
    const { watch, fit, frame, controller } = fitBench();
    await frame();
    const focused = screen.getByRole("button", { name: "In Needs you" });
    focused.closest(".pane-body")!.scrollTop = 40;
    focused.focus();
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
    const release = vi.fn();
    controller.releaseWithFit(release);
    await frame();
    expect(release).toHaveBeenCalledTimes(1);
    expect(fit).toHaveBeenCalledTimes(1);
  });

  it("keeps held space while the pointer is back in Needs you", async () => {
    const { frame, controller } = fitBench();
    await frame();
    screen.getByRole("button", { name: "In Needs you" }).dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 40 }));
    const release = vi.fn();
    const withdraw = controller.releaseWithFit(release);
    await frame();
    expect(release).not.toHaveBeenCalled();
    withdraw();
    screen.getByRole("button", { name: "In Needs you" }).closest("[data-pane]")!.parentElement!.dispatchEvent(new PointerEvent("pointerleave"));
    await frame();
    expect(release).not.toHaveBeenCalled();
  });

  it("lets go of held space under the pointer when the pane no longer fits its cards", async () => {
    const { frame, lower, controller, noFit, fit } = fitBench();
    await frame();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    const release = vi.fn();
    controller.releaseWithFit(release);
    await frame();
    expect(controller.fits("needs")).toBe(true);
    expect(controller.fits("issues")).toBe(false);
    expect(release).not.toHaveBeenCalled();
    noFit();
    fit.mockClear();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 401 }));
    await frame();
    expect(controller.fits("needs")).toBe(false);
    expect(release).toHaveBeenCalledTimes(1);
    expect(fit).not.toHaveBeenCalled();
  });

  it("lets go of held space when the workbench stops fitting panes", async () => {
    const { watch, frame, lower, controller } = fitBench();
    await frame();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    const release = vi.fn();
    controller.releaseWithFit(release);
    watch.stop();
    expect(release).toHaveBeenCalledTimes(1);
    expect(controller.fits("needs")).toBe(false);
  });

  const blurWindow = () => {
    vi.spyOn(document, "hasFocus").mockReturnValue(false);
    window.dispatchEvent(new Event("blur"));
  };

  it("fits arriving asks once the window loses focus with focus left in a pane below", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    lower.focus();
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
    blurWindow();
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    window.dispatchEvent(new Event("focus"));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
  });

  it("fits arriving asks once the window loses focus with the pointer left on a pane below", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    lower.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
    blurWindow();
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
    fit.mockClear();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
  });

  it("fits arriving asks when a pane below slides under a still pointer while the window is unfocused", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    blurWindow();
    lower.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
  });

  it("fits arriving asks once Needs you slides under a still pointer that last moved on a pane below", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    blurWindow();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
    within(lower.ownerDocument.body).getByRole("button", { name: "In Needs you" }).dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientY: 400 }));
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
  });

  it("keeps a pane below still when a live update puts a new control under the pointer that moved there while the window is unfocused", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    blurWindow();
    lower.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    within(lower.ownerDocument.body).getByText("A link in Issues").dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
  });

  it("keeps a pane below still when a live update replaces the control under the pointer that moved there while the window is unfocused", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    blurWindow();
    const link = within(lower.ownerDocument.body).getByText("A link in Issues");
    link.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientY: 400 }));
    const note = lower.ownerDocument.createElement("span");
    link.replaceWith(note);
    note.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
  });

  it("keeps a pane below still when the control under a still pointer is replaced and the fit runs before any pointerover", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    blurWindow();
    const link = within(lower.ownerDocument.body).getByText("A link in Issues");
    link.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: 20, clientY: 400 }));
    const note = lower.ownerDocument.createElement("span");
    link.replaceWith(note);
    const hit = vi.fn((x: number, y: number): Element | null => (x === 20 && y === 400 ? note : null));
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: hit });
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
  });

  it("fits arriving asks when the control under a still pointer is replaced and Needs you now lies under it", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    blurWindow();
    const link = within(lower.ownerDocument.body).getByText("A link in Issues");
    link.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: 20, clientY: 400 }));
    link.remove();
    const needs = within(lower.ownerDocument.body).getByRole("button", { name: "In Needs you" });
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => needs });
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
  });

  it("fits arriving asks once the tab is hidden with the pointer left on a pane below", async () => {
    const { watch, fit, frame, lower } = fitBench();
    await frame();
    lower.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientY: 400 }));
    fit.mockClear();
    watch.request();
    await frame();
    expect(fit).not.toHaveBeenCalled();
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    await frame();
    expect(fit).toHaveBeenCalledTimes(1);
  });
});
