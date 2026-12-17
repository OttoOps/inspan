import { act, fireEvent, screen, within } from "@testing-library/react";
import { flushSync } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { IssueReply } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { IssueCover } from "../api/generated/IssueCover";
import type { TriageRoute } from "../api/generated/TriageRoute";
import { ApiError } from "../api/errors";
import { FilterProvider, useFilterState } from "../filter/FilterProvider";
import { PaneNavContext } from "../layout/nav";
import { boardState, flowView, newIssue } from "../test/fixtures";
import { mountPane, NOW, ticket } from "../test/tickets";
import { PRESS_MS } from "../shell/RowMenu";
import { stamp } from "../shell/time";
import { flashMs, NewIssues, useNewIssuesSummary } from "./NewIssues";
import { CardGo } from "./RefChip";

function Summary() {
  const s = useNewIssuesSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text}`}</p>;
}

const cover: IssueCover = {
  kind: "pr",
  ticket: "widgets#22",
  ticketThread: "th-22",
  worker: "widgets#22 PR 1/1",
  thread: "w-22",
  link: null,
  status: "running",
  pr: { url: "https://github.com/acme/widgets/pull/90", number: 90, state: "open" },
};

function issues(over: Partial<BoardState> = {}): BoardState {
  const s = boardState({
    newIssues: [
      newIssue("n1", "acme/widgets", 21, { title: "Add retry", at: "2026-12-01T10:20:00Z" }),
      newIssue("n2", "acme/widgets", 22, { title: "Wire export", at: "2026-12-01T10:10:00Z", thread: "th-b", threadTitle: "Export work", threadLink: null, coveredBy: [cover] }),
      newIssue("n3", "acme/gizmo", 7, { title: "Document gizmo", at: "2026-12-01T09:00:00Z" }),
    ],
    dismissedIssues: [newIssue("n4", "acme/ledger", 3, { title: "Ledger cleanup", dismissed: true, dismissedAt: "2026-12-01T10:25:00Z" })],
    ...over,
  });
  return { ...s, counts: { ...s.counts, newIssues: s.newIssues.filter((i) => i.disposition === "triage").length, ...over.counts } };
}

const mount = (state: BoardState, newIssueReply?: (id: string, step: string) => Promise<IssueReply>) =>
  mountPane(
    <>
      <Summary />
      <div className="pane-body">
        <NewIssues />
      </div>
    </>,
    state,
    newIssueReply ? { api: { newIssue: vi.fn(newIssueReply) } } : {},
  );

const row = (id: string) => document.querySelector<HTMLElement>(`.ni-row[data-key="${id}"]`)!;
const paneRoot = () => document.querySelector<HTMLElement>(".ni-pane")!;
const heads = () => [...document.querySelectorAll<HTMLElement>(".ni-hd-t")].map((h) => h.textContent);
const status = () => document.querySelector<HTMLElement>(".ni-pane > [role=status]")!.textContent;
const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

describe("New issues pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    localStorage.clear();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("groups by repository, filing thread or newest and remembers the choice", async () => {
    const { user } = await mount(issues());
    expect(heads()).toEqual(["acme/widgets", "acme/gizmo"]);
    expect(screen.getByRole("listitem", { name: "acme/widgets, 2 issues" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Filing thread" }));
    expect(heads()).toEqual(["Fix flaky sync", "Export work"]);
    expect(status()).toBe("New issues grouped by filing thread.");
    await user.click(screen.getByRole("button", { name: "Newest" }));
    expect(heads()).toEqual([]);
    expect([...document.querySelectorAll(".ni-row")].map((r) => r.getAttribute("data-key"))).toEqual(["n1", "n2", "n3"]);
    expect(localStorage.getItem("t3board.newBy")).toBe("newest");
  });

  it("shows each row's label, title, age, filing thread and cover", async () => {
    await mount(issues());
    const r = within(row("n1"));
    expect(r.getByRole("link", { name: "Open issue widgets#21 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/21");
    expect(r.getByRole("button", { name: "Inspect widgets#21: Add retry" })).toBeInTheDocument();
    expect(row("n1")).toHaveTextContent("filed 10m");
    expect(row("n1").querySelector(".ni-when .num")).toHaveAttribute("title", stamp(issues().newIssues[0]!.at));
    expect(r.getByRole("link", { name: "Open the thread that filed widgets#21" })).toHaveTextContent("Fix flaky sync");
    expect(row("n2")).toHaveAttribute("data-covered");
    expect(row("n2")).toHaveTextContent("Export work");
    expect(within(row("n2")).queryByRole("link", { name: /filed/ })).toBeNull();
    expect(within(row("n2")).getByRole("link", { name: "PR #90 is open from widgets#22 PR 1/1" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
    expect(screen.getByTestId("summary")).toHaveTextContent("3 3 to triage");
  });

  it("launches, dismisses and reports a failed launch", async () => {
    const reply = vi.fn(async (_id: string, step: string) => (step === "launch" && _id === "n2" ? { ok: false, error: "cap reached", card: "c7" } : { ok: true }));
    const { user, api } = await mount(issues(), reply);
    await user.click(screen.getByRole("button", { name: "Launch a ticket for widgets#21" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n1", "launch");
    expect(status()).toBe("Launched widgets#21.");
    await user.click(screen.getByRole("button", { name: "Dismiss gizmo#7" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n3", "dismiss");
    expect(status()).toBe("Dismissed gizmo#7.");
    const anyway = screen.getByRole("button", { name: /^Launch another ticket for widgets#22/ });
    expect(anyway).toHaveTextContent("Launch anyway");
    await user.click(anyway);
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("cap reached (card c7)");
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(anyway);
  });

  it("marks a button busy while its action runs and until the board catches up", async () => {
    let done: (v: IssueReply) => void = () => {};
    const { user, api, emit } = await mount(issues(), () => new Promise<IssueReply>((r) => (done = r)));
    const go = screen.getByRole("button", { name: "Launch a ticket for widgets#21" });
    await user.click(go);
    expect(go).toHaveAttribute("aria-disabled", "true");
    expect(go).toHaveTextContent("Launching...");
    await user.click(go);
    expect(api.newIssue).toHaveBeenCalledTimes(1);
    await act(async () => done({ ok: true }));
    expect(go).toHaveAttribute("aria-disabled", "true");
    await user.click(go);
    expect(api.newIssue).toHaveBeenCalledTimes(1);
    await emit(issues());
    expect(go).toHaveAttribute("aria-disabled", "true");
    const [n1, ...rest] = issues().newIssues;
    await emit(issues({ newIssues: [{ ...n1!, coveredBy: [cover] }, ...rest] }));
    expect(go).not.toHaveAttribute("aria-disabled");
    expect(go).toHaveTextContent(/^Launch$/);
    fireEvent.pointerLeave(paneRoot());
    await act(async () => go.blur());
    await settle();
    expect(within(row("n1")).getByRole("button", { name: /^Launch another ticket/ })).toHaveTextContent("Launch anyway");
  });

  it("flips to the dismissed list, restores from it, and flips back when it empties", async () => {
    const { user, api, emit } = await mount(issues());
    await user.click(screen.getByRole("button", { name: "Show 1 dismissed issues" }));
    expect(screen.getByRole("list", { name: "Dismissed issues" })).toBeInTheDocument();
    expect(row("n4")).toHaveTextContent("dismissed 5m");
    expect(within(row("n4")).queryByRole("button", { name: /^Launch/ })).toBeNull();
    expect(screen.getByTestId("summary")).toHaveTextContent("1 1 dismissed");
    await user.click(screen.getByRole("button", { name: "Restore ledger#3" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n4", "restore");
    const flip = screen.getByRole("button", { name: "Show new issues" });
    flip.focus();
    await emit(issues({ dismissedIssues: [] }));
    expect(screen.getByRole("list", { name: "Dismissed issues" })).toBeInTheDocument();
    expect(row("n4")).toHaveAttribute("data-gone");
    fireEvent.pointerLeave(paneRoot());
    await act(async () => flip.blur());
    await settle();
    expect(screen.getByRole("list", { name: "New issues" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Show .*dismissed/ })).toBeNull();
    expect(document.activeElement).toHaveAttribute("aria-pressed", "true");
  });

  it("says when nothing is new and offers the dismissed list", async () => {
    const { user } = await mount(issues({ newIssues: [] }));
    expect(screen.getByText("No new issues.")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None new");
    await user.click(document.querySelector<HTMLElement>(".ni-empty .ni-route")!);
    expect(row("n4")).toBeInTheDocument();
  });

  it("holds the rows while focus is in the pane and keeps a placeholder for a row that left", async () => {
    const { user, emit } = await mount(issues());
    await user.click(within(row("n1")).getByRole("button", { name: "Dismiss widgets#21" }));
    await settle();
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z" });
    await emit(issues({ newIssues: [newer, ...issues().newIssues.slice(1)] }));
    expect(row("n9")).toBeNull();
    expect(row("n1")).toHaveAttribute("data-gone");
    expect(row("n1")).toHaveTextContent("widgets#21 dismissed");
    expect(document.activeElement).toBe(row("n1"));
    fireEvent.pointerLeave(paneRoot());
    expect(row("n1")).toHaveAttribute("data-gone");
    await act(async () => row("n1").blur());
    await settle();
    expect(row("n1")).toBeNull();
    expect(row("n9")).toBeInTheDocument();
  });

  it("holds the row order while the pointer is over the list, so a click lands on the row it aimed at", async () => {
    const { user, emit, api } = await mount(issues());
    const list = screen.getByRole("list", { name: "New issues" });
    fireEvent.pointerEnter(paneRoot());
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z" });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    expect([...document.querySelectorAll(".ni-row")].map((r) => r.getAttribute("data-key"))).toEqual(["n1", "n2", "n3"]);
    expect(list).toHaveAttribute("data-held");
    await user.click(within(row("n1")).getByRole("button", { name: "Dismiss widgets#21" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n1", "dismiss");
    fireEvent.pointerLeave(paneRoot());
    await act(async () => (document.activeElement as HTMLElement | null)?.blur());
    await settle();
    expect(row("n9")).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "New issues" })).not.toHaveAttribute("data-held");
  });

  it("holds an arrival behind an N new button while focus is in the pane", async () => {
    const { user, emit } = await mount(issues());
    screen.getByRole("button", { name: "Repository" }).focus();
    await settle();
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z" });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    expect(row("n9")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show 1 new in New issues" }));
    expect(row("n9")).toBeInTheDocument();
    expect(row("n9")).toHaveAttribute("data-arrive");
    expect(screen.queryByRole("button", { name: /^Show 1 new/ })).toBeNull();
    expect(document.activeElement).toBe(document.querySelector(".ni-row:not([data-gone]) .ni-t"));
  });

  it("closes the menu when its items change and returns focus to the row", async () => {
    const { emit } = await mount(issues());
    const title = row("n2").querySelector<HTMLElement>(".ni-t")!;
    title.focus();
    fireEvent.keyDown(title, { key: "F10", shiftKey: true });
    const menu = screen.getByRole("menu", { name: "Actions for widgets#22" });
    expect(within(menu).queryByRole("menuitem", { name: /filing thread/ })).toBeNull();
    const [n1, n2, n3] = issues().newIssues;
    await emit(issues({ newIssues: [n1!, { ...n2!, threadLink: "https://app.t3.codes/threads/p/th-b" }, n3!] }));
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(title);
  });

  it("lets focus move to another row when a live update lands mid-move", async () => {
    const { push } = await mount(issues());
    const from = row("n1").querySelector<HTMLElement>(".ni-t")!;
    const to = row("n3").querySelector<HTMLElement>(".ni-t")!;
    act(() => from.focus());
    const landed: Element[] = [];
    const onIn = (e: FocusEvent) => landed.push(e.target as Element);
    const onOut = () => flushSync(() => push(issues({ rev: 2 })));
    document.addEventListener("focusin", onIn, true);
    window.addEventListener("focusout", onOut, { once: true });
    act(() => to.focus());
    document.removeEventListener("focusin", onIn, true);
    expect(landed).toEqual([to]);
    expect(to).toHaveFocus();
  });

  it("keeps focus on the row when the N new button it is moving to goes away mid-move", async () => {
    const { push, emit } = await mount(issues());
    const from = row("n1").querySelector<HTMLElement>(".ni-t")!;
    act(() => from.focus());
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z" });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    const more = screen.getByRole("button", { name: "Show 1 new in New issues" });
    const landed: Element[] = [];
    const onIn = (e: FocusEvent) => landed.push(e.target as Element);
    const onOut = () => flushSync(() => push(issues({ rev: 3 })));
    document.addEventListener("focusin", onIn, true);
    window.addEventListener("focusout", onOut, { once: true });
    act(() => more.focus());
    document.removeEventListener("focusin", onIn, true);
    expect(more).toHaveAttribute("data-off");
    expect(landed[0]).toBe(row("n1").querySelector(".ni-t"));
  });

  it("moves focus to a live row when the menu's issue leaves", async () => {
    const { emit } = await mount(issues());
    fireEvent.contextMenu(row("n1").querySelector(".ni-when")!);
    expect(document.activeElement).toHaveTextContent("Inspect");
    await emit(issues({ newIssues: issues().newIssues.slice(1) }));
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(document.querySelector(".ni-row:not([data-gone]) .ni-t"));
  });

  it("reserves the N new slot so its arrival does not move the toolbar", async () => {
    await mount(issues());
    const slot = document.querySelector(".ni-more")!;
    expect(slot).toHaveAttribute("data-off");
    expect(slot).toHaveAttribute("aria-hidden", "true");
    expect(slot).toHaveAttribute("tabindex", "-1");
  });

  it("tints an arriving row for a few seconds, but not the rows already there", async () => {
    const { emit } = await mount(issues());
    expect(document.querySelectorAll(".ni-row[data-arrive]")).toHaveLength(0);
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z" });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    expect(row("n9")).toHaveAttribute("data-arrive");
    expect(row("n1")).not.toHaveAttribute("data-arrive");
    await act(() => vi.advanceTimersByTimeAsync(flashMs()));
    expect(row("n9")).not.toHaveAttribute("data-arrive");
  });

  it("keeps menu focus on an action whose label changes while the menu is open", async () => {
    const { user, emit } = await mount(issues());
    fireEvent.contextMenu(row("n1").querySelector(".ni-when")!);
    await user.keyboard("l");
    expect(document.activeElement).toHaveTextContent("Launch");
    const [n1, ...rest] = issues().newIssues;
    await emit(issues({ newIssues: [{ ...n1!, coveredBy: [cover] }, ...rest] }));
    expect(document.activeElement).toHaveTextContent("Launch anyway");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("inspects a row from its title or a click on the row", async () => {
    const { user, inspected } = await mount(issues());
    await user.click(within(row("n1")).getByRole("button", { name: /^Inspect widgets#21/ }));
    await user.click(row("n3").querySelector(".ni-when")!);
    expect(inspected).toEqual([
      { kind: "new", key: "n1" },
      { kind: "new", key: "n3" },
    ]);
  });

  it("inspects the covering ticket when it is on the board", async () => {
    const { user, inspected } = await mount(issues({ tree: [ticket(22)] }));
    await user.click(screen.getByRole("button", { name: "PR #90 is open from widgets#22 PR 1/1. Inspect it before launching widgets#22" }));
    expect(inspected).toEqual([{ kind: "ticket", key: "th-22", worker: "w-22" }]);
  });

  describe("context menu", () => {
    it("opens on a touch long press, swallows the click after it, and not when the finger moves", async () => {
      const { inspected } = await mount(issues());
      const when = row("n1").querySelector(".ni-when")!;
      fireEvent.pointerDown(when, { pointerType: "touch", clientX: 40, clientY: 50 });
      await act(() => vi.advanceTimersByTimeAsync(PRESS_MS - 50));
      expect(screen.queryByRole("menu")).toBeNull();
      await act(() => vi.advanceTimersByTimeAsync(60));
      expect(screen.getByRole("menu", { name: "Actions for widgets#21" })).toBeInTheDocument();
      fireEvent.pointerUp(when, { pointerType: "touch" });
      fireEvent.click(when, { detail: 1 });
      expect(inspected).toEqual([]);
      expect(screen.getByRole("menu")).toBeInTheDocument();

      fireEvent.keyDown(document.activeElement!, { key: "Escape" });
      fireEvent.pointerDown(when, { pointerType: "touch", clientX: 40, clientY: 50 });
      fireEvent.pointerMove(when, { pointerType: "touch", clientX: 40, clientY: 70 });
      await act(() => vi.advanceTimersByTimeAsync(PRESS_MS + 50));
      expect(screen.queryByRole("menu")).toBeNull();
      fireEvent.click(when, { detail: 1 });
      expect(inspected).toEqual([{ kind: "new", key: "n1" }]);

      fireEvent.pointerDown(when, { pointerType: "mouse", clientX: 40, clientY: 50 });
      await act(() => vi.advanceTimersByTimeAsync(PRESS_MS + 50));
      expect(screen.queryByRole("menu")).toBeNull();
    });

    it("opens on right click with every action and runs them", async () => {
      const { user, api, inspected } = await mount(issues());
      fireEvent.contextMenu(row("n1").querySelector(".ni-when")!, { clientX: 40, clientY: 50 });
      const menu = screen.getByRole("menu", { name: "Actions for widgets#21" });
      expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open on GitHub", "Open filing thread", "Launch", "Dismiss", "Copy reference"]);
      expect(within(menu).getAllByRole("separator")).toHaveLength(2);
      expect(document.activeElement).toHaveTextContent("Inspect");
      await user.click(within(menu).getByRole("menuitem", { name: "Launch a ticket for widgets#21" }));
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("n1", "launch");
      expect(screen.queryByRole("menu")).toBeNull();

      fireEvent.contextMenu(row("n1").querySelector(".ni-when")!);
      await user.click(screen.getByRole("menuitem", { name: "Dismiss widgets#21" }));
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("n1", "dismiss");

      fireEvent.contextMenu(row("n3").querySelector(".ni-when")!);
      await user.click(screen.getByRole("menuitem", { name: "Inspect gizmo#7" }));
      expect(inspected).toEqual([{ kind: "new", key: "n3" }]);
    });

    it("opens from the keyboard, moves with arrows and letters, and Escape returns focus", async () => {
      const { user } = await mount(issues());
      const title = row("n2").querySelector<HTMLElement>(".ni-t")!;
      title.focus();
      await user.keyboard("{Shift>}{F10}{/Shift}");
      const menu = screen.getByRole("menu", { name: "Actions for widgets#22" });
      expect(within(menu).queryByRole("menuitem", { name: /filing thread/ })).toBeNull();
      expect(within(menu).getByRole("menuitem", { name: /^Launch another ticket/ })).toHaveTextContent("Launch anyway");
      await user.keyboard("{ArrowDown}");
      expect(document.activeElement).toHaveTextContent("Open on GitHub");
      await user.keyboard("{End}");
      expect(document.activeElement).toHaveTextContent("Copy reference");
      await user.keyboard("{ArrowDown}");
      expect(document.activeElement).toHaveTextContent("Inspect");
      await user.keyboard("d");
      expect(document.activeElement).toHaveTextContent("Dismiss");
      await user.keyboard("{Escape}");
      expect(screen.queryByRole("menu")).toBeNull();
      expect(document.activeElement).toBe(title);

      fireEvent.contextMenu(row("n1").querySelector(".ni-when")!);
      expect(screen.getByRole("menu", { name: "Actions for widgets#21" })).toBeInTheDocument();
      await user.keyboard("{Escape}");
      expect(document.activeElement).toBe(within(row("n1")).getByRole("link", { name: "Open issue widgets#21 on GitHub" }));
    });

    it("copies the reference", async () => {
      const { user } = await mount(issues());
      const writeText = vi.fn(async () => {});
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
      fireEvent.contextMenu(row("n3").querySelector(".ni-when")!);
      await user.click(screen.getByRole("menuitem", { name: "Copy reference acme/gizmo#7" }));
      await settle();
      expect(writeText).toHaveBeenCalledWith("acme/gizmo#7");
      expect(status()).toBe("Copied acme/gizmo#7.");
    });

    it("keeps its actions current while it is open", async () => {
      let fail: (e: Error) => void = () => {};
      const { user } = await mount(issues(), () => new Promise<IssueReply>((_, r) => (fail = r)));
      await user.click(screen.getByRole("button", { name: "Launch a ticket for widgets#21" }));
      fireEvent.contextMenu(row("n1").querySelector(".ni-when")!);
      expect(screen.getByRole("menuitem", { name: "Launch a ticket for widgets#21" })).toHaveAttribute("aria-disabled", "true");
      await act(async () => fail(new Error("cap reached")));
      expect(screen.getByRole("menuitem", { name: "Launch a ticket for widgets#21" })).not.toHaveAttribute("aria-disabled");
    });

    it("closes when its row leaves the list", async () => {
      const { emit } = await mount(issues());
      fireEvent.contextMenu(row("n3").querySelector(".ni-when")!);
      expect(screen.getByRole("menu")).toBeInTheDocument();
      await emit(issues({ newIssues: issues().newIssues.slice(0, 2) }));
      expect(screen.queryByRole("menu")).toBeNull();
    });

    it("disables an action that is running", async () => {
      const { user } = await mount(issues(), () => new Promise<IssueReply>(() => {}));
      await user.click(screen.getByRole("button", { name: "Dismiss gizmo#7" }));
      fireEvent.contextMenu(row("n3").querySelector(".ni-when")!);
      const item = screen.getByRole("menuitem", { name: "Dismiss gizmo#7" });
      expect(item).toHaveAttribute("aria-disabled", "true");
      await user.click(item);
      expect(screen.getByRole("menu")).toBeInTheDocument();
    });
  });

  describe("by disposition", () => {
    const route = (over: Partial<TriageRoute>): TriageRoute => ({ kind: "pr", label: "PR #90", url: null, thread: null, link: null, id: null, ...over });
    const routedTo = (id: string, n: number, r: Partial<TriageRoute>, why: string) =>
      newIssue(id, "acme/widgets", n, { title: `Routed ${n}`, at: `2026-12-01T07:${String(n).padStart(2, "0")}:00Z`, disposition: "routed", reason: r.kind === "queue" ? "queued" : (r.kind ?? "pr"), why, route: route(r) });
    const handled = (over: Partial<BoardState> = {}) =>
      issues({
        newIssues: [
          newIssue("n1", "acme/widgets", 21, { title: "Add retry", at: "2026-12-01T10:20:00Z", reason: "open", why: "Open on GitHub, and nothing on the board covers it." }),
          routedTo("n2", 22, { label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-22" }, "PR #90 is open in worker widgets#22 PR 1/1 under widgets#22."),
          newIssue("n3", "acme/gizmo", 7, { title: "Document gizmo", at: "2026-12-01T09:00:00Z", disposition: "closed", reason: "closed", why: "Closed on GitHub." }),
          newIssue("n5", "acme/gizmo", 8, { title: "Reopened bug", at: "2026-12-01T08:00:00Z", reason: "reopened", why: "Reopened on GitHub after a close, and nothing on the board covers it." }),
        ],
        ...over,
      });
    const shown = () => [...document.querySelectorAll<HTMLElement>(".ni-row")].map((r) => r.dataset.key);
    const seg = (name: RegExp) => within(screen.getByRole("group", { name: "Which new issues" })).getByRole("button", { name });

    it("counts only the issues to triage and filters the rest by disposition", async () => {
      const { user } = await mount(handled());
      expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to triage");
      expect(shown()).toEqual(["n5", "n1"]);
      expect(seg(/^To triage/)).toHaveAttribute("aria-pressed", "true");
      expect(seg(/^To triage/)).toHaveAccessibleName("To triage, 2 issues");
      expect(seg(/^To triage/)).toHaveTextContent("To triage2");
      expect(seg(/^Routed/)).toHaveAccessibleName("Routed, 1 issue");
      expect(seg(/^Routed/)).toHaveTextContent("Routed1");
      expect(seg(/^Closed/)).toHaveAccessibleName("Closed, 1 issue");
      expect(seg(/^All/)).toHaveAccessibleName("All, 4 issues");
      expect(row("n1").querySelector(".ni-why")).toBeNull();
      expect(row("n5").querySelector(".ni-why")).toHaveTextContent("Reopened on GitHub after a close, and nothing on the board covers it.");
      expect(within(row("n5")).getByRole("button", { name: "Launch a ticket for gizmo#8" })).toHaveTextContent("Launch");

      await user.click(seg(/^Routed/));
      expect(status()).toBe("Showing routed new issues.");
      expect(shown()).toEqual(["n2"]);
      expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to triage");
      expect(row("n2")).toHaveAttribute("data-disposition", "routed");
      expect(row("n2").querySelector(".ni-why")).toHaveTextContent("PR #90 is open in worker widgets#22 PR 1/1 under widgets#22.");
      const pr = within(row("n2")).getByRole("link", { name: "Follow widgets#22 in PR #90 on GitHub" });
      expect(pr).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
      expect(pr).toHaveTextContent("Open PR #90");
      expect(within(row("n2")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n2")).getByRole("button", { name: "Dismiss widgets#22" })).toBeInTheDocument();

      await user.click(seg(/^Closed/));
      expect(shown()).toEqual(["n3"]);
      expect(row("n3").querySelector(".ni-why")).toHaveTextContent("Closed on GitHub.");
      expect(within(row("n3")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n3")).getAllByRole("button").map((b) => b.textContent)).toEqual(["Document gizmo", "Dismiss"]);

      await user.click(seg(/^All/));
      expect(shown()).toEqual(["n3", "n5", "n1", "n2"]);
      expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to triage");
    });

    it("says when nothing waits for triage while routed issues remain", async () => {
      await mount(handled({ newIssues: handled().newIssues.filter((i) => i.disposition !== "triage") }));
      expect(screen.getByText("Nothing to triage.")).toBeInTheDocument();
      expect(screen.getByTestId("summary")).toHaveTextContent("0 None to triage");
      expect(seg(/^Routed/)).toHaveAccessibleName("Routed, 1 issue");
    });

    it("puts the route before Dismiss in a routed row's menu and Launch anyway after it", async () => {
      const { user, api } = await mount(handled());
      await user.click(seg(/^All/));
      fireEvent.contextMenu(row("n2").querySelector(".ni-when")!, { clientX: 40, clientY: 50 });
      const menu = screen.getByRole("menu", { name: "Actions for widgets#22" });
      expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open on GitHub", "Open filing thread", "Open PR #90", "Dismiss", "Launch anyway", "Copy reference"]);
      expect(within(menu).getByRole("menuitem", { name: "Follow widgets#22 in PR #90 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
      await user.click(within(menu).getByRole("menuitem", { name: /^Launch another ticket for widgets#22, already routed/ }));
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("n2", "launch");

      fireEvent.contextMenu(row("n3").querySelector(".ni-when")!, { clientX: 40, clientY: 50 });
      expect(within(screen.getByRole("menu", { name: "Actions for gizmo#7" })).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open on GitHub", "Open filing thread", "Dismiss", "Launch anyway", "Copy reference"]);
    });

    it("retires a held row's Launch or route when its issue changes while the pointer is over the list", async () => {
      const { user, emit, api } = await mount(handled());
      fireEvent.pointerEnter(paneRoot());
      const moved = handled().newIssues.map((i) =>
        i.id === "n5" ? { ...i, disposition: "routed" as const, reason: "card" as const, why: "Card b7 in Needs you asks about it.", route: route({ kind: "card", label: "gizmo#8", id: "b7" }) } : i,
      );
      await emit(handled({ newIssues: moved }));
      expect(shown()).toEqual(["n5", "n1"]);
      expect(row("n5")).toHaveAttribute("data-gone");
      expect(row("n5")).toHaveTextContent("gizmo#8 routed");
      expect(within(row("n5")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(seg(/^To triage/)).toHaveTextContent("To triage2");

      await user.click(seg(/^All/));
      const closed = moved.map((i) =>
        i.id === "n1"
          ? { ...i, disposition: "closed" as const, reason: "closed" as const, why: "Closed on GitHub." }
          : i.id === "n2"
            ? { ...i, route: route({ label: "PR #91", url: "https://github.com/acme/widgets/pull/91" }), why: "PR #91 is open." }
            : i,
      );
      await emit(handled({ newIssues: closed }));
      expect(shown()).toEqual(["n3", "n5", "n1", "n2"]);
      expect(row("n1")).toHaveAttribute("data-stale");
      const launch = within(row("n1")).getByRole("button", { name: /^Launch a ticket for widgets#21\. It changed/ });
      expect(launch).toHaveAttribute("aria-disabled", "true");
      await user.click(launch);
      expect(api.newIssue).not.toHaveBeenCalled();
      expect(row("n2")).toHaveAttribute("data-stale");
      const old = within(row("n2")).getByRole("link", { name: /^Follow widgets#22 in PR #90 on GitHub\. It changed/ });
      expect(old).toHaveAttribute("aria-disabled", "true");
      expect(old).not.toHaveAttribute("href");

      fireEvent.pointerLeave(paneRoot());
      await act(async () => (document.activeElement as HTMLElement | null)?.blur());
      await settle();
      expect(row("n1")).not.toHaveAttribute("data-stale");
      expect(within(row("n1")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n2")).getByRole("link", { name: "Follow widgets#22 in PR #91 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/91");
      expect(seg(/^To triage/)).toHaveTextContent("To triage0");
    });

    it("keeps a held row's plain route label as text when its route changes", async () => {
      const plain = (label: string) => routedTo("n6", 31, { kind: "ticket", label }, `The flow holds it for ticket ${label}.`);
      const { user, emit } = await mount(handled({ newIssues: [plain("widgets#20")] }));
      await user.click(seg(/^Routed/));
      fireEvent.pointerEnter(paneRoot());
      await emit(handled({ newIssues: [plain("widgets#21")] }));
      expect(row("n6")).toHaveAttribute("data-stale");
      expect(row("n6").querySelector(".ni-acts .ni-route-t")).toHaveTextContent("widgets#20");
      expect(within(row("n6")).getAllByRole("button").map((b) => b.textContent)).toEqual(["Routed 31", "Dismiss"]);
    });

    it("keeps a held row's route button as it was when its ticket leaves the board", async () => {
      const state = handled({ tree: [ticket(20)], newIssues: [routedTo("n7", 32, { kind: "ticket", label: "widgets#20", thread: "th-20", link: "https://app.t3.codes/threads/p/th-20" }, "The flow holds it for ticket widgets#20.")] });
      const { user, emit } = await mount(state);
      await user.click(seg(/^Routed/));
      fireEvent.pointerEnter(paneRoot());
      await emit({ ...state, tree: [] });
      expect(row("n7")).toHaveAttribute("data-stale");
      const old = within(row("n7")).getByRole("button", { name: /^Follow widgets#32 under ticket widgets#20\. It changed/ });
      expect(old).toHaveTextContent("Inspect widgets#20");
      expect(old).toHaveAttribute("aria-disabled", "true");
      fireEvent.pointerLeave(paneRoot());
      await act(async () => (document.activeElement as HTMLElement | null)?.blur());
      await settle();
      expect(within(row("n7")).getByRole("link", { name: "Follow widgets#32 under ticket widgets#20" })).toHaveTextContent("Open widgets#20");
    });

    it("holds the Show dismissed button back while the list is held", async () => {
      const { emit } = await mount(handled({ dismissedIssues: [] }));
      fireEvent.pointerEnter(paneRoot());
      const gone = newIssue("n4", "acme/ledger", 3, { title: "Ledger cleanup", dismissed: true, dismissedAt: "2026-12-01T10:25:00Z", disposition: "dismissed", reason: "dismissed" });
      await emit(handled({ dismissedIssues: [gone] }));
      expect(screen.queryByRole("button", { name: /^Show \d+ dismissed issues?$/ })).toBeNull();
      fireEvent.pointerLeave(paneRoot());
      await settle();
      expect(screen.getByRole("button", { name: "Show 1 dismissed issues" })).toBeInTheDocument();
    });

    it("inspects the ticket for a worker that is still starting", async () => {
      const state = handled({
        tree: [ticket(20)],
        newIssues: [routedTo("n6", 31, { kind: "worker", label: "widgets#31 PR 1/1", thread: "th-20", link: "https://app.t3.codes/threads/p/th-20" }, "Worker widgets#31 PR 1/1 is starting under widgets#20.")],
      });
      const { user, inspected } = await mount(state);
      await user.click(seg(/^Routed/));
      const go = within(row("n6")).getByRole("button", { name: "Follow widgets#31 under ticket widgets#20, where worker widgets#31 PR 1/1 is starting" });
      expect(go).toHaveTextContent("Inspect widgets#20");
      await user.click(go);
      expect(inspected).toEqual([{ kind: "ticket", key: "th-20", worker: null }]);
    });

    function Note() {
      return <p data-testid="note">{useFilterState().note?.text ?? ""}</p>;
    }

    const runWait = async (cached?: FlowView) => {
      const reveal = vi.fn();
      let land: (v: FlowView) => void = () => {};
      let fail: (e: unknown) => void = () => {};
      let first = !!cached;
      const flow = vi.fn((): Promise<FlowView> => {
        if (first && cached) {
          first = false;
          return Promise.resolve(cached);
        }
        return new Promise<FlowView>((ok, no) => {
          land = ok;
          fail = no;
        });
      });
      const state = handled({ newIssues: [routedTo("n9", 34, { kind: "run", label: "epic widgets#100", id: "run-3" }, "Flow run run-3 for epic widgets#100 holds it.")] });
      const { user, store } = await mountPane(
        <FilterProvider storage={null}>
          <Note />
          <PaneNavContext.Provider value={reveal}>
            <div className="pane-body" data-pane="issues">
              <NewIssues />
            </div>
          </PaneNavContext.Provider>
        </FilterProvider>,
        state,
        { api: { flow } },
      );
      if (cached) await act(async () => void store.refreshFlow());
      await user.click(seg(/^Routed/));
      const go = within(row("n9")).getByRole("button", { name: "Follow widgets#34 in flow run run-3 for epic widgets#100" });
      const before = (window.history.state as { inspanAsk?: string } | null)?.inspanAsk;
      await user.click(go);
      expect(reveal.mock.calls).toEqual([["runs"]]);
      const settled = (go: () => void) =>
        act(async () => {
          go();
          await vi.advanceTimersByTimeAsync(0);
        });
      return { reveal, go, before, loaded: () => settled(() => land(flowView({ enabled: false }))), failed: () => settled(() => fail(new ApiError("network", "down"))) };
    };

    it("waits for Flow runs to load before it looks for a run", async () => {
      const { reveal, loaded } = await runWait();
      await loaded();
      expect(reveal.mock.calls).toEqual([["runs"], ["runs"]]);
    });

    it("says Flow runs did not load rather than that the run left", async () => {
      const { failed } = await runWait();
      await failed();
      expect(screen.getByTestId("note")).toHaveTextContent("Flow runs did not load, so run-3 is not shown.");
    });

    it("says Flow runs did not load when a refresh fails and the runs it still has lack the run", async () => {
      const { reveal, failed } = await runWait(flowView({ enabled: true, runs: [] }));
      await failed();
      expect(reveal.mock.calls).toEqual([["runs"], ["runs"]]);
      expect(screen.getByTestId("note")).toHaveTextContent("Flow runs did not load, so run-3 is not shown.");
    });

    it("keeps one Back step to New issues for a run jump that waits on Flow runs", async () => {
      const { go, before, loaded } = await runWait();
      const mark = () => (window.history.state as { inspanAsk?: string } | null)?.inspanAsk;
      expect(go).toHaveAttribute("data-ask", "run:run-3");
      const step = mark();
      expect(step).toBeTruthy();
      expect(step).not.toBe(before);
      const entries = window.history.length;
      await loaded();
      expect(mark()).toBe(step);
      expect(window.history.length).toBe(entries);
    });

    it("drops a run jump still waiting on Flow runs once you click or type elsewhere", async () => {
      const { reveal, loaded } = await runWait();
      fireEvent.pointerDown(document.body);
      await loaded();
      expect(reveal.mock.calls).toEqual([["runs"]]);
    });

    it("drops a run jump still waiting on Flow runs once the address moves to another view", async () => {
      const { reveal, loaded } = await runWait();
      window.dispatchEvent(new HashChangeEvent("hashchange"));
      await loaded();
      expect(reveal.mock.calls).toEqual([["runs"]]);
    });

    it("closes a routed row's menu when its route changes under it", async () => {
      const { user, emit } = await mount(handled());
      await user.click(seg(/^All/));
      fireEvent.contextMenu(row("n2").querySelector(".ni-when")!, { clientX: 40, clientY: 50 });
      expect(screen.getByRole("menuitem", { name: "Follow widgets#22 in PR #90 on GitHub" })).toBeInTheDocument();
      const moved = handled().newIssues.map((i) => (i.id === "n2" ? { ...i, route: route({ label: "PR #91", url: "https://github.com/acme/widgets/pull/91" }) } : i));
      await emit(handled({ newIssues: moved }));
      expect(screen.queryByRole("menu")).toBeNull();
    });

    it("follows a worker, ticket, card, run or queue route to where its work is", async () => {
      const reveal = vi.fn();
      const goCard = vi.fn();
      const state = handled({
        tree: [ticket(20)],
        newIssues: [
          routedTo("n6", 31, { kind: "worker", label: "widgets#31 PR 1/1", thread: "w-31", link: "https://app.t3.codes/threads/p/w-31" }, "Worker widgets#31 PR 1/1 under widgets#31 is on it."),
          routedTo("n7", 32, { kind: "ticket", label: "widgets#20", thread: "th-20" }, "The flow holds it for ticket widgets#20, which is open for its parent acme/widgets#20."),
          routedTo("n8", 33, { kind: "card", label: "widgets#33", id: "b7" }, "Card b7 in Needs you asks about it."),
          routedTo("n9", 34, { kind: "run", label: "epic widgets#100", id: "run-3" }, "Flow run run-3 for epic widgets#100 holds it."),
          routedTo("n10", 35, { kind: "queue", label: "Flow queue" }, "The flow has it queued to launch."),
        ],
      });
      const { user, inspected } = await mountPane(
        <PaneNavContext.Provider value={reveal}>
          <CardGo.Provider value={goCard}>
            <div className="pane-body">
              <NewIssues />
            </div>
          </CardGo.Provider>
        </PaneNavContext.Provider>,
        state,
      );
      await user.click(seg(/^Routed/));
      expect(within(row("n6")).getByRole("link", { name: "Follow widgets#31 in worker widgets#31 PR 1/1" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/w-31");
      await user.click(within(row("n7")).getByRole("button", { name: "Follow widgets#32 under ticket widgets#20" }));
      expect(inspected).toEqual([{ kind: "ticket", key: "th-20", worker: null }]);
      expect(within(row("n7")).getByRole("button", { name: /under ticket/ })).toHaveTextContent("Inspect widgets#20");
      await user.click(within(row("n8")).getByRole("button", { name: "Answer the card about widgets#33 in Needs you, card b7" }));
      expect(goCard).toHaveBeenCalledWith("b7");
      await user.click(within(row("n9")).getByRole("button", { name: "Follow widgets#34 in flow run run-3 for epic widgets#100" }));
      expect(reveal).toHaveBeenCalledWith("runs");
      await user.click(within(row("n10")).getByRole("button", { name: "Follow widgets#35 in the flow queue" }));
      expect(reveal).toHaveBeenCalledWith("flow");
    });
  });
});
