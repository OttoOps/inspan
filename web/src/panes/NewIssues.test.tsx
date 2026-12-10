import { act, fireEvent, screen, within } from "@testing-library/react";
import { flushSync } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { IssueReply } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { IssueCover } from "../api/generated/IssueCover";
import { boardState, newIssue } from "../test/fixtures";
import { mountPane, NOW, ticket } from "../test/tickets";
import { PRESS_MS } from "../shell/RowMenu";
import { stamp } from "../shell/time";
import { flashMs, NewIssues, useNewIssuesSummary } from "./NewIssues";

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
  return boardState({
    newIssues: [
      newIssue("n1", "acme/widgets", 21, { title: "Add retry", at: "2026-12-01T10:20:00Z" }),
      newIssue("n2", "acme/widgets", 22, { title: "Wire export", at: "2026-12-01T10:10:00Z", thread: "th-b", threadTitle: "Export work", threadLink: null, coveredBy: [cover] }),
      newIssue("n3", "acme/gizmo", 7, { title: "Document gizmo", at: "2026-12-01T09:00:00Z" }),
    ],
    dismissedIssues: [newIssue("n4", "acme/ledger", 3, { title: "Ledger cleanup", dismissed: true, dismissedAt: "2026-12-01T10:25:00Z" })],
    ...over,
  });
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
    expect(screen.getByTestId("summary")).toHaveTextContent("3 3 new");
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
});
