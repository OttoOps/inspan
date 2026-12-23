import { useState } from "react";
import { act, createEvent, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { flushSync } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { IssueReply } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { IssueCover } from "../api/generated/IssueCover";
import type { TriageRoute } from "../api/generated/TriageRoute";
import { ApiError } from "../api/errors";
import { FilterProvider, useFilterController, useFilterState } from "../filter/FilterProvider";
import { PaneNavContext } from "../layout/nav";
import { boardState, flowView, newIssue, card } from "../test/fixtures";
import { mountPane, NOW, ticket, worker } from "../test/tickets";
import { setChord } from "../shell/keys";
import { PRESS_MS } from "../shell/RowMenu";
import { setShortcutsOn } from "../shell/shortcuts";
import { stamp } from "../shell/time";
import { flashMs, NewIssues, useNewIssuesSummary } from "./NewIssues";
import { CardGo } from "./RefChip";

function Summary() {
  const s = useNewIssuesSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text}`}</p>;
}

const ghOpen = (repo = "acme/widgets", number = 21) => ({
  ...newIssue("x").github,
  state: "open" as const,
  checkedAt: "2026-12-01T10:15:00Z",
  stale: null,
  repo,
  number,
});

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

const mergedCover: IssueCover = {
  kind: "merged",
  ticket: "widgets#22",
  ticketThread: "th-22",
  worker: "widgets#22 PR 1/1",
  thread: "w-22",
  link: null,
  status: "done",
  pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" },
};

function issues(over: Partial<BoardState> = {}): BoardState {
  const s = boardState({
    newIssues: [
      newIssue("n1", "acme/widgets", 21, { title: "Add retry", at: "2026-12-01T10:20:00Z", reason: "open", why: "Open on GitHub, and nothing on the board covers it.", github: ghOpen("acme/widgets", 21) }),
      newIssue("n2", "acme/widgets", 22, {
        title: "Wire export",
        at: "2026-12-01T10:10:00Z",
        thread: "th-b",
        threadTitle: "Export work",
        threadLink: null,
        reason: "coverageEnded",
        why: "PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.",
        github: ghOpen("acme/widgets", 22),
        coveredBy: [mergedCover],
      }),
      newIssue("n3", "acme/gizmo", 7, { title: "Document gizmo", at: "2026-12-01T09:00:00Z", reason: "open", why: "Open on GitHub, and nothing on the board covers it.", github: ghOpen("acme/gizmo", 7) }),
    ],
    dismissedIssues: [newIssue("n4", "acme/ledger", 3, { title: "Ledger cleanup", dismissed: true, dismissedAt: "2026-12-01T10:25:00Z", disposition: "dismissed", reason: "dismissed" })],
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

describe("Triage pane", () => {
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
    expect(screen.getByRole("listitem", { name: "acme/widgets, 2 reports, 1 improvement, 1 upkeep or handled" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Filing thread" }));
    expect(heads()).toEqual(["Fix flaky sync", "Export work"]);
    expect(status()).toBe("Triage grouped by filing thread.");
    await user.click(screen.getByRole("button", { name: "Newest" }));
    expect(heads()).toEqual([]);
    expect([...document.querySelectorAll(".ni-row")].map((r) => r.getAttribute("data-key"))).toEqual(["n1", "n2", "n3"]);
    expect(localStorage.getItem("t3board.newBy")).toBe("newest");
  });

  it("shows each row's label, status, title, age, filing thread, reason and cover", async () => {
    await mount(issues());
    const r1 = within(row("n1"));
    expect(r1.getByRole("link", { name: "Open issue widgets#21 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/21");
    expect(r1.getByRole("button", { name: "Inspect widgets#21: Add retry" })).toBeInTheDocument();
    expect(row("n1")).toHaveTextContent("open");
    expect(row("n1")).toHaveTextContent("filed 10m");
    expect(row("n1")).toHaveTextContent("Open on GitHub, and nothing on the board covers it.");
    expect(row("n1").querySelector(".ni-when .num")).toHaveAttribute("title", stamp(issues().newIssues[0]!.at));
    expect(r1.getByRole("link", { name: "Open the thread that filed widgets#21" })).toHaveTextContent("Fix flaky sync");

    expect(row("n2")).toHaveAttribute("data-covered");
    expect(row("n2")).toHaveTextContent("review status");
    expect(row("n2")).toHaveTextContent("Export work");
    expect(within(row("n2")).queryByRole("link", { name: /filed/ })).toBeNull();
    expect(within(row("n2")).getByRole("link", { name: "PR #88 merged from widgets#22 PR 1/1" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/88");
    expect(within(row("n2")).getByRole("button", { name: "Review status of widgets#22" })).toHaveTextContent("Review status");
    expect(within(row("n2")).queryByRole("button", { name: /^Launch/ })).toBeNull();
    expect(screen.getByTestId("summary")).toHaveTextContent("3 3 to triage");
  });

  it("launches clean triage rows, opens Review status on covered rows, dismisses and reports a failed launch", async () => {
    const reply = vi.fn(async (_id: string, step: string) => (step === "launch" && _id === "n3" ? { ok: false, error: "cap reached", card: "c7" } : { ok: true }));
    const { user, api, inspected } = await mount(issues(), reply);
    await user.click(screen.getByRole("button", { name: "Launch a ticket for widgets#21" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n1", "launch");
    expect(status()).toBe("Launched widgets#21.");

    await user.click(screen.getByRole("button", { name: "Review status of widgets#22" }));
    expect(inspected).toEqual([{ kind: "new", key: "n2" }]);

    const launchN3 = screen.getByRole("button", { name: "Launch a ticket for gizmo#7" });
    await user.click(launchN3);
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("cap reached (card c7)");
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(launchN3);

    await user.click(screen.getByRole("button", { name: "Dismiss gizmo#7" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n3", "dismiss");
    expect(status()).toBe("Dismissed gizmo#7.");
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
    expect(go).toHaveAttribute("aria-disabled", "true");
    expect(row("n1")).toHaveAttribute("data-stale");
    fireEvent.pointerLeave(paneRoot());
    await act(async () => go.blur());
    await settle();
    expect(within(row("n1")).getByRole("button", { name: "Review status of widgets#21" })).toHaveTextContent("Review status");
    expect(within(row("n1")).queryByRole("button", { name: /^Launch/ })).toBeNull();
  });

  it("flips to the dismissed list, restores from it, and flips back when it empties", async () => {
    const { user, api, emit } = await mount(issues());
    await user.click(screen.getByRole("button", { name: "Show 1 dismissed issue" }));
    expect(screen.getByRole("list", { name: "Dismissed issues" })).toBeInTheDocument();
    expect(row("n4")).toHaveTextContent("dismissed 5m");
    expect(within(row("n4")).queryByRole("button", { name: /^Launch/ })).toBeNull();
    expect(screen.getByTestId("summary")).toHaveTextContent("1 1 dismissed");
    await user.click(screen.getByRole("button", { name: "Restore ledger#3" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n4", "restore");
    const flip = screen.getByRole("button", { name: "Show triage" });
    flip.focus();
    await emit(issues({ dismissedIssues: [] }));
    expect(screen.getByRole("list", { name: "Dismissed issues" })).toBeInTheDocument();
    expect(row("n4")).toHaveAttribute("data-gone");
    fireEvent.pointerLeave(paneRoot());
    await act(async () => flip.blur());
    await settle();
    expect(screen.getByRole("list", { name: "Triage" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Show .*dismissed/ })).toBeNull();
    expect(document.activeElement).toHaveAttribute("aria-pressed", "true");
  });

  it("explains a clear inbox zero state and shows dismissed reports with inline restore", async () => {
    const { user, api } = await mount(issues({ newIssues: [] }), async () => ({ ok: true }));
    expect(screen.getByText("0 to triage")).toBeInTheDocument();
    expect(screen.getByText("None need a second look")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 Triage clear");
    expect(screen.getByText("Ledger cleanup")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Restore ledger#3" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n4", "restore");
  });

  it("holds the rows while focus is in the pane and keeps a placeholder for a row that left", async () => {
    const { user, emit } = await mount(issues());
    await user.click(within(row("n1")).getByRole("button", { name: "Dismiss widgets#21" }));
    await settle();
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z", reason: "open", github: ghOpen("acme/widgets", 30) });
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
    const list = screen.getByRole("list", { name: "Triage" });
    fireEvent.pointerEnter(paneRoot());
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z", reason: "open", github: ghOpen("acme/widgets", 30) });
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
    expect(screen.getByRole("list", { name: "Triage" })).not.toHaveAttribute("data-held");
  });

  it("holds an arrival behind an N new button while focus is in the pane, and tags it Live without selecting it", async () => {
    const { user, emit } = await mount(issues());
    await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
    screen.getByRole("button", { name: "Repository" }).focus();
    await settle();
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z", reason: "open", github: ghOpen("acme/widgets", 30) });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    expect(row("n9")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show 1 live arrival in Triage" }));
    expect(row("n9")).toBeInTheDocument();
    expect(row("n9")).toHaveAttribute("data-arrive");
    expect(row("n9")).toHaveAttribute("data-live");
    expect(within(row("n9")).getByText("Live")).toBeInTheDocument();
    expect(row("n1")).not.toHaveAttribute("data-live");
    expect(within(row("n9")).getByRole("checkbox", { name: "Select widgets#30" })).not.toBeChecked();
    expect(document.querySelector(".ni-scope")).toHaveTextContent("1 live arrival · 3 in backlog");
    expect(screen.queryByRole("button", { name: /^Show 1 live/ })).toBeNull();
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
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z", reason: "open", github: ghOpen("acme/widgets", 30) });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    const more = screen.getByRole("button", { name: "Show 1 live arrival in Triage" });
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

  it("tints an arriving row for a few seconds and keeps its Live badge, but not on rows already in the backlog", async () => {
    const { emit } = await mount(issues());
    expect(document.querySelectorAll(".ni-row[data-arrive]")).toHaveLength(0);
    expect(document.querySelectorAll(".ni-row[data-live]")).toHaveLength(0);
    const newer = newIssue("n9", "acme/widgets", 30, { title: "Newer", at: "2026-12-01T10:29:00Z", reason: "open", github: ghOpen("acme/widgets", 30) });
    await emit(issues({ newIssues: [newer, ...issues().newIssues] }));
    expect(row("n9")).toHaveAttribute("data-arrive");
    expect(row("n9")).toHaveAttribute("data-live");
    expect(row("n1")).not.toHaveAttribute("data-arrive");
    expect(row("n1")).not.toHaveAttribute("data-live");
    await act(() => vi.advanceTimersByTimeAsync(flashMs()));
    expect(row("n9")).not.toHaveAttribute("data-arrive");
    expect(row("n9")).toHaveAttribute("data-live");
  });

  it("inspects a row from its title or a click on the row, and does not inspect when toggling its checkbox", async () => {
    const { user, inspected } = await mount(issues());
    await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
    expect(inspected).toEqual([]);
    await user.click(within(row("n1")).getByRole("button", { name: /^Inspect widgets#21/ }));
    await user.click(row("n3").querySelector(".ni-when")!);
    expect(inspected).toEqual([
      { kind: "new", key: "n1" },
      { kind: "new", key: "n3" },
    ]);
  });

  it("inspects the covering ticket when it is on the board", async () => {
    const { user, inspected } = await mount(issues({ tree: [ticket(22)] }));
    await user.click(screen.getByRole("button", { name: "PR #88 merged from widgets#22 PR 1/1. Follow work for widgets#22" }));
    expect(inspected).toEqual([{ kind: "ticket", key: "th-22", worker: "w-22" }]);
  });

  describe("selection, local dismissal and partial failure recovery", () => {
    it("selects reviewed rows by checkbox or x key, dismisses locally with clear scope, and recovers via Restore", async () => {
      const { user, api, emit } = await mount(issues());
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      const title3 = within(row("n3")).getByRole("button", { name: /^Inspect gizmo#7/ });
      title3.focus();
      await user.keyboard("x");
      const bar = screen.getByRole("region", { name: "Selection actions" });
      expect(bar).toHaveTextContent("2 reports selected (2 to triage). Local dismissal only; GitHub issues stay unchanged and can be restored from Show dismissed.");

      // Incoming live row is NEVER implicitly selected.
      const incoming = newIssue("n9", "acme/widgets", 30, { title: "Live bug", at: "2026-12-01T10:29:00Z", reason: "open", github: ghOpen("acme/widgets", 30) });
      await emit(issues({ newIssues: [incoming, ...issues().newIssues] }));
      await user.click(screen.getByRole("button", { name: "Show 1 live arrival in Triage" }));
      expect(within(row("n9")).getByRole("checkbox", { name: "Select widgets#30" })).not.toBeChecked();

      await user.click(within(bar).getByRole("button", { name: "Dismiss 2 selected reports locally" }));
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("n1", "dismiss");
      expect(api.newIssue).toHaveBeenCalledWith("n3", "dismiss");
      expect(api.newIssue).not.toHaveBeenCalledWith("n9", "dismiss");
      expect(document.querySelector(".ni-done")).toHaveTextContent("Dismissed 2 reports locally. GitHub issues were not changed.");

      await user.click(screen.getByRole("button", { name: "Restore 2" }));
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("n1", "restore");
      expect(api.newIssue).toHaveBeenCalledWith("n3", "restore");
    });

    it("keeps failed items selected and actionable on partial dismissal failure, and retries only failed items", async () => {
      let failN2 = true;
      const reply = vi.fn(async (id: string, step: string) => {
        if (step === "dismiss" && id === "n2" && failN2) throw new Error("disk busy");
        return { ok: true };
      });
      const { user, api } = await mount(issues(), reply);
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(screen.getByRole("region", { name: "Selection actions" })).getByRole("button", { name: "Select visible (3)" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 3 selected reports locally" }));
      await settle();

      expect(api.newIssue).toHaveBeenCalledTimes(3);
      const alert = screen.getByRole("alert");
      expect(alert).toHaveTextContent("1 report could not be dismissed locally and stayed actionable:");
      expect(alert).toHaveTextContent("widgets#22: disk busy");
      expect(row("n2")).toHaveAttribute("data-failed");
      expect(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" })).toBeChecked();
      expect(within(row("n2")).getByRole("button", { name: "Dismiss widgets#22" })).not.toHaveAttribute("aria-disabled");

      failN2 = false;
      await user.click(within(alert).getByRole("button", { name: "Retry failed (1)" }));
      await settle();
      expect(api.newIssue).toHaveBeenCalledTimes(4);
      expect(vi.mocked(api.newIssue).mock.calls[3]).toEqual(["n2", "dismiss"]);
      expect(screen.queryByRole("alert")).toBeNull();
    });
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

    it("opens on right click with aligned actions and runs them", async () => {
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

      fireEvent.contextMenu(row("n2").querySelector(".ni-when")!);
      const m2 = screen.getByRole("menu", { name: "Actions for widgets#22" });
      expect(within(m2).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Review status", "Open on GitHub", "View PR #88", "Dismiss", "Copy reference"]);
      await user.click(within(m2).getByRole("menuitem", { name: "Review status of widgets#22" }));
      expect(inspected).toEqual([{ kind: "new", key: "n2" }]);
    });

    it("opens from the keyboard, moves with arrows and letters, and Escape returns focus", async () => {
      const { user } = await mount(issues());
      const title = row("n2").querySelector<HTMLElement>(".ni-t")!;
      title.focus();
      await user.keyboard("{Shift>}{F10}{/Shift}");
      const menu = screen.getByRole("menu", { name: "Actions for widgets#22" });
      expect(within(menu).queryByRole("menuitem", { name: /filing thread/ })).toBeNull();
      expect(within(menu).queryByRole("menuitem", { name: /^Launch/ })).toBeNull();
      expect(within(menu).getByRole("menuitem", { name: "Review status of widgets#22" })).toBeInTheDocument();
      await user.keyboard("{ArrowDown}");
      expect(document.activeElement).toHaveTextContent("Open on GitHub");
      await user.keyboard("{End}");
      expect(document.activeElement).toHaveTextContent("Copy reference");
      await user.keyboard("{ArrowDown}");
      expect(document.activeElement).toHaveTextContent("Review status");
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

  describe("by disposition, unverified and filtered counts", () => {
    const route = (over: Partial<TriageRoute>): TriageRoute => ({ kind: "pr", label: "PR #90", url: null, thread: null, link: null, id: null, ...over });
    const routedTo = (id: string, n: number, r: Partial<TriageRoute>, why: string) =>
      newIssue(id, "acme/widgets", n, { title: `Routed ${n}`, at: `2026-12-01T07:${String(n).padStart(2, "0")}:00Z`, disposition: "routed", reason: r.kind === "queue" ? "queued" : (r.kind ?? "pr"), why, route: route(r) });
    const handled = (over: Partial<BoardState> = {}) =>
      issues({
        newIssues: [
          newIssue("n1", "acme/widgets", 21, { title: "Add retry", at: "2026-12-01T10:20:00Z", reason: "open", why: "Open on GitHub, and nothing on the board covers it.", github: ghOpen("acme/widgets", 21) }),
          routedTo("n2", 22, { label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-22" }, "PR #90 is open in worker widgets#22 PR 1/1 under widgets#22."),
          newIssue("n3", "acme/gizmo", 7, { title: "Document gizmo", at: "2026-12-01T09:00:00Z", disposition: "closed", reason: "closed", why: "Closed on GitHub.", github: { ...newIssue("x").github, state: "closed" } }),
          newIssue("n5", "acme/gizmo", 8, {
            title: "Unverified bug",
            at: "2026-12-01T08:00:00Z",
            reason: "unverified",
            why: "GitHub could not find the issue at the last check, so its state is unknown.",
            github: { ...newIssue("x").github, stale: { since: "2026-12-01T07:00:00Z", last: "2026-12-01T08:00:00Z", reason: "notFound" } },
          }),
          newIssue("n11", "acme/gizmo", 11, {
            title: "Closed with PR",
            at: "2026-12-01T07:50:00Z",
            disposition: "closed",
            reason: "closed",
            why: "Closed on GitHub.",
            github: { ...newIssue("x").github, state: "closed" },
            coveredBy: [mergedCover],
          }),
        ],
        ...over,
      });
    const shown = () => [...document.querySelectorAll<HTMLElement>(".ni-row")].map((r) => r.dataset.key);
    const seg = (name: RegExp) => within(screen.getByRole("group", { name: "Triage views" })).getByRole("button", { name });

    it("gives no number to a view that shows the same reports as the one picked", async () => {
      const { user } = await mount(boardState({ newIssues: [newIssue("n1"), newIssue("n2", "acme/widgets", 22)] }));
      expect(seg(/^All/).querySelector(".ni-seg-n")).toBeNull();
      await user.click(seg(/^All/));
      expect(seg(/^To triage/).querySelector(".ni-seg-n")).toBeNull();
      await user.click(seg(/^Closed/));
      expect(seg(/^To triage/).querySelector(".ni-seg-n")).toHaveTextContent(/^2$/);
    });

    it("counts only triage decisions, isolates Unverified, Routed and Closed, and aligns actions", async () => {
      const { user } = await mount(handled());
      expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to triage");
      expect(shown()).toEqual(["n5", "n1"]);
      expect(seg(/^To triage/)).toHaveAttribute("aria-pressed", "true");
      expect(seg(/^To triage/)).toHaveAccessibleName("To triage, 2 reports");
      expect(seg(/^To triage/).querySelector(".ni-seg-n")).toBeNull();
      expect(seg(/^Unverified/).querySelector(".ni-seg-n")).toHaveTextContent(/^1$/);
      expect(seg(/^Unverified/)).toHaveAccessibleName("Unverified, 1 report");
      expect(seg(/^Routed/)).toHaveAccessibleName("Routed, 1 report");
      expect(seg(/^Closed/)).toHaveAccessibleName("Closed, 2 reports");
      expect(seg(/^All/)).toHaveAccessibleName("All, 5 reports");

      expect(within(row("n5")).getByRole("button", { name: "Review status of gizmo#8" })).toHaveTextContent("Review status");
      expect(within(row("n5")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n1")).getByRole("button", { name: "Launch a ticket for widgets#21" })).toHaveTextContent("Launch");

      await user.click(seg(/^Unverified/));
      expect(shown()).toEqual(["n5"]);
      expect(row("n5")).toHaveTextContent("unverified");

      await user.click(seg(/^Routed/));
      expect(status()).toBe("Showing routed work.");
      expect(shown()).toEqual(["n2"]);
      expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to triage");
      expect(document.querySelector(".ni-scope")).toHaveTextContent("Showing 1 routed · 2 to triage globally");
      const pr = within(row("n2")).getByRole("link", { name: "View PR #90 for widgets#22 on GitHub" });
      expect(pr).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
      expect(pr).toHaveTextContent("View PR #90");
      expect(within(row("n2")).queryByRole("button", { name: /^Launch/ })).toBeNull();

      await user.click(seg(/^Closed/));
      expect(shown()).toEqual(["n3", "n11"]);
      // Closed without PR: Dismiss only, no Launch, no View PR.
      expect(within(row("n3")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n3")).getAllByRole("button").map((b) => b.textContent)).toEqual(["Document gizmo", "Dismiss"]);
      // Closed with merged PR: View PR #88 + Dismiss, no Launch.
      expect(within(row("n11")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n11")).getByRole("link", { name: "View PR #88 for gizmo#11 on GitHub" })).toHaveTextContent("View PR #88");

      await user.click(seg(/^All/));
      expect(shown()).toEqual(["n5", "n3", "n11", "n1", "n2"]);
    });

    it("explains filtered versus global counts across segment buttons, summary and scope line", async () => {
      function FilterDriver() {
        const ctl = useFilterController();
        return (
          <button
            type="button"
            onClick={() => {
              ctl?.type("widgets");
              ctl?.flush();
            }}
          >
            Filter widgets
          </button>
        );
      }
      const board = handled();
      const { user, store } = await mountPane(
        <FilterProvider storage={null}>
          <FilterDriver />
          <Summary />
          <div className="pane-body">
            <NewIssues />
          </div>
        </FilterProvider>,
        board,
      );
      await user.click(screen.getByRole("button", { name: "Filter widgets" }));
      expect(screen.getByTestId("summary")).toHaveTextContent("1/2 1 of 2 to triage");
      expect(seg(/^To triage/)).toHaveAccessibleName("To triage, 1 of 2 matching filter");
      expect(seg(/^To triage/)).toHaveTextContent("To triage1/2");
      expect(document.querySelector(".ni-scope")).toHaveTextContent("Showing 1 of 2 to triage matching filter (5 reports total)");
      act(() => { store.swipeIssue(board.newIssues[0]!, "dismiss"); });
      expect(document.querySelector(".ni-scope")).toHaveTextContent("Showing 0 of 2 to triage matching filter (5 reports total)");
      act(() => { store.cancelSwipe("n1"); });
      expect(document.querySelector(".ni-scope")).toHaveTextContent("Showing 1 of 2 to triage matching filter (5 reports total)");
    });

    const sortedOnly = (over: Partial<BoardState> = {}) => handled({ newIssues: handled().newIssues.filter((i) => i.disposition !== "triage"), ...over });
    const lead = () => document.querySelector(".st-lead");
    const place = (name: RegExp) => screen.getByRole("region", { name });
    const report = (id: string) => document.querySelector<HTMLElement>(`.st-row[data-key="${id}"]`)!;

    it("lists where every report went once nothing is left to triage", async () => {
      const { user } = await mount(sortedOnly());
      expect(lead()).toHaveTextContent("0 to triageNone need a second look");
      expect(screen.getByTestId("summary")).toHaveTextContent("0 Triage clear");
      const covered = within(place(/^Covered on the board, 1 report$/));
      expect(covered.getByText("Open PR")).toBeInTheDocument();
      expect(covered.getByRole("link", { name: "View PR #90 for widgets#22 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/90");
      const closed = place(/^Closed on GitHub, 2 reports$/);
      expect(closed).toHaveTextContent("1 with a merged PR");
      expect(closed).not.toHaveTextContent(/fixed/i);
      expect(within(report("n3")).queryByRole("button", { name: /Follow|View|Review/ })).toBeNull();
      expect(report("n11")).toHaveTextContent("PR #88 merged");
      expect(within(place(/^Dismissed here, 1 report$/)).getByText("Ledger cleanup")).toBeInTheDocument();
      expect(document.querySelector('.st-place[data-place="look"]')).toBeNull();
      await user.click(seg(/^Routed/));
      expect(document.querySelector(".st-board")).toBeNull();
      expect(shown()).toEqual(["n2"]);
    });

    it("puts reports that need a second look first, and only counts a failed GitHub check", async () => {
      const flagged = sortedOnly().newIssues.map((i) =>
        i.id === "n2"
          ? { ...i, route: route({ kind: "card", label: "widgets#22", id: "c1" }), reason: "card" as const, why: "Card c1 in Needs you asks about it." }
          : i.id === "n3"
            ? { ...i, github: { ...i.github, checkedAt: "2026-12-01T08:30:00Z", stale: { since: "2026-12-01T10:00:00Z", last: "2026-12-01T10:20:00Z", reason: "failed" as const } } }
            : i,
      );
      await mount(handled({ newIssues: flagged }));
      expect(lead()).toHaveTextContent("1 needs a second look · 1 unverified");
      const look = place(/^Needs a second look, 1 report$/);
      expect(within(look).getByText("Needs you")).toBeInTheDocument();
      expect(within(look).getByRole("button", { name: "Answer the card about widgets#22 in Needs you, card c1" })).toHaveTextContent("Answer");
      expect(document.querySelector(".st-place")).toBe(look);
      expect(place(/^Closed on GitHub/)).toContainElement(report("n3"));
      expect(report("n3")).toHaveTextContent("GitHub check failed, last read 2h ago");
    });

    it("restores a dismissed report from the sorted list and keeps its row while the list is in use", async () => {
      const { user, emit, api } = await mount(sortedOnly());
      fireEvent.pointerEnter(paneRoot());
      await user.click(within(report("n4")).getByRole("button", { name: /^Restore ledger#3/ }));
      expect(api.newIssue).toHaveBeenCalledWith("n4", "restore");
      const back = sortedOnly().dismissedIssues.map((i) => ({ ...i, dismissed: false, dismissedAt: null, disposition: "triage" as const, reason: "open" as const, github: ghOpen("acme/ledger", 3) }));
      await emit(handled({ newIssues: [...sortedOnly().newIssues, ...back], dismissedIssues: [] }));
      expect(report("n4")).toHaveAttribute("data-left");
      expect(report("n4")).toHaveTextContent("Restored");
      expect(within(report("n4")).queryByRole("button", { name: /^Restore/ })).toBeNull();
      expect(report("n4").querySelector(".st-title")).toHaveFocus();
    });

    it("says a dismissed report left the list when nothing shows it was restored", async () => {
      const { emit } = await mount(sortedOnly());
      fireEvent.pointerEnter(paneRoot());
      await emit(sortedOnly({ dismissedIssues: [] }));
      expect(report("n4")).toHaveTextContent("Left the list");
      expect(report("n4")).not.toHaveTextContent("Restored");
    });

    it("offers a report that arrives while the sorted list is held, then shows it as live", async () => {
      const { emit } = await mount(sortedOnly());
      fireEvent.pointerEnter(paneRoot());
      const late = routedTo("n30", 30, { label: "PR #91", url: "https://github.com/acme/widgets/pull/91", thread: "w-30" }, "PR #91 is open.");
      await emit(sortedOnly({ newIssues: [...sortedOnly().newIssues, late] }));
      expect(report("n30")).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: "Show 1 live arrival in Triage" }));
      expect(within(report("n30")).getByText("Live")).toBeInTheDocument();
      expect(report("n30").querySelector(".st-title")).toHaveFocus();
      expect(within(report("n2")).queryByText("Live")).toBeNull();
    });

    it("counts only the arrivals that Show will bring into view", async () => {
      const { emit } = await mount(sortedOnly());
      fireEvent.pointerEnter(paneRoot());
      const late = routedTo("n30", 30, { label: "PR #91", url: "https://github.com/acme/widgets/pull/91", thread: "w-30" }, "PR #91 is open.");
      const fresh = newIssue("n31", "acme/widgets", 31, { title: "Fresh report", github: ghOpen("acme/widgets", 31) });
      await emit(sortedOnly({ newIssues: [...sortedOnly().newIssues, late, fresh] }));
      fireEvent.click(screen.getByRole("button", { name: "Show 1 live arrival in Triage" }));
      expect(shown()).toEqual(["n31"]);
    });

    it("unfolds a long group when the arrival you asked for is behind its fold", async () => {
      const covered = Array.from({ length: 11 }, (_, k) => routedTo(`p${k}`, 200 + k, { label: `PR #${200 + k}`, url: `https://github.com/acme/widgets/pull/${200 + k}`, thread: `w-${k}` }, "Open."));
      const { emit } = await mount(handled({ newIssues: covered }));
      fireEvent.pointerEnter(paneRoot());
      const queued = { ...routedTo("q1", 300, { kind: "queue", label: "Flow queue", url: null }, "Queued."), reason: "queued" as const };
      await emit(handled({ newIssues: [...covered, queued] }));
      fireEvent.click(screen.getByRole("button", { name: "Show 1 live arrival in Triage" }));
      expect(report("q1").querySelector(".st-title")).toHaveFocus();
      expect(document.querySelectorAll('.st-place[data-place="covered"] .st-row')).toHaveLength(12);
    });

    it("dismisses, restores and undoes a sorted report from the keyboard", async () => {
      const { user, api } = await mount(sortedOnly(), async () => ({ ok: true }));
      act(() => report("n2").querySelector<HTMLElement>(".st-title")!.focus());
      await user.keyboard("e");
      await settle();
      expect(api.newIssue).toHaveBeenLastCalledWith("n2", "dismiss");
      await user.keyboard("u");
      await settle();
      expect(api.newIssue).toHaveBeenLastCalledWith("n2", "restore");
      act(() => report("n4").querySelector<HTMLElement>(".st-title")!.focus());
      await user.keyboard("e");
      expect(api.newIssue).toHaveBeenLastCalledWith("n4", "restore");
    });

    it("leads to the same pull request from the row, its menu and the Closed list", async () => {
      const live = { ...mergedCover, kind: "pr" as const, thread: "t-90", pr: { url: "https://github.com/acme/widgets/pull/90", number: 90, state: "open" } };
      const { user } = await mount(sortedOnly({ newIssues: sortedOnly().newIssues.map((i) => (i.id === "n11" ? { ...i, coveredBy: [mergedCover, live] } : i)) }));
      const to = "https://github.com/acme/widgets/pull/90";
      expect(within(report("n11")).getByRole("link", { name: /^View PR #90 for/ })).toHaveAttribute("href", to);
      fireEvent.contextMenu(report("n11").querySelector(".st-state")!, { clientX: 40, clientY: 50 });
      expect(screen.getByRole("menuitem", { name: /^View PR #90 for/ })).toHaveAttribute("href", to);
      await user.keyboard("{Escape}");
      await user.click(seg(/^Closed/));
      expect(within(row("n11")).getByRole("link", { name: /^View PR #90 for/ })).toHaveAttribute("href", to);
    });

    it("opens the row menu on a sorted report", async () => {
      await mount(sortedOnly());
      fireEvent.contextMenu(report("n2").querySelector(".st-state")!, { clientX: 40, clientY: 50 });
      expect(within(screen.getByRole("menu", { name: "Actions for widgets#22" })).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open on GitHub", "Open filing thread", "View PR #90", "Dismiss", "Copy reference"]);
    });

    it("keeps Answer on a card about an issue whose earlier pull request merged", async () => {
      const asks = sortedOnly().newIssues.map((i) => (i.id === "n2" ? { ...i, coveredBy: [mergedCover], route: route({ kind: "card", label: "widgets#22", id: "c1" }), reason: "card" as const } : i));
      await mount(handled({ newIssues: asks }));
      expect(within(report("n2")).getByRole("button", { name: /^Answer the card about widgets#22/ })).toBeInTheDocument();
      expect(report("n2")).toHaveTextContent("PR #88 merged");
    });

    it("turns a held route off once the work it leads to has ended", async () => {
      const { emit } = await mount(sortedOnly());
      fireEvent.pointerEnter(paneRoot());
      await emit(sortedOnly({ newIssues: sortedOnly().newIssues.map((i) => (i.id === "n2" ? { ...i, disposition: "closed" as const, reason: "closed" as const, route: null, coveredBy: [] } : i)) }));
      expect(within(report("n2")).getByRole("link", { name: /^View PR #90 for widgets#22 on GitHub\. It changed/ })).not.toHaveAttribute("href");
      fireEvent.contextMenu(report("n2").querySelector(".st-state")!, { clientX: 40, clientY: 50 });
      expect(screen.queryByRole("menuitem", { name: /PR #90/ })).toBeNull();
    });

    it("keeps a held row on its pull request when a snoozed blocker wakes", async () => {
      const change = (n: number): IssueCover => ({ ...mergedCover, kind: "pr", ticket: "widgets#20", ticketThread: "th-20", worker: `widgets#20 PR ${n}`, thread: `w-${n}`, pr: { url: `https://github.com/acme/widgets/pull/${n}`, number: n, state: "open" } });
      const held = { ...routedTo("n2", 22, { label: "PR #90", url: "https://github.com/acme/widgets/pull/90", thread: "w-90" }, "PR #90 is open."), coveredBy: [change(90), change(91)] };
      const blocker = card({ kind: "blocker", ticket: "th-20", worker: { thread: "w-91", label: "widgets#20 PR 91", link: null, gate: "blocked" }, snoozedUntil: new Date(NOW + 1000).toISOString() });
      const workers = [worker("w-90", { status: "running" }), worker("w-91", { status: "idle" })];
      const { user } = await mount(handled({ newIssues: [held], tree: [ticket(20, { status: "running", workers })], cards: [blocker] }));
      await user.click(seg(/^Routed/));
      act(() => (document.activeElement as HTMLElement).blur());
      fireEvent.pointerEnter(paneRoot());
      const link = within(row("n2")).getByRole("link", { name: /^View PR #90 for/ });
      fireEvent.pointerDown(link);
      await act(() => vi.advanceTimersByTimeAsync(1500));
      expect(screen.queryByRole("link", { name: /PR #91 for widgets#22/ })).toBeNull();
      for (const old of screen.getAllByRole("link", { name: /^View PR #90 for widgets#22 on GitHub\. It changed/ })) expect(old).not.toHaveAttribute("href");
      fireEvent.pointerLeave(paneRoot());
      await settle();
      expect(within(row("n2")).getByRole("link", { name: /^View PR #91 for/ })).toHaveAttribute("title", "PR #91 is open from widgets#20 PR 91");
    });

    it("names a covering ticket it cannot open once", async () => {
      await mount(handled({ newIssues: [routedTo("n6", 31, { kind: "ticket", label: "widgets#20" }, "The flow holds it for ticket widgets#20.")] }));
      expect(report("n6")).toHaveTextContent("under widgets#20");
      expect(report("n6").querySelector(".st-acts")).toBeEmptyDOMElement();
    });

    it("offers no fold on the group that always shows every report", async () => {
      const asks = Array.from({ length: 11 }, (_, k) => ({ ...routedTo(`p${k}`, 40 + k, { kind: "card", label: `widgets#${40 + k}`, url: null, id: `c${k}` }, "Asked."), reason: "card" as const }));
      const { emit } = await mount(handled({ newIssues: asks }));
      fireEvent.pointerEnter(paneRoot());
      const late = { ...routedTo("q1", 300, { kind: "card", label: "widgets#300", url: null, id: "c99" }, "Asked."), reason: "card" as const, at: "2026-12-01T01:00:00Z" };
      await emit(handled({ newIssues: [...asks, late] }));
      fireEvent.click(screen.getByRole("button", { name: "Show 1 live arrival in Triage" }));
      expect(document.querySelectorAll('.st-place[data-place="look"] .st-row')).toHaveLength(12);
      expect(within(document.querySelector<HTMLElement>('.st-place[data-place="look"]')!).queryByRole("button", { name: /^Show/ })).toBeNull();
    });

    it.each([null, "Newest"])("keeps a held route from sending you somewhere it no longer goes (grouped by %s)", async (by) => {
      const { user, emit } = await mount(sortedOnly());
      if (by) await user.click(screen.getByRole("button", { name: by }));
      fireEvent.pointerEnter(paneRoot());
      await emit(sortedOnly({ newIssues: sortedOnly().newIssues.map((i) => (i.id === "n2" ? { ...i, route: route({ label: "PR #91", url: "https://github.com/acme/widgets/pull/91" }) } : i)) }));
      const old = within(report("n2")).getByRole("link", { name: /^View PR #90 for widgets#22 on GitHub\. It changed/ });
      expect(old).toHaveAttribute("aria-disabled", "true");
      expect(old).not.toHaveAttribute("href");
      act(() => (document.activeElement as HTMLElement).blur());
      await user.unhover(paneRoot());
      fireEvent.pointerLeave(paneRoot());
      await settle();
      expect(within(report("n2")).getByRole("link", { name: "View PR #91 for widgets#22 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/91");
    });

    it("folds a long group and opens it on request", async () => {
      const many = Array.from({ length: 14 }, (_, k) =>
        newIssue(`c${k}`, "acme/widgets", 100 + k, { title: `Closed ${k}`, disposition: "closed", reason: "closed", why: "Closed on GitHub.", github: { ...newIssue("x").github, state: "closed", closedAt: `2026-12-01T08:${String(k).padStart(2, "0")}:00Z` } }),
      );
      const { user } = await mount(handled({ newIssues: many, dismissedIssues: [] }));
      const rowsIn = () => [...place(/^Closed on GitHub, 14 reports$/).querySelectorAll<HTMLElement>(".st-row")].map((r) => r.dataset.key);
      expect(rowsIn()).toEqual(["c13", "c12", "c11", "c10", "c9", "c8", "c7", "c6", "c5", "c4"]);
      expect(place(/^Closed on GitHub/)).toHaveTextContent("None with a merged PR");
      await user.click(screen.getByRole("button", { name: "Show 4 earlier" }));
      expect(rowsIn()).toHaveLength(14);
      await user.click(screen.getByRole("button", { name: "Show fewer" }));
      expect(rowsIn()).toHaveLength(10);
    });

    it("says what lands in Triage while the board has no reports", async () => {
      await mount(handled({ newIssues: [], dismissedIssues: [] }));
      expect(lead()).toHaveTextContent("0 to triageNo reports on the list");
      expect(screen.getByText("Issues filed by workers or watchdogs land here for review.")).toBeInTheDocument();
      expect(document.querySelector(".st-board")).toBeNull();
    });

    it("never puts Launch anyway in routed or closed context menus", async () => {
      const { user } = await mount(handled());
      await user.click(seg(/^All/));
      fireEvent.contextMenu(row("n2").querySelector(".ni-when")!, { clientX: 40, clientY: 50 });
      const menu = screen.getByRole("menu", { name: "Actions for widgets#22" });
      expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open on GitHub", "Open filing thread", "View PR #90", "Dismiss", "Copy reference"]);

      fireEvent.contextMenu(row("n3").querySelector(".ni-when")!, { clientX: 40, clientY: 50 });
      expect(within(screen.getByRole("menu", { name: "Actions for gizmo#7" })).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open on GitHub", "Open filing thread", "Dismiss", "Copy reference"]);
    });

    it("retires a held row's Launch, Review status or route when its report changes while held", async () => {
      const { user, emit, api } = await mount(handled());
      fireEvent.pointerEnter(paneRoot());
      const moved = handled().newIssues.map((i) =>
        i.id === "n5" ? { ...i, disposition: "routed" as const, reason: "card" as const, why: "Card b7 in Needs you asks about it.", route: route({ kind: "card", label: "gizmo#8", id: "b7" }) } : i,
      );
      await emit(handled({ newIssues: moved }));
      expect(shown()).toEqual(["n5", "n1"]);
      expect(row("n5")).toHaveAttribute("data-gone");
      expect(row("n5")).toHaveTextContent("gizmo#8 routed");

      await user.click(seg(/^All/));
      const closed = moved.map((i) =>
        i.id === "n1"
          ? { ...i, disposition: "closed" as const, reason: "closed" as const, why: "Closed on GitHub.", github: { ...i.github, state: "closed" as const } }
          : i.id === "n2"
            ? { ...i, route: route({ label: "PR #91", url: "https://github.com/acme/widgets/pull/91" }), why: "PR #91 is open." }
            : i,
      );
      await emit(handled({ newIssues: closed }));
      expect(row("n1")).toHaveAttribute("data-stale");
      const launch = within(row("n1")).getByRole("button", { name: /^Launch a ticket for widgets#21\. It changed/ });
      expect(launch).toHaveAttribute("aria-disabled", "true");
      await user.click(launch);
      expect(api.newIssue).not.toHaveBeenCalled();
      expect(row("n2")).toHaveAttribute("data-stale");
      const old = within(row("n2")).getByRole("link", { name: /^View PR #90 for widgets#22 on GitHub\. It changed/ });
      expect(old).toHaveAttribute("aria-disabled", "true");
      expect(old).not.toHaveAttribute("href");

      fireEvent.pointerLeave(paneRoot());
      await act(async () => (document.activeElement as HTMLElement | null)?.blur());
      await settle();
      expect(row("n1")).not.toHaveAttribute("data-stale");
      expect(within(row("n1")).queryByRole("button", { name: /^Launch/ })).toBeNull();
      expect(within(row("n2")).getByRole("link", { name: "View PR #91 for widgets#22 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/91");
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

    it("keeps a held row's Follow work button as it was when its ticket leaves the board", async () => {
      const state = handled({ tree: [ticket(20)], newIssues: [routedTo("n7", 32, { kind: "ticket", label: "widgets#20", thread: "th-20", link: "https://app.t3.codes/threads/p/th-20" }, "The flow holds it for ticket widgets#20.")] });
      const { user, emit } = await mount(state);
      await user.click(seg(/^Routed/));
      fireEvent.pointerEnter(paneRoot());
      await emit({ ...state, tree: [] });
      expect(row("n7")).toHaveAttribute("data-stale");
      const old = within(row("n7")).getByRole("button", { name: /^Follow widgets#32 under ticket widgets#20\. It changed/ });
      expect(old).toHaveTextContent("Follow work");
      expect(old).toHaveAttribute("aria-disabled", "true");
      fireEvent.pointerLeave(paneRoot());
      await act(async () => (document.activeElement as HTMLElement | null)?.blur());
      await settle();
      expect(within(row("n7")).getByRole("link", { name: "Follow widgets#32 under ticket widgets#20" })).toHaveTextContent("Follow work");
    });

    it("holds the Show dismissed button back while the list is held", async () => {
      const { emit } = await mount(handled({ dismissedIssues: [] }));
      fireEvent.pointerEnter(paneRoot());
      const gone = newIssue("n4", "acme/ledger", 3, { title: "Ledger cleanup", dismissed: true, dismissedAt: "2026-12-01T10:25:00Z", disposition: "dismissed", reason: "dismissed" });
      await emit(handled({ dismissedIssues: [gone] }));
      expect(screen.queryByRole("button", { name: /^Show \d+ dismissed issues?$/ })).toBeNull();
      fireEvent.pointerLeave(paneRoot());
      await settle();
      expect(screen.getByRole("button", { name: "Show 1 dismissed issue" })).toBeInTheDocument();
    });

    it("inspects the ticket for a worker that is still starting", async () => {
      const state = handled({
        tree: [ticket(20)],
        newIssues: [routedTo("n6", 31, { kind: "worker", label: "widgets#31 PR 1/1", thread: "th-20", link: "https://app.t3.codes/threads/p/th-20" }, "Worker widgets#31 PR 1/1 is starting under widgets#20.")],
      });
      const { user, inspected } = await mount(state);
      await user.click(seg(/^Routed/));
      const go = within(row("n6")).getByRole("button", { name: "Follow widgets#31 under ticket widgets#20, where worker widgets#31 PR 1/1 is starting" });
      expect(go).toHaveTextContent("Follow work");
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

    it("keeps one Back step to Triage for a run jump that waits on Flow runs", async () => {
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
      expect(screen.getByRole("menuitem", { name: "View PR #90 for widgets#22 on GitHub" })).toBeInTheDocument();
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
      expect(within(row("n7")).getByRole("button", { name: /under ticket/ })).toHaveTextContent("Follow work");
      await user.click(within(row("n8")).getByRole("button", { name: "Answer the card about widgets#33 in Needs you, card b7" }));
      expect(goCard).toHaveBeenCalledWith("b7");
      await user.click(within(row("n9")).getByRole("button", { name: "Follow widgets#34 in flow run run-3 for epic widgets#100" }));
      expect(reveal).toHaveBeenCalledWith("runs");
      await user.click(within(row("n10")).getByRole("button", { name: "View queue: follow widgets#35 in the flow queue" }));
      expect(reveal).toHaveBeenCalledWith("flow");
    });

    it("retires a held View PR link when its target repo URL changes while its PR number stays identical", async () => {
      const closedPr = (url: string) =>
        newIssue("n5", "acme/widgets", 50, {
          title: "Closed with PR",
          disposition: "closed",
          reason: "closed",
          why: "Closed on GitHub.",
          github: { ...newIssue("x").github, state: "closed", checkedAt: "2026-12-01T10:00:00Z", closedAt: "2026-12-01T09:50:00Z" },
          coveredBy: [
            {
              kind: "merged",
              ticket: "widgets#50",
              ticketThread: "tt-50",
              worker: "widgets#50 PR 1/1",
              thread: "w-50",
              link: null,
              status: "closed",
              pr: { number: 88, url, state: "merged" },
            },
          ],
        });
      const { user, push } = await mount(issues({ newIssues: [closedPr("https://github.com/acme/repo-a/pull/88")] }));
      await user.click(seg(/^Closed/));
      const prLink = within(row("n5")).getByRole("link", { name: "View PR #88 for widgets#50 on GitHub" });
      expect(prLink).toHaveAttribute("href", "https://github.com/acme/repo-a/pull/88");
      fireEvent.pointerEnter(document.querySelector(".ni-pane")!);
      await push(issues({ newIssues: [closedPr("https://github.com/acme/repo-b/pull/88")] }));
      expect(row("n5")).toHaveAttribute("data-stale", "");
      const staleLink = within(row("n5")).getByRole("link", { name: /View PR #88.*It changed while you were here/ });
      expect(staleLink).toHaveAttribute("aria-disabled", "true");
      expect(staleLink).not.toHaveAttribute("href");
    });

    it("excludes an in-flight individual dismissal from batch scope instead of reporting false success", async () => {
      let rejectSingle!: (e: Error) => void;
      const pending = new Promise<IssueReply>((_, rej) => {
        rejectSingle = rej;
      });
      const calls: string[] = [];
      const { user } = await mount(issues(), (id, step) => {
        calls.push(`${step}:${id}`);
        return pending;
      });
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n1")).getByRole("button", { name: "Dismiss widgets#21" }));
      const selbar = screen.getByRole("region", { name: "Selection actions" });
      expect(selbar).toHaveTextContent("1 selected report already in progress and excluded.");
      const batchBtn = within(selbar).getByRole("button", { name: "Dismiss 0 selected reports locally" });
      expect(batchBtn).toHaveAttribute("aria-disabled", "true");
      await user.click(batchBtn);
      expect(calls).toEqual(["dismiss:n1"]);
      expect(screen.queryByRole("button", { name: /^Restore \d+/ })).toBeNull();
      rejectSingle(new Error("store busy"));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("store busy"));
      expect(screen.queryByRole("button", { name: /^Restore \d+/ })).toBeNull();
      expect(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" })).toBeChecked();
      expect(within(selbar).getByRole("button", { name: "Dismiss 1 selected report locally" })).not.toHaveAttribute("aria-disabled");
    });

    it("keeps immediate Restore for successful dismissals during partial failure and merges retries", async () => {
      let failN2 = true;
      const { user } = await mount(issues(), async (id, step) => {
        if (step === "dismiss" && id === "n2" && failN2) throw new Error("temporary lock");
        return { ok: true };
      });
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 2 selected reports locally" }));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("widgets#22: temporary lock"));
      // Successful n1 is immediately restorable alongside the retry alert.
      expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument();

      failN2 = false;
      await user.click(screen.getByRole("button", { name: "Retry failed (1)" }));
      await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
      expect(screen.getByRole("button", { name: "Restore 2" })).toBeInTheDocument();
    });

    it("keeps a failed immediate Restore error and Retry button across unrelated board updates", async () => {
      const s0 = issues();
      const { user, push } = await mount(s0, async (_id, step) => {
        if (step === "restore") throw new Error("restore conflict");
        return { ok: true };
      });
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 1 selected report locally" }));
      const dismissedN1 = { ...s0.newIssues[0]!, dismissed: true, dismissedAt: "2026-12-01T10:35:00Z", disposition: "dismissed" as const, reason: "dismissed" as const };
      const afterDismiss = issues({ newIssues: s0.newIssues.slice(1), dismissedIssues: [dismissedN1, ...s0.dismissedIssues] });
      await push(afterDismiss);

      await user.click(screen.getByRole("button", { name: "Restore 1" }));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("widgets#21: restore conflict"));
      // Unrelated board update while still viewing Triage keeps the failed Restore alert actionable.
      await push({ ...afterDismiss, rev: 99 });
      expect(screen.getByRole("alert")).toHaveTextContent("widgets#21: restore conflict");
      expect(screen.getByRole("button", { name: "Retry failed (1)" })).toBeInTheDocument();
    });

    it("moves keyboard focus to Restore after batch dismissal instead of dropping to document.body", async () => {
      const { user } = await mount(issues());
      within(row("n1")).getByRole("button", { name: /Add retry/ }).focus();
      await user.keyboard("x");
      const dismissBtn = screen.getByRole("button", { name: "Dismiss 1 selected report locally" });
      dismissBtn.focus();
      await user.keyboard("{Enter}");
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 1" })).toHaveFocus());
    });

    it("distinguishes existing backlog reports entering a held view from new live arrivals", async () => {
      const routedBacklog = routedTo("n6", 31, { kind: "worker", label: "widgets#31 PR 1/1", thread: "w-31" }, "Worker widgets#31 PR 1/1 under widgets#31 is on it.");
      const s0 = issues({ newIssues: [...issues().newIssues, routedBacklog] });
      const { user, push } = await mount(s0);
      fireEvent.pointerEnter(document.querySelector(".ni-pane")!);
      const nowUncovered = { ...routedBacklog, disposition: "triage" as const, reason: "coverageEnded" as const, why: "Worker finished.", route: null };
      await push(issues({ newIssues: [...issues().newIssues, nowUncovered] }));
      const more = screen.getByRole("button", { name: "Show 1 updated report in Triage" });
      expect(more).toHaveTextContent("1 updated");
      await user.click(more);
      expect(row("n6")).toBeInTheDocument();
      expect(row("n6")).not.toHaveAttribute("data-live");
    });

    it("keeps an unrelated dismissal error visible when immediate Restore succeeds", async () => {
      const { user } = await mount(issues(), async (id, step) => {
        if (step === "dismiss" && id === "n2") throw new Error("store locked");
        return { ok: true };
      });
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 2 selected reports locally" }));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("widgets#22: store locked"));
      await user.click(screen.getByRole("button", { name: "Restore 1" }));
      await waitFor(() => expect(screen.queryByRole("button", { name: "Restore 1" })).toBeNull());
      expect(screen.getByRole("alert")).toHaveTextContent("widgets#22: store locked");
      expect(screen.getByRole("button", { name: "Retry failed (1)" })).toBeInTheDocument();
    });

    it("does not steal focus when the operator tabs outside Triage before a batch finishes", async () => {
      let finish!: (v: IssueReply) => void;
      const { user } = await mountPane(
        <>
          <button type="button">Outside control</button>
          <NewIssues />
        </>,
        issues(),
        {
          api: {
            newIssue: vi.fn(
              () =>
                new Promise<IssueReply>((resolve) => {
                  finish = resolve;
                }),
            ),
          },
        },
      );
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      const dismissBtn = screen.getByRole("button", { name: "Dismiss 1 selected report locally" });
      dismissBtn.focus();
      await user.keyboard("{Enter}");
      const outside = screen.getByRole("button", { name: "Outside control" });
      outside.focus();
      expect(outside).toHaveFocus();
      await act(async () => {
        finish({ ok: true });
      });
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument());
      expect(outside).toHaveFocus();
    });

    it("keeps an earlier unresolved dismissal error when a later dismissal of another report succeeds", async () => {
      const { user } = await mount(issues(), async (id, step) => {
        if (step === "dismiss" && id === "n2") throw new Error("store locked");
        return { ok: true };
      });
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 1 selected report locally" }));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("widgets#22: store locked"));

      await user.click(screen.getByRole("button", { name: "Clear selection" }));
      await user.click(within(row("n3")).getByRole("checkbox", { name: "Select gizmo#7" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 1 selected report locally" }));
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument());
      expect(screen.getByRole("alert")).toHaveTextContent("widgets#22: store locked");
      expect(screen.getByRole("button", { name: "Retry failed (1)" })).toBeInTheDocument();
    });

    it("focuses the restore retry button when immediate Restore fails alongside an existing dismissal error", async () => {
      const { user } = await mount(issues(), async (id, step) => {
        if (step === "dismiss" && id === "n2") throw new Error("dismiss locked");
        if (step === "restore") throw new Error("restore locked");
        return { ok: true };
      });
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 2 selected reports locally" }));
      await waitFor(() => expect(document.querySelector('.ni-batch-err[data-step="dismiss"]')).toBeInTheDocument());

      const restoreBtn = screen.getByRole("button", { name: "Restore 1" });
      restoreBtn.focus();
      await user.keyboard("{Enter}");
      await waitFor(() => expect(document.querySelector('.ni-batch-err[data-step="restore"] button')).toHaveFocus());
    });

    it("shows only the unresolved failure count in the persistent alert across multiple batches", async () => {
      const { user } = await mount(issues(), async (id, step) => {
        if (step === "dismiss" && (id === "n1" || id === "n3")) throw new Error("store locked");
        return { ok: true };
      });
      // Batch 1: n1 fails.
      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 1 selected report locally" }));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("1 report could not be dismissed locally and stayed actionable:"));

      // Batch 2: clear selection, then attempt n2 (succeeds) and n3 (fails).
      await user.click(screen.getByRole("button", { name: "Clear selection" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(within(row("n3")).getByRole("checkbox", { name: "Select gizmo#7" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 2 selected reports locally" }));
      await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("2 reports could not be dismissed locally and stayed actionable:"));
      expect(screen.getByRole("alert")).not.toHaveTextContent(/Dismissed \d+ of \d+/);
      expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument();
    });

    it("preserves Live badges across tab unmounts and marks reports received while away as Live", async () => {
      function Switchable() {
        const [showTriage, setShowTriage] = useState(true);
        return (
          <>
            <button type="button" onClick={() => setShowTriage((v) => !v)}>
              Switch view
            </button>
            {showTriage ? (
              <div className="pane-body">
                <NewIssues />
              </div>
            ) : (
              <div>Activity view</div>
            )}
          </>
        );
      }

      const initial = issues({
        rev: 1,
        newIssues: [newIssue("n1", "acme/widgets", 21, { title: "Backlog item", at: "2026-12-01T10:30:00Z" })],
      });
      const { user, push } = await mountPane(<Switchable />, initial);
      expect(within(row("n1")).queryByText("Live")).not.toBeInTheDocument();

      // n2 arrives live while Triage is mounted.
      push(
        issues({
          rev: 2,
          newIssues: [
            newIssue("n2", "acme/widgets", 22, { title: "Live while viewing", at: "2026-12-01T10:50:00Z" }),
            newIssue("n1", "acme/widgets", 21, { title: "Backlog item", at: "2026-12-01T10:30:00Z" }),
          ],
        }),
      );
      await waitFor(() => expect(within(row("n2")).getByText("Live")).toBeInTheDocument());

      // Switch away to Activity (unmounting Triage), receive n3 while away, then return.
      await user.click(screen.getByRole("button", { name: "Switch view" }));
      expect(screen.getByText("Activity view")).toBeInTheDocument();
      push(
        issues({
          rev: 3,
          newIssues: [
            newIssue("n3", "acme/widgets", 23, { title: "Live while away", at: "2026-12-01T10:55:00Z" }),
            newIssue("n2", "acme/widgets", 22, { title: "Live while viewing", at: "2026-12-01T10:50:00Z" }),
            newIssue("n1", "acme/widgets", 21, { title: "Backlog item", at: "2026-12-01T10:30:00Z" }),
          ],
        }),
      );
      await user.click(screen.getByRole("button", { name: "Switch view" }));
      await waitFor(() => expect(row("n3")).toBeInTheDocument());

      expect(within(row("n1")).queryByText("Live")).not.toBeInTheDocument();
      expect(within(row("n2")).getByText("Live")).toBeInTheDocument();
      expect(within(row("n3")).getByText("Live")).toBeInTheDocument();
    });

    it("excludes reports with a launch in flight from batch dismissal eligibility and execution", async () => {
      let finishLaunch!: (v: IssueReply) => void;
      const calls: Array<{ id: string; step: string }> = [];
      const { user } = await mount(issues(), (id, step) => {
        calls.push({ id, step });
        if (step === "launch" && id === "n1") {
          return new Promise<IssueReply>((resolve) => {
            finishLaunch = resolve;
          });
        }
        return Promise.resolve({ ok: true });
      });

      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(within(row("n1")).getByRole("button", { name: "Launch a ticket for widgets#21" }));

      expect(screen.getByText(/1 selected report already in progress and excluded/)).toBeInTheDocument();
      const dismissBtn = screen.getByRole("button", { name: "Dismiss 1 selected report locally" });
      await user.click(dismissBtn);

      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument());
      expect(calls).toEqual([
        { id: "n1", step: "launch" },
        { id: "n2", step: "dismiss" },
      ]);
      finishLaunch({ ok: true });
      await settle();
    });

    it("prunes items restored by another session from the immediate Restore bar", async () => {
      const calls: Array<{ id: string; step: string }> = [];
      const base = issues({ rev: 1 });
      const { user, push } = await mount(base, async (id, step) => {
        calls.push({ id, step });
        return { ok: true };
      });

      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 2 selected reports locally" }));
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 2" })).toBeInTheDocument());

      // Dismissal lands on the board.
      const n1 = base.newIssues[0]!;
      const n2 = base.newIssues[1]!;
      const n3 = base.newIssues[2]!;
      push(
        issues({
          rev: 2,
          newIssues: [n3],
          dismissedIssues: [
            { ...n1, dismissed: true, dismissedAt: "2026-12-01T10:50:00Z", disposition: "dismissed", reason: "dismissed" },
            { ...n2, dismissed: true, dismissedAt: "2026-12-01T10:50:00Z", disposition: "dismissed", reason: "dismissed" },
            ...base.dismissedIssues,
          ],
        }),
      );
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 2" })).toBeInTheDocument());

      // Another session restores n1; immediate Restore drops to Restore 1 and only restores n2.
      push(
        issues({
          rev: 3,
          newIssues: [n1, n3],
          dismissedIssues: [
            { ...n2, dismissed: true, dismissedAt: "2026-12-01T10:50:00Z", disposition: "dismissed", reason: "dismissed" },
            ...base.dismissedIssues,
          ],
        }),
      );
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument());

      await user.click(screen.getByRole("button", { name: "Restore 1" }));
      await waitFor(() => expect(calls.filter((c) => c.step === "restore")).toEqual([{ id: "n2", step: "restore" }]));
    });

    it("prunes externally restored items even when the dismissal SSE arrives before Promise.allSettled resolves", async () => {
      const resolvers: Array<() => void> = [];
      const calls: Array<{ id: string; step: string }> = [];
      const base = issues({ rev: 1 });
      const { user, push } = await mount(base, (id, step) => {
        calls.push({ id, step });
        if (step === "dismiss") {
          return new Promise<IssueReply>((resolve) => {
            resolvers.push(() => resolve({ ok: true }));
          });
        }
        return Promise.resolve({ ok: true });
      });

      await user.click(within(row("n1")).getByRole("checkbox", { name: "Select widgets#21" }));
      await user.click(within(row("n2")).getByRole("checkbox", { name: "Select widgets#22" }));
      await user.click(screen.getByRole("button", { name: "Dismiss 2 selected reports locally" }));

      // SSE lands with both items already in dismissedIssues BEFORE the HTTP promises settle.
      const n1 = base.newIssues[0]!;
      const n2 = base.newIssues[1]!;
      const n3 = base.newIssues[2]!;
      push(
        issues({
          rev: 2,
          newIssues: [n3],
          dismissedIssues: [
            { ...n1, dismissed: true, dismissedAt: "2026-12-01T10:50:00Z", disposition: "dismissed", reason: "dismissed" },
            { ...n2, dismissed: true, dismissedAt: "2026-12-01T10:50:00Z", disposition: "dismissed", reason: "dismissed" },
            ...base.dismissedIssues,
          ],
        }),
      );
      await settle();

      // Now HTTP promises resolve and batchDone is created after SSE already landed.
      for (const resolve of resolvers) resolve();
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 2" })).toBeInTheDocument());

      // External restore of n1 must still prune n1 from batchDone.
      push(
        issues({
          rev: 3,
          newIssues: [n1, n3],
          dismissedIssues: [
            { ...n2, dismissed: true, dismissedAt: "2026-12-01T10:50:00Z", disposition: "dismissed", reason: "dismissed" },
            ...base.dismissedIssues,
          ],
        }),
      );
      await waitFor(() => expect(screen.getByRole("button", { name: "Restore 1" })).toBeInTheDocument());

      await user.click(screen.getByRole("button", { name: "Restore 1" }));
      await waitFor(() => expect(calls.filter((c) => c.step === "restore")).toEqual([{ id: "n2", step: "restore" }]));
    });
  });

  describe("mail-speed focus deck and visual judgment", () => {
    it("clusters likely duplicates together, shows machine room beside Launch, and lets s/e/u sort and undo", async () => {
      const reply = vi.fn(async () => ({ ok: true }));
      const dupes = [
        newIssue("a1", "acme/atlas", 552, { title: "Search loses filters after opening a result in a new tab", at: "2026-12-01T10:20:00Z", reason: "open", github: ghOpen("acme/atlas", 552) }),
        newIssue("b1", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect", at: "2026-12-01T10:10:00Z", reason: "open", github: ghOpen("acme/ledger", 490) }),
        newIssue("a2", "acme/atlas", 551, { title: "Search loses filters when you go back to the results", at: "2026-12-01T09:00:00Z", reason: "open", github: ghOpen("acme/atlas", 551) }),
      ];
      const { user, api } = await mount(
        issues({
          newIssues: dupes,
          capacity: {
            slotsUsed: 23,
            slotsCap: 30,
            slotsFree: 7,
            activeWorkUsed: 24,
            activeWorkCap: 40,
            activeWorkFree: 16,
            activeRunningWorkers: 10,
            waitingPersonOpenTickets: 0,
            waitingPersonLaunchOffers: 0,
          },
          tree: [{ label: "ledger#101", repo: "acme/ledger", status: "running", title: "Split the sync engine's write path", thread: "th-101" }],
        }),
        reply,
      );

      expect(document.querySelector(".ni-cluster")).toBeInTheDocument();
      expect(document.querySelector(".ni-cluster-hd")).toHaveTextContent("2 similar titles");
      const deck = screen.getByLabelText("Focused report: ledger#490");
      expect(within(deck).getByText("Room for 7 more tickets")).toBeInTheDocument();
      expect(within(deck).getByText('Looks broken: the title says "deletes"')).toBeInTheDocument();

      row("b1").querySelector<HTMLElement>(".ni-t")!.focus();
      await user.keyboard("e");
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("b1", "dismiss");
      expect(status()).toBe("Dismissed ledger#490.");
      expect(screen.getByRole("button", { name: /^Undo/ })).toBeInTheDocument();

      await user.keyboard("u");
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("b1", "restore");
      expect(status()).toBe("Restored ledger#490.");

      await user.keyboard("s");
      await settle();
      expect(api.newIssue).toHaveBeenCalledWith("b1", "launch");
      expect(status()).toBe("Launched ledger#490.");
    });

    it("still offers Undo after the last report is dismissed", async () => {
      const only = [newIssue("a1", "acme/atlas", 552, { title: "Search is slow" })];
      const { user, api, emit } = await mount(issues({ newIssues: only }), async () => ({ ok: true }));
      document.querySelector<HTMLElement>(".ni-row[data-key] .ni-t")!.focus();
      await user.keyboard("e");
      await settle();
      await emit(issues({ newIssues: [], rev: 9 }));
      await user.click(screen.getByRole("button", { name: /^Undo/ }));
      expect(api.newIssue).toHaveBeenLastCalledWith("a1", "restore");
    });

    it("restores a dismissed report once when Undo is pressed twice", async () => {
      let restored: (r: IssueReply) => void = () => {};
      const { user, api } = await mount(issues(), (_id, step) =>
        step === "restore" ? new Promise<IssueReply>((resolve) => { restored = resolve; }) : Promise.resolve({ ok: true }),
      );
      document.querySelector<HTMLElement>(".ni-row[data-key] .ni-t")!.focus();
      await user.keyboard("e");
      await settle();
      await user.keyboard("u");
      await user.keyboard("u");
      await act(async () => restored({ ok: true }));
      expect(vi.mocked(api.newIssue).mock.calls.filter(([, step]) => step === "restore")).toHaveLength(1);
    });

    it("keeps its keys off while g waits for a view, off a report, or switched off", async () => {
      const { user, api } = await mount(issues(), async () => ({ ok: true }));
      const report = document.querySelector<HTMLElement>(".ni-row[data-key] .ni-t")!;
      report.focus();
      setChord(true);
      await user.keyboard("se");
      setChord(false);
      screen.getByRole("group", { name: "Group triage by" }).querySelector("button")!.focus();
      await user.keyboard("se");
      setShortcutsOn(false);
      report.focus();
      await user.keyboard("xse");
      setShortcutsOn(true);
      await settle();
      expect(api.newIssue).not.toHaveBeenCalled();
      expect(screen.queryAllByRole("checkbox", { checked: true })).toHaveLength(0);
    });

    it("accepts a short, fast flick but lets the same slow drag spring back", async () => {
      const { api, store } = await mount(issues(), async () => ({ ok: true }));
      const target = row("n1");
      vi.spyOn(target, "clientWidth", "get").mockReturnValue(400);
      const swipe = (duration: number) => {
        const touch = { pointerId: 1, isPrimary: true, pointerType: "touch", clientY: 100 };
        const send = (kind: "pointerDown" | "pointerMove" | "pointerUp", clientX: number, value: number) => {
          const event = createEvent[kind](target, { ...touch, clientX });
          Object.defineProperty(event, "timeStamp", { value });
          fireEvent(target, event);
        };
        send("pointerDown", 250, 100);
        send("pointerMove", 152, 100 + duration);
        expect(target).not.toHaveAttribute("data-ready");
        send("pointerUp", 152, 105 + duration);
      };
      swipe(500);
      expect(store.getState().swipes).toHaveLength(0);
      expect(target).not.toHaveAttribute("data-swipe");
      swipe(60);
      expect(store.getState().swipes).toMatchObject([{ key: "n1" }]);
      expect(target).not.toBeInTheDocument();
      act(() => { store.cancelSwipe("n1"); });
      expect(row("n1")).toBeInTheDocument();
      await act(() => vi.advanceTimersByTimeAsync(6000));
      expect(api.newIssue).not.toHaveBeenCalled();
    });

    it("keeps a sent swipe hidden through stale snapshots until the existing busy timeout", async () => {
      const board = issues();
      const { store, emit } = await mount(board, async () => ({ ok: true }));
      const report = board.newIssues.find(i => i.id === "n1")!;
      act(() => { store.swipeIssue(report, "dismiss"); });
      await act(() => vi.advanceTimersByTimeAsync(5000));
      expect(store.getState().swipes).toHaveLength(0);
      expect(row("n1")).toBeNull();
      await emit({ ...board, rev: board.rev + 1 });
      expect(row("n1")).toBeNull();
      await act(() => vi.advanceTimersByTimeAsync(5000));
      expect(row("n1")).toBeInTheDocument();
    });

    it("cancels an armed gesture if the pane resizes before release", async () => {
      const { store } = await mount(issues());
      const target = row("n1");
      const width = vi.spyOn(target, "clientWidth", "get").mockReturnValue(280);
      const touch = { pointerId: 1, isPrimary: true, pointerType: "touch", clientY: 100 };
      fireEvent.pointerDown(target, { ...touch, clientX: 220 });
      fireEvent.pointerMove(target, { ...touch, clientX: 80 });
      expect(target).toHaveAttribute("data-ready");
      width.mockReturnValue(400);
      fireEvent.pointerUp(target, { ...touch, clientX: 80 });
      expect(target).not.toHaveAttribute("data-swipe");
      expect(store.getState().swipes).toHaveLength(0);
    });

    it("disarms when the finger releases back inside the snap point after the last move event", async () => {
      const { api } = await mount(issues(), async () => ({ ok: true }));
      const target = document.querySelector<HTMLElement>(".ni-row[data-key]")!;
      vi.spyOn(target, "clientWidth", "get").mockReturnValue(220);
      const touch = { pointerId: 1, isPrimary: true, pointerType: "touch", clientY: 100 };
      fireEvent.pointerDown(target, { ...touch, clientX: 120 });
      fireEvent.pointerMove(target, { ...touch, clientX: 233 });
      expect(target).toHaveAttribute("data-ready");
      fireEvent.pointerUp(target, { ...touch, clientX: 155 });
      await act(() => vi.advanceTimersByTimeAsync(6000));
      expect(api.newIssue).not.toHaveBeenCalled();
      expect(target).toBeInTheDocument();
    });

    it("disarms a swipe if a transfer changes the launch target under the finger", async () => {
      const board = issues();
      const { api, emit } = await mount(board, async () => ({ ok: true }));
      const touch = { pointerId: 1, isPrimary: true, pointerType: "touch", clientY: 100 };
      const target = row("n1");
      vi.spyOn(target, "clientWidth", "get").mockReturnValue(220);
      fireEvent.pointerDown(target, { ...touch, clientX: 120 });
      fireEvent.pointerMove(target, { ...touch, clientX: 233 });
      expect(target).toHaveAttribute("data-ready");
      const moved = board.newIssues.map(i => i.id === "n1" ? { ...i, github: ghOpen("acme/gadgets", 17) } : i);
      await emit(issues({ rev: board.rev + 1, newIssues: moved }));
      expect(target).toHaveAttribute("data-stale");
      expect(target).not.toHaveAttribute("data-ready");
      fireEvent.pointerUp(target, { ...touch, clientX: 233 });
      await act(() => vi.advanceTimersByTimeAsync(6000));
      expect(api.newIssue).not.toHaveBeenCalled();
    });

    it("launches on a swipe from inside the row, never on one that starts at the screen's edge", async () => {
      const { api } = await mount(issues(), async () => ({ ok: true }));
      const target = document.querySelector<HTMLElement>(".ni-row[data-key]")!;
      vi.spyOn(target, "clientWidth", "get").mockReturnValue(220);
      const swipe = (from: number) => {
        fireEvent.pointerDown(target, { pointerId: 1, isPrimary: true, pointerType: "touch", clientX: from, clientY: 100 });
        fireEvent.pointerMove(target, { pointerId: 1, pointerType: "touch", clientX: from + 110, clientY: 100 });
        fireEvent.pointerUp(target, { pointerId: 1, pointerType: "touch", clientX: from + 110, clientY: 100 });
      };
      swipe(6);
      await settle();
      expect(api.newIssue).not.toHaveBeenCalled();
      swipe(120);
      await act(() => vi.advanceTimersByTimeAsync(4999));
      expect(api.newIssue).not.toHaveBeenCalled();
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(api.newIssue).toHaveBeenCalledTimes(1);
    });

    it("surfaces related running work honestly and flags full ticket capacity next to Launch", async () => {
      const report = newIssue("b1", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect", at: "2026-12-01T10:10:00Z", reason: "open", github: ghOpen("acme/ledger", 490) });
      await mount(
        issues({
          newIssues: [report],
          capacity: {
            slotsUsed: 30,
            slotsCap: 30,
            slotsFree: 0,
            activeWorkUsed: 24,
            activeWorkCap: 40,
            activeWorkFree: 16,
            activeRunningWorkers: 10,
            waitingPersonOpenTickets: 0,
            waitingPersonLaunchOffers: 0,
          },
          tree: [{ label: "ledger#101", repo: "acme/ledger", status: "running", title: "Split the sync engine's write path", thread: "th-101" }],
        }),
      );

      const deck = screen.getByLabelText("Focused report: ledger#490");
      expect(within(deck).getByText(/Possible overlap in ledger/)).toBeInTheDocument();
      expect(within(deck).getByText(/shares "sync"/)).toBeInTheDocument();
      expect(within(deck).getByRole("button", { name: /Inspect related running ticket ledger#101/ })).toBeInTheDocument();
      expect(within(deck).getByText("Ticket cap full - launch refused")).toBeInTheDocument();
    });

    it("aims s and e at the row that holds focus, not at another selected report", async () => {
      const { user, api } = await mount(issues(), async () => ({ ok: true }));
      expect(row("n1")).toHaveAttribute("data-active", "true");
      const other = within(row("n3")).getByRole("button", { name: "Inspect gizmo#7: Document gizmo" });
      vi.spyOn(other, "matches").mockReturnValue(false);
      act(() => other.focus());
      expect(row("n1")).toHaveAttribute("data-active", "true");
      await user.keyboard("e");
      await settle();
      expect(vi.mocked(api.newIssue).mock.calls).toEqual([["n3", "dismiss"]]);
      expect(status()).toBe("Dismissed gizmo#7.");
    });

    it("keeps marks, overlap and similar reports still while the pointer is in the pane", async () => {
      const at = (m: number) => new Date(NOW - m * 60_000).toISOString();
      const a1 = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters after opening a result", at: at(5), reason: "open", github: ghOpen("acme/atlas", 552) });
      const a2 = newIssue("a2", "acme/atlas", 551, { title: "Search loses filters when you go back", at: at(9), reason: "open", github: ghOpen("acme/atlas", 551) });
      const first = issues({ newIssues: [a1, a2] });
      const { emit } = await mount(first, async () => ({ ok: true }));
      fireEvent.pointerEnter(paneRoot());
      const head = () => document.querySelector(".ni-hd")!.getAttribute("aria-label");
      expect(head()).toBe("acme/atlas, 2 reports, 2 broken");

      const dismissed = { ...a2, dismissed: true, dismissedAt: at(0), disposition: "dismissed" as const, reason: "dismissed" as const };
      await emit(
        issues({
          newIssues: [a1],
          dismissedIssues: [dismissed],
          sense: { provider: "unridden", names: {}, asks: {}, reports: { a1: "upkeep" } },
          tree: [{ label: "atlas#400", repo: "acme/atlas", status: "running", title: "Reindex search on deploy", thread: "th-400" }],
        }),
      );
      expect(row("a2")).toHaveAttribute("data-gone", "");
      expect(head()).toBe("acme/atlas, 2 reports, 2 broken");
      expect(row("a1")).toHaveAttribute("data-tier", "2");
      expect(row("a1").querySelector(".ni-rel-chip")).toBeNull();
      const deck = screen.getByLabelText("Focused report: atlas#552");
      const sib = within(deck).getByRole("button", { name: /^atlas#551/ });
      expect(sib).toBeDisabled();
      expect(within(deck).queryByRole("button", { name: "Dismiss similar report atlas#551" })).toBeNull();

      fireEvent.pointerLeave(paneRoot());
      await settle();
      expect(row("a2")).toBeNull();
      expect(row("a1")).toHaveAttribute("data-tier", "0");
      expect(row("a1").querySelector(".ni-rel-chip")).toHaveTextContent("Possible overlap, running: atlas#400 · search?");
    });

    it("keeps the card on a report that leaves while the pointer is in the pane, and acts on nothing", async () => {
      const at = (m: number) => new Date(NOW - m * 60_000).toISOString();
      const a1 = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", at: at(5), reason: "open", github: ghOpen("acme/atlas", 552) });
      const a2 = newIssue("a2", "acme/jobs", 551, { title: "Document the retry queue", at: at(9), reason: "open", github: ghOpen("acme/jobs", 551) });
      const { api, emit, user } = await mount(issues({ newIssues: [a1, a2] }), async () => ({ ok: true }));
      fireEvent.pointerEnter(paneRoot());
      await emit(issues({ newIssues: [a2] }));

      const deck = screen.getByLabelText("Focused report: atlas#552");
      expect(deck.querySelector(".nf-reason")).toHaveTextContent("No longer in this list: gone");
      expect(deck.querySelector(".nf-pos")).toHaveTextContent("- / 1");
      expect(within(deck).getByRole("button", { name: "Next report" })).toBeEnabled();
      expect(within(deck).getByRole("button", { name: "Leave atlas#552 and move to next report" })).toBeEnabled();
      expect(within(deck).getByRole("button", { name: "Previous report" })).toBeDisabled();
      const launch = within(deck).getByRole("button", { name: /^Launch focused report atlas#552/ });
      const drop = within(deck).getByRole("button", { name: /^Dismiss focused report atlas#552/ });
      expect(launch).toHaveAttribute("aria-disabled", "true");
      expect(drop).toHaveAttribute("aria-disabled", "true");
      fireEvent.click(launch);
      fireEvent.click(drop);
      vi.spyOn(drop, "matches").mockReturnValue(false);
      act(() => drop.focus());
      await user.keyboard("s");
      await user.keyboard("e");
      expect(api.newIssue).not.toHaveBeenCalled();

      await user.keyboard("j");
      expect(screen.getByLabelText("Focused report: jobs#551")).toBeInTheDocument();
    });

    it("lets go of the pinned report once the pointer leaves", async () => {
      const a1 = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", reason: "open", github: ghOpen("acme/atlas", 552) });
      const a2 = newIssue("a2", "acme/jobs", 551, { title: "Document the retry queue", reason: "open", github: ghOpen("acme/jobs", 551) });
      const { emit } = await mount(issues({ newIssues: [a1, a2] }));
      fireEvent.pointerEnter(paneRoot());
      await emit(issues({ newIssues: [a2] }));
      expect(screen.getByLabelText("Focused report: atlas#552")).toBeInTheDocument();
      fireEvent.pointerLeave(paneRoot());
      await settle();
      expect(screen.getByLabelText("Focused report: jobs#551")).toBeInTheDocument();
    });

    it("says where a similar report went, and dismisses none from a card that left", async () => {
      const at = (m: number) => new Date(NOW - m * 60_000).toISOString();
      const [a1, a2, a3] = [
        newIssue("a1", "acme/atlas", 552, { title: "Search loses filters after opening a result", at: at(5), reason: "open", github: ghOpen("acme/atlas", 552) }),
        newIssue("a2", "acme/atlas", 551, { title: "Search loses filters after opening a tab", at: at(9), reason: "open", github: ghOpen("acme/atlas", 551) }),
        newIssue("a3", "acme/atlas", 550, { title: "Search loses filters after opening a page", at: at(12), reason: "open", github: ghOpen("acme/atlas", 550) }),
      ];
      const { api, emit } = await mount(issues({ newIssues: [a1, a2, a3] }), async () => ({ ok: true }));
      fireEvent.pointerEnter(paneRoot());
      await emit(issues({ newIssues: [a1, { ...a2, disposition: "closed", reason: "closed" }, a3] }));
      const deck = screen.getByLabelText("Focused report: atlas#552");
      expect(within(deck).getByText("closed", { selector: ".nf-mini-gone" })).toBeInTheDocument();
      await emit(issues({ newIssues: [a3] }));
      const drop = within(deck).getByRole("button", { name: "Dismiss similar report atlas#550" });
      expect(drop).toHaveAttribute("aria-disabled", "true");
      fireEvent.click(drop);
      expect(api.newIssue).not.toHaveBeenCalled();
    });

    it("does not say a ticket needs you while its request is snoozed", async () => {
      const report = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", reason: "open", github: ghOpen("acme/atlas", 552) });
      const tree = [{ label: "atlas#400", repo: "acme/atlas", status: "running", title: "Reindex search on deploy", thread: "th-400" }];
      const ask = card({ id: "c1", kind: "question", ticket: "th-400" });
      const { emit } = await mount(issues({ newIssues: [report], tree, cards: [{ ...ask, snoozedUntil: new Date(NOW + 3_600_000).toISOString() }] }));
      const overlap = () => within(screen.getByRole("region", { name: "Possible overlapping work" }));
      expect(overlap().getByRole("button", { name: /^Inspect related running ticket atlas#400/ })).toBeInTheDocument();
      await emit(issues({ newIssues: [report], tree, cards: [ask] }));
      expect(overlap().getByRole("button", { name: /^Inspect related needs you ticket atlas#400/ })).toBeInTheDocument();
    });

    it("shows a possible overlap beside work already done on the issue", async () => {
      const report = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", reason: "reopened", github: ghOpen("acme/atlas", 552), coveredBy: [mergedCover] });
      const tree = [
        { label: "atlas#400", repo: "acme/atlas", status: "running", title: "Reindex search on deploy", thread: "th-400" },
        { label: "widgets#22", repo: "acme/atlas", status: "running", title: "Search filters", thread: "th-22" },
      ];
      await mount(issues({ newIssues: [report], tree }));
      expect(screen.getByRole("region", { name: "Existing coverage" })).toBeInTheDocument();
      const overlap = within(screen.getByRole("region", { name: "Possible overlapping work" }));
      expect(overlap.getAllByRole("button").map((b) => b.getAttribute("aria-label"))).toEqual(["Inspect related running ticket atlas#400: Reindex search on deploy"]);
    });

    it("forgets an earlier Undo when the same report closes elsewhere", async () => {
      const base = issues();
      const { user, emit } = await mount(base, async () => ({ ok: true }));
      const title = within(row("n1")).getByRole("button", { name: /^Inspect widgets#21/ });
      vi.spyOn(title, "matches").mockReturnValue(false);
      act(() => title.focus());
      await user.keyboard("e");
      await settle();
      await user.keyboard("u");
      await settle();
      const [n1, ...rest] = base.newIssues;
      await emit(issues({ newIssues: [{ ...n1!, disposition: "closed", reason: "closed" }, ...rest] }));
      expect(row("n1")).toHaveAttribute("data-gone", "");
      expect(row("n1")).toHaveAttribute("data-outcome", "gone");
      expect(row("n1")).toHaveTextContent("widgets#21 closed");
    });

    it("holds the list for five seconds after a touch lifts", async () => {
      const a1 = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", reason: "open", github: ghOpen("acme/atlas", 552) });
      const a2 = newIssue("a2", "acme/jobs", 551, { title: "Document the retry queue", reason: "open", github: ghOpen("acme/jobs", 551) });
      const { emit } = await mount(issues({ newIssues: [a1, a2] }));
      const touch = (type: string) => {
        const e = new Event(type, { bubbles: type !== "pointerleave" });
        Object.defineProperty(e, "pointerType", { value: "touch" });
        act(() => void paneRoot().dispatchEvent(e));
      };
      touch("pointerdown");
      touch("pointerup");
      touch("pointerleave");
      await emit(issues({ newIssues: [a2] }));
      expect(row("a1")).toHaveAttribute("data-gone", "");
      await act(() => vi.advanceTimersByTimeAsync(4_900));
      expect(row("a1")).toHaveAttribute("data-gone", "");
      await act(() => vi.advanceTimersByTimeAsync(200));
      expect(row("a1")).toBeNull();
    });

    it("does not pull the selection back when a slow dismissal lands after you moved on", async () => {
      let land: (r: IssueReply) => void = () => undefined;
      const { user } = await mount(issues(), () => new Promise<IssueReply>((done) => (land = done)));
      const title = within(row("n1")).getByRole("button", { name: /^Inspect widgets#21/ });
      vi.spyOn(title, "matches").mockReturnValue(false);
      act(() => title.focus());
      await user.keyboard("e");
      fireEvent.click(row("n3"));
      expect(row("n3")).toHaveAttribute("data-active", "true");
      await act(async () => land({ ok: true }));
      await settle();
      expect(row("n3")).toHaveAttribute("data-active", "true");
    });

    it("drops Undo and Select mode when the shown reports change", async () => {
      const { user } = await mount(issues(), async () => ({ ok: true }));
      const title = within(row("n1")).getByRole("button", { name: /^Inspect widgets#21/ });
      vi.spyOn(title, "matches").mockReturnValue(false);
      act(() => title.focus());
      await user.keyboard("e");
      await settle();
      expect(screen.getAllByRole("button", { name: /^Undo/ }).length).toBeGreaterThan(0);
      await user.click(screen.getByRole("button", { name: /^All/ }));
      expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
    });

    it("splits Newest by age and steps from one group to the next", async () => {
      const at = (h: number) => new Date(NOW - h * 3_600_000).toISOString();
      const { user } = await mount(
        issues({
          newIssues: [
            newIssue("d", "acme/atlas", 1, { title: "Add export", at: at(2), reason: "open" }),
            newIssue("w", "acme/atlas", 2, { title: "Sync deletes rows", at: at(50), reason: "open" }),
            newIssue("o", "acme/jobs", 3, { title: "Upgrade the runner", at: at(400), reason: "open" }),
          ],
        }),
      );
      await user.click(screen.getByRole("button", { name: "Newest" }));
      expect(heads()).toEqual(["Last 24 hours", "Last 7 days", "Older"]);
      expect([...document.querySelectorAll(".ni-row")].map((r) => r.getAttribute("data-key"))).toEqual(["d", "w", "o"]);
      await user.click(screen.getByRole("button", { name: "Go to Last 7 days, 1 report" }));
      expect(document.activeElement).toBe(document.querySelector('.ni-hd[data-group="age:week"]'));
      expect(screen.queryByRole("button", { name: /^Go to Last 24 hours/ })).toBeNull();
    });

    it("underlines only the whole word behind a broken guess", async () => {
      await mount(issues({ newIssues: [newIssue("b", "acme/atlas", 1, { title: "Debug tool shows a bug", at: "2026-12-01T10:00:00Z", reason: "open" })] }));
      expect([...document.querySelectorAll(".nf-hit")].map((m) => m.textContent)).toEqual(["bug"]);
      expect(document.querySelector(".nf-title")).toHaveTextContent("Debug tool shows a bug");
    });

    it("does not underline an upkeep word in red", async () => {
      await mount(issues({ newIssues: [newIssue("u", "acme/atlas", 1, { title: "Upgrade the test runner", at: "2026-12-01T10:00:00Z", reason: "open" })] }));
      expect(document.querySelector(".nf-reason")).toHaveTextContent('Looks like upkeep: the title says "Upgrade"');
      expect(document.querySelector(".nf-hit")).toBeNull();
    });

    it("matches overlap counts between row chip and panel, labels PRs and needs-you tickets, and counts only listed lower-card items", async () => {
      const report = newIssue("b1", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect", at: "2026-12-01T10:10:00Z", reason: "open", github: ghOpen("acme/ledger", 490) });
      const otherReport = newIssue("b2", "acme/ledger", 466, { title: "Clear import status after rollback", at: "2026-12-01T09:00:00Z", reason: "open", github: ghOpen("acme/ledger", 466) });
      await mount(
        issues({
          newIssues: [report, otherReport],
          sense: { provider: "unridden", names: {}, asks: {}, reports: { b1: "broken", b2: "broken" } },
          cards: [
            { id: "c1", kind: "gate", label: "ledger#103", ticket: "th-103", link: null, text: "Merge?", handle: null, options: [], at: "2026-12-01T10:00:00Z", atLocal: "10:00", token: "t1", repo: null, project: null },
            { id: "c2", kind: "question", label: "ledger#102", ticket: "th-102", link: null, text: "Answer?", handle: null, options: [], at: "2026-12-01T10:00:00Z", atLocal: "10:00", token: "t2", repo: null, project: null },
          ],
          tree: [
            { label: "ledger#101", repo: "acme/ledger", status: "running", title: "Split the sync engine's write path", thread: "th-101", pr: { number: 150, state: "open" } },
            { label: "ledger#104", repo: "acme/ledger", status: "running", title: "Backfill sync cursors", thread: "th-104" },
            { label: "ledger#103", repo: "acme/ledger", status: "idle", title: "Retire the v1 sync endpoint", thread: "th-103", pr: { number: 152, state: "open" } },
            { label: "ledger#102", repo: "acme/ledger", status: "running", title: "Batch conflict resolution", thread: "th-102" },
          ],
        }),
      );

      expect(row("b1").querySelector(".ni-rel-chip")).toHaveTextContent("ledger#101 +2 · sync?");
      const deck = screen.getByLabelText("Focused report: ledger#490");
      expect(within(deck).getByText("PR #150")).toBeInTheDocument();
      expect(within(deck).getByText("PR #152")).toBeInTheDocument();
      expect(within(deck).getByText("needs you")).toBeInTheDocument();
      expect(within(deck).getAllByRole("button", { name: /^Inspect related / })).toHaveLength(3);

      const lower = screen.getByLabelText("More in ledger");
      expect(within(lower).getByText("Other open tickets in ledger")).toBeInTheDocument();
      expect(within(lower).getByText("1 needs you")).toBeInTheDocument();
      expect(within(lower).getByText("Other waiting reports in ledger")).toBeInTheDocument();
    });

    it("opens the worst report inline on a phone width and keeps a held row still when a worse report arrives", async () => {
      const rectSpy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
        if (this.classList.contains("ni-pane") || this.classList.contains("pane")) {
          return { width: 390, height: 844, top: 0, left: 0, right: 390, bottom: 844, x: 0, y: 0, toJSON: () => ({}) } as DOMRect;
        }
        return { width: 0, height: 0, top: 0, left: 0, right: 0, bottom: 0, x: 0, y: 0, toJSON: () => ({}) } as DOMRect;
      });
      try {
        const normal = newIssue("a1", "acme/atlas", 552, { title: "Search loses filters", at: "2026-12-01T10:10:00Z", reason: "open", github: ghOpen("acme/atlas", 552) });
        const upkeep = newIssue("a2", "acme/jobs", 547, { title: "Upgrade the test runner", at: "2026-12-01T10:20:00Z", reason: "open", github: ghOpen("acme/jobs", 547) });
        const { emit } = await mount(issues({ newIssues: [upkeep, normal] }));

        expect(row("a1")).toHaveAttribute("data-active", "true");
        expect(within(row("a1")).getByRole("button", { name: "Launch focused report atlas#552" })).toBeInTheDocument();
        expect(within(row("a1")).getByRole("button", { name: "Dismiss focused report atlas#552" })).toBeInTheDocument();

        row("a1").querySelector<HTMLElement>(".ni-t")!.focus();
        const worse = newIssue("w1", "acme/ledger", 490, { title: "Sync deletes pending invoices after a disconnect", at: "2026-12-01T10:25:00Z", reason: "open", github: ghOpen("acme/ledger", 490) });
        await emit(issues({ newIssues: [worse, upkeep, normal] }));

        expect(row("w1")).toBeNull();
        expect(row("a1")).toHaveAttribute("data-active", "true");
        expect([...document.querySelectorAll(".ni-row")].map((r) => r.getAttribute("data-key"))).toEqual(["a1", "a2"]);

        fireEvent.pointerLeave(paneRoot());
        await act(async () => row("a1").querySelector<HTMLElement>(".ni-t")!.blur());
        await settle();

        expect(row("w1")).toBeInTheDocument();
        expect([...document.querySelectorAll(".ni-row")].map((r) => r.getAttribute("data-key"))[0]).toBe("w1");
      } finally {
        rectSpy.mockRestore();
      }
    });
  });
});
