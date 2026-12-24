import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { flushSync } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { PhoneTabsContext } from "../layout/context";
import { TallyMarks } from "../layout/PaneFrame";
import { boardState, card } from "../test/fixtures";
import { flowWith, minsAgo, mountPane, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { IssuesInProgress, useIssuesSummary } from "./IssuesInProgress";
import { autoOpenGroups, groupCounts, issueLayout } from "./issues";
import { FlowIndex } from "./needs";
import { dispatchOf } from "./tickets";

function Summary() {
  const s = useIssuesSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text} ${s.urgency ?? ""}`}</p>;
}

function Host() {
  const [shown, setShown] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setShown((v) => !v)}>
        Switch tab
      </button>
      {shown ? <IssuesInProgress /> : null}
    </>
  );
}

const mount = (state: Partial<BoardState>, flow?: FlowView) =>
  mountPane(
    <>
      <Summary />
      <Host />
    </>,
    boardState(state),
    { flow },
  );

const group = (id: string) => document.querySelector<HTMLElement>(`[data-group="${id}"]`)!;
const head = (id: string) => group(id).querySelector<HTMLButtonElement>(".ix-hd")!;
const groupIds = () => [...document.querySelectorAll<HTMLElement>(".ix-list > [data-group]")].map((g) => g.dataset.group);
const rowKeys = (el: ParentNode) => [...el.querySelectorAll<HTMLElement>(".ix-row")].map((r) => r.dataset.key);
const row = (key: string) => document.querySelector<HTMLElement>(`.ix-row[data-key="${key}"]`)!;
const EPIC = "epic:acme/widgets#100";
const settle = () => act(() => vi.advanceTimersByTimeAsync(0));
const blocker = card({ id: "c9", kind: "blocker", ticket: "th-40", label: "ledger#40", text: "Add the deploy token, here: https://github.com/acme/ledger/issues/40" });

function epicTree() {
  return [
    ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
    ticket(12, { parentIssue: "acme/widgets#100", status: "running" }),
    ticket(50, { parentIssue: "acme/widgets#100", title: "Sub epic 50" }),
    ticket(13, { parentIssue: "acme/widgets#50" }),
    ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", title: "Ledger deploy" }),
    ticket(1, { repo: null, upAt: minsAgo(400), lastProgressAt: minsAgo(400) }),
    ticket(2, { repo: null }),
    ticket(3, { repo: null, status: "running" }),
  ];
}

describe("Issues in progress pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    localStorage.clear();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("says so when no ticket is open", async () => {
    await mount({ tree: [] });
    expect(screen.getByText("No open tickets. Launch an issue to start one.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Expand every group/ })).toBeNull();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None open");
  });

  it("shows readable ticket state counts in a folded group, worst first, and leaves out the epic watcher", async () => {
    const { user } = await mount({ tree: epicTree() });
    const counts = (gid: string) => [...head(gid).querySelectorAll<HTMLElement>("[data-count]")].map((n) => n.textContent?.replace(/^·/, ""));
    expect(counts(EPIC)).toEqual(["1 running", "2 idle"]);
    expect(counts("repo:acme/ledger")).toEqual(["1 idle"]);
    expect(head(EPIC).querySelector(".ix-hd-peek")).toHaveTextContent("Ticket 12");
    await user.click(head(EPIC));
    expect(counts(EPIC)).toEqual([]);
    expect(row("th-12")).toBeVisible();
  });

  it("times each ring by the work it belongs to", async () => {
    const tree = [
      ticket(12, {
        status: "idle",
        upAt: minsAgo(2),
        workers: [worker("w-a", { status: "running", upAt: minsAgo(45) }), worker("w-b", { status: "running", upAt: minsAgo(30) }), worker("w-c", { done: true, upAt: minsAgo(1) })],
      }),
    ];
    await mount({ tree });
    const ring = (at: string) => row("th-12").querySelector(`${at} .mark-fresh`)?.getAttribute("stroke-dasharray");
    expect(ring(".ix-mk")).toBe("30 60");
    expect(ring('[data-worker="w-a"]')).toBe("15 60");
  });

  it("names the moving work first on the phone and takes a tap to its row", async () => {
    const tree = [ticket(1, { repo: null, title: "Rotate the keys", status: "failed" }), ticket(12, { title: "feat(api): page the feed", workers: [worker("w-12", { status: "running" })] })];
    const flow = flowWith([rollup("run-1")], [node(12, "run-1")]);
    const { user } = await mountPane(
      <PhoneTabsContext.Provider value={true}>
        <IssuesInProgress />
      </PhoneTabsContext.Provider>,
      boardState({ flow: true, tree }),
      { flow },
    );
    const now = screen.getByRole("group", { name: "Moving now" });
    const show = within(now).getByRole("button", { name: "1 issue moving" });
    expect(show).toHaveAttribute("aria-expanded", "false");
    await user.click(show);
    expect(row("th-12")).not.toBeVisible();
    await user.click(within(now).getByRole("button", { name: /page the feed/ }));
    expect(show).toHaveAttribute("aria-expanded", "false");
    expect(row("th-12")).toBeVisible();
    expect(row("th-12")).toContainElement(document.activeElement as HTMLElement);
  });

  it("never calls one issue both moving and stalled, nor folds a stalled one with the idle", async () => {
    const quiet = (n: number, status: string) => ticket(n, { repo: null, project: null, issue: null, status, upAt: minsAgo(500), lastProgressAt: minsAgo(500), workers: status === "running" ? [worker(`w-${n}`, { status, upAt: minsAgo(500) })] : [] });
    await mountPane(
      <PhoneTabsContext.Provider value={true}>
        <Summary />
        <IssuesInProgress />
      </PhoneTabsContext.Provider>,
      boardState({ tree: [quiet(1, "running"), quiet(2, "idle")] }),
    );
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2 2 stalled/);
    expect(screen.queryByRole("group", { name: "Moving now" })).toBeNull();
    expect(document.querySelectorAll(".ix-row .ix-silent[data-stalled]")).toHaveLength(2);
  });

  it("stops counting an issue as moving once it stalls, without moving the open list under the pointer", async () => {
    const at = (n: number, mins: number) => ticket(n, { repo: null, project: null, issue: null, status: "running", upAt: minsAgo(mins), lastProgressAt: minsAgo(mins), workers: [worker(`w-${n}`, { status: "running", upAt: minsAgo(mins) })] });
    const { user, emit } = await mountPane(
      <PhoneTabsContext.Provider value={true}>
        <Summary />
        <IssuesInProgress />
      </PhoneTabsContext.Provider>,
      boardState({ tree: [at(1, 2), at(2, 3)] }),
    );
    const now = () => screen.getByRole("group", { name: "Moving now" });
    await user.click(within(now()).getByRole("button", { name: "2 issues moving" }));
    fireEvent.pointerEnter(screen.getByRole("list", { name: "Issues in progress" }));
    await emit(boardState({ rev: 2, tree: [at(1, 500), at(2, 3)] }));
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2 1 stalled/);
    expect(within(now()).getAllByRole("button").map((b) => b.textContent)).toEqual([expect.stringContaining("1 issue moving"), expect.stringMatching(/widgets#1 · not moving now$/), expect.stringMatching(/widgets#2$/)]);
  });

  it("leaves the moving line off the desktop panes", async () => {
    await mount({ tree: [ticket(3, { repo: null, status: "running" })] });
    expect(screen.queryByRole("group", { name: "Moving now" })).not.toBeInTheDocument();
  });

  it("groups by initiative with the attention group first and healthy groups folded", async () => {
    await mount({ tree: epicTree(), cards: [blocker] });
    expect(groupIds()).toEqual(["repo:acme/ledger", EPIC, "ad_hoc"]);
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    expect(head("repo:acme/ledger").querySelector(".ix-hd-r")).toHaveTextContent(/^1 ticket$/);
    expect(head("repo:acme/ledger")).toHaveAccessibleName(/^acme\/ledger, 1 ticket · 1 blocked$/);
    expect(head(EPIC)).toHaveAttribute("aria-expanded", "false");
    expect(head(EPIC)).toHaveTextContent("Epic 100");
    expect(head(EPIC)).toHaveTextContent("epic widgets#100");
    expect(head(EPIC)).toHaveTextContent("(widgets#100, widgets#12, widgets#50, widgets#13)");
    expect(head(EPIC)).toHaveTextContent("4 tickets · 1 running · 2 idle");
    expect(head("ad_hoc")).toHaveTextContent("Standalone");
    expect(screen.getByRole("button", { name: "Expand every group in Issues in progress" })).toHaveTextContent("Expand all");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^8 1 blocked · 1 stalled blocker$/);
  });

  it("leads an epic group with its watcher and contains sub-issues and nested sub-epics", async () => {
    const { user } = await mount({ tree: epicTree(), cards: [blocker] });
    await user.click(head(EPIC));
    expect(screen.getByRole("status")).toHaveTextContent("Epic 100 expanded.");
    expect(rowKeys(group(EPIC))).toEqual(["th-100", "th-12", "th-50", "th-13"]);
    const watcher = row("th-100");
    expect(watcher).toHaveAttribute("data-watcher");
    expect(watcher).toHaveAttribute("aria-label", "widgets#100, epic watcher, running");
    expect(watcher.querySelector(".ix-mk")).toHaveAttribute("data-lent");
    expect(within(watcher).getByText("epic watcher")).toBeInTheDocument();
    expect(within(watcher).getByText("Running")).toBeInTheDocument();
    expect(row("th-12")).toHaveAttribute("data-rel", "child");
    expect(within(row("th-12")).getByText("of widgets#100")).toHaveAttribute("data-hide", "wide");
    expect(row("th-13")).toHaveAttribute("data-rel", "nested");
    expect(within(row("th-13")).getByText("of widgets#50 → #100")).toBeInTheDocument();
    const sub = group(EPIC).querySelector<HTMLElement>(".ix-sub")!;
    expect(sub).toHaveTextContent("└─ Sub-epic widgets#50 (of widgets#100)");
    expect(sub.nextElementSibling).toBe(row("th-13"));
  });

  it("folds idle standalone tickets into one line and expands or folds every group", async () => {
    const tree = [...epicTree().slice(0, 5), ticket(1, { repo: null, upAt: minsAgo(40), lastProgressAt: minsAgo(40) }), ...epicTree().slice(6)];
    const { user } = await mount({ tree, cards: [blocker] });
    await user.click(screen.getByRole("button", { name: "Expand every group in Issues in progress" }));
    expect(screen.getByRole("status")).toHaveTextContent("Every group expanded in Issues in progress.");
    for (const id of groupIds()) expect(head(id!)).toHaveAttribute("aria-expanded", "true");
    const quiet = within(group("ad_hoc")).getByRole("button", { name: "Fold 2 idle tickets: widgets#1, widgets#2" });
    expect(quiet).toHaveAttribute("aria-expanded", "true");
    expect(rowKeys(group("ad_hoc"))).toEqual(["th-3", "th-1", "th-2"]);
    await user.click(quiet);
    expect(row("th-1")).not.toBeVisible();
    expect(row("th-3")).toBeVisible();
    expect(screen.getByRole("button", { name: "Expand every group in Issues in progress" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Expand every group in Issues in progress" }));
    await user.click(screen.getByRole("button", { name: "Fold healthy groups in Issues in progress" }));
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    expect(head(EPIC)).toHaveAttribute("aria-expanded", "false");
    expect(head("ad_hoc")).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByRole("status")).toHaveTextContent("Healthy groups folded in Issues in progress.");
  });

  it("keeps sibling sub-epic blocks in place while focus rests on a row", async () => {
    const tree = [
      ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
      ticket(50, { parentIssue: "acme/widgets#100", title: "Sub epic 50" }),
      ticket(60, { parentIssue: "acme/widgets#100", title: "Sub epic 60" }),
      ticket(21, { parentIssue: "acme/widgets#50", status: "running" }),
      ticket(31, { parentIssue: "acme/widgets#60", status: "running" }),
    ];
    const ask = (n: number) => card({ id: `c${n}`, ticket: `th-${n}`, label: `widgets#${n}` });
    const { emit } = await mount({ tree, cards: [ask(21)] });
    const was = rowKeys(group(EPIC));
    expect(was.indexOf("th-21")).toBeLessThan(was.indexOf("th-31"));
    const target = screen.getByRole("button", { name: "Inspect widgets#21: Ticket 21" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree, cards: [ask(31)] }));
    expect(rowKeys(group(EPIC))).toEqual(was);
    expect(target).toHaveFocus();
    act(() => target.blur());
    expect(rowKeys(group(EPIC)).indexOf("th-31")).toBeLessThan(rowKeys(group(EPIC)).indexOf("th-21"));
  });

  it("keeps rows under their sub-epic while focus rests on a row and a ticket moves to another sub-epic", async () => {
    const tree = (moved: boolean) => [
      ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
      ticket(50, { parentIssue: "acme/widgets#100", title: "Sub epic 50" }),
      ticket(60, { parentIssue: "acme/widgets#100", title: "Sub epic 60" }),
      ticket(21, { parentIssue: moved ? "acme/widgets#60" : "acme/widgets#50", status: "running" }),
      ticket(22, { parentIssue: "acme/widgets#50", status: "running" }),
      ticket(31, { parentIssue: "acme/widgets#60", status: "running" }),
    ];
    const ask = card({ id: "c21", ticket: "th-21", label: "widgets#21" });
    const { emit } = await mount({ tree: tree(false), cards: [ask] });
    const subs = () => [...group(EPIC).querySelectorAll(".ix-sub b")].map((b) => b.textContent);
    const was = rowKeys(group(EPIC));
    const wasSubs = subs();
    const target = screen.getByRole("button", { name: "Inspect widgets#22: Ticket 22" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree: tree(true), cards: [ask] }));
    expect(rowKeys(group(EPIC))).toEqual(was);
    expect(subs()).toEqual(wasSubs);
    expect(target).toHaveFocus();
    act(() => target.blur());
    expect(rowKeys(group(EPIC))).not.toEqual(was);
  });

  it("keeps a held row's indent when it leaves its sub-epic", async () => {
    const tree = (moved: boolean) => [
      ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
      ticket(50, { parentIssue: "acme/widgets#100", title: "Sub epic 50" }),
      ticket(21, { parentIssue: moved ? "acme/widgets#100" : "acme/widgets#50", status: "running" }),
      ticket(22, { parentIssue: "acme/widgets#50", status: "running" }),
    ];
    const ask = card({ id: "c22", ticket: "th-22", label: "widgets#22" });
    const { emit } = await mount({ tree: tree(false), cards: [ask] });
    expect(row("th-21")).toHaveAttribute("data-rel", "nested");
    const target = screen.getByRole("button", { name: "Inspect widgets#22: Ticket 22" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree: tree(true), cards: [ask] }));
    expect(row("th-21")).toHaveAttribute("data-rel", "nested");
    act(() => target.blur());
    expect(row("th-21")).toHaveAttribute("data-rel", "child");
  });

  it("keeps a held watcher's lent status live when a child fails", async () => {
    const tree = (failed: boolean) => [
      ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
      ticket(12, { parentIssue: "acme/widgets#100", status: failed ? "failed" : "running" }),
      ticket(13, { parentIssue: "acme/widgets#100", status: "running" }),
    ];
    const { emit, user } = await mount({ tree: tree(false) });
    if (head(EPIC).getAttribute("aria-expanded") === "false") await user.click(head(EPIC));
    expect(within(row("th-100")).getByText("Running")).toBeInTheDocument();
    const was = rowKeys(group(EPIC));
    const target = screen.getByRole("button", { name: "Inspect widgets#13: Ticket 13" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree: tree(true) }));
    expect(rowKeys(group(EPIC))).toEqual(was);
    expect(within(row("th-100")).getByText("Failed")).toBeInTheDocument();
    expect(row("th-100")).toHaveAttribute("aria-label", expect.stringMatching(/failed/i));
  });

  it("counts a child that waits behind Show new in a held watcher's status", async () => {
    const tree = (later: boolean) => [
      ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
      ticket(12, { parentIssue: "acme/widgets#100", status: later ? "running" : "failed" }),
      ticket(13, { parentIssue: "acme/widgets#100", status: "running" }),
      ...(later ? [ticket(14, { parentIssue: "acme/widgets#100", status: "failed" })] : []),
    ];
    const { emit, user } = await mount({ tree: tree(false) });
    if (head(EPIC).getAttribute("aria-expanded") === "false") await user.click(head(EPIC));
    expect(within(row("th-100")).getByText("Failed")).toBeInTheDocument();
    const target = screen.getByRole("button", { name: "Inspect widgets#13: Ticket 13" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree: tree(true) }));
    expect(rowKeys(group(EPIC))).not.toContain("th-14");
    expect(within(row("th-100")).getByText("Failed")).toBeInTheDocument();
  });

  it("keeps a held watcher's run line live", async () => {
    const flow = flowWith([rollup("run-1", { name: "Pane port" })], [node(100, "run-1"), node(12, "run-1"), node(13, "run-1")]);
    const tree = [
      ticket(100, { isEpicWatcher: true, status: "idle" }),
      ticket(12, { parentIssue: "acme/widgets#100", status: "running" }),
      ticket(13, { parentIssue: "acme/widgets#100", status: "running" }),
    ];
    const { emit, user } = await mount({ flow: true, tree }, flow);
    if (head("run-1").getAttribute("aria-expanded") === "false") await user.click(head("run-1"));
    expect(row("th-100").querySelector("[data-run]")).not.toHaveTextContent("needs you");
    const target = screen.getByRole("button", { name: "Inspect widgets#13: Ticket 13" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, flow: true, tree, cards: [card({ ticket: "th-12" })] }));
    expect(target).toHaveFocus();
    expect(row("th-100").querySelector("[data-run]")).toHaveTextContent("1 needs you");
  });

  it("keeps a ticket that goes idle in place while focus rests on another standalone ticket", async () => {
    const tree = (idle: boolean) => [ticket(1, { repo: null, status: idle ? "idle" : "running" }), ticket(2, { repo: null, status: "running" }), ticket(3, { repo: null, status: "running" })];
    const { emit } = await mount({ tree: tree(false) });
    if (head("ad_hoc").getAttribute("aria-expanded") === "false") fireEvent.click(head("ad_hoc"));
    const was = rowKeys(group("ad_hoc"));
    const target = screen.getByRole("button", { name: "Inspect widgets#2: Ticket 2" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree: tree(true) }));
    expect(rowKeys(group("ad_hoc"))).toEqual(was);
    expect(row("th-1")).toBeVisible();
    expect(within(group("ad_hoc")).queryByRole("button", { name: /idle ticket/ })).toBeNull();
    act(() => target.blur());
    expect(row("th-1")).not.toBeVisible();
  });

  it("gives a ticket that leaves and returns during a hold its slot back", async () => {
    const tree = [ticket(1, { repo: null, status: "running" }), ticket(2, { repo: null, status: "running" }), ticket(3, { repo: null, status: "running" })];
    const { emit } = await mount({ tree });
    if (head("ad_hoc").getAttribute("aria-expanded") === "false") fireEvent.click(head("ad_hoc"));
    const was = rowKeys(group("ad_hoc"));
    const target = screen.getByRole("button", { name: "Inspect widgets#3: Ticket 3" });
    act(() => target.focus());
    await emit(boardState({ rev: 2, tree: tree.slice(1) }));
    expect(rowKeys(group("ad_hoc"))).not.toContain("th-1");
    await emit(boardState({ rev: 3, tree }));
    expect(rowKeys(group("ad_hoc"))).toEqual(was);
    expect(target).toHaveFocus();
  });

  it("keeps every folded group's ticket sequence while the list holds and releases", async () => {
    const epic = (n: number, kids: number[]) => [
      ...kids.map((k, i) => ticket(k, { parentIssue: `acme/widgets#${n}`, status: i === kids.length - 1 ? "running" : "idle" })),
      ticket(n, { isEpicWatcher: true, status: "running", title: `Epic ${n}` }),
    ];
    const tree = [...epic(100, [13, 11, 12]), ...epic(200, [23, 21, 22]), ...epic(300, [33, 31, 32])];
    const { user } = await mount({ tree });
    const folded = ["epic:acme/widgets#100", "epic:acme/widgets#200"];
    const seen = () => folded.map((id) => [head(id).querySelector(".ix-hd-keys")?.textContent, head(id).getAttribute("aria-label")]);
    const was = seen();
    expect(was).toEqual([
      ["(widgets#12, widgets#100, widgets#13, widgets#11)", "Epic 100, 4 tickets · 1 running · 2 idle, collapsed (widgets#12, widgets#100, widgets#13, widgets#11)"],
      ["(widgets#22, widgets#200, widgets#23, widgets#21)", "Epic 200, 4 tickets · 1 running · 2 idle, collapsed (widgets#22, widgets#200, widgets#23, widgets#21)"],
    ]);
    const list = screen.getByRole("list", { name: "Issues in progress" });
    fireEvent.pointerEnter(list);
    expect(seen()).toEqual(was);
    fireEvent.pointerLeave(list);
    expect(seen()).toEqual(was);
    act(() => head("epic:acme/widgets#300").focus());
    expect(seen()).toEqual(was);
    act(() => head("epic:acme/widgets#300").blur());
    expect(seen()).toEqual(was);
    await user.click(head("epic:acme/widgets#300"));
    expect(head("epic:acme/widgets#300")).toHaveAttribute("aria-expanded", "true");
    expect(rowKeys(group("epic:acme/widgets#300"))).toEqual(["th-300", "th-32", "th-33", "th-31"]);
    expect(seen()).toEqual(was);
    await user.click(head("epic:acme/widgets#300"));
    expect(head("epic:acme/widgets#300")).toHaveAttribute("aria-expanded", "false");
    expect(seen()).toEqual(was);
    act(() => head("epic:acme/widgets#300").blur());
    fireEvent.pointerLeave(list);
    expect(seen()).toEqual(was);
  });

  it("stops a folded header's silent times at the last read while the board is offline", async () => {
    const { sources } = await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(300) }), ticket(40, { repo: "acme/ledger", lastProgressAt: minsAgo(180) })] });
    const said = () => ["repo:acme/widgets", "repo:acme/ledger"].map((id) => [head(id).querySelector(".ix-hd-s")?.textContent, head(id).querySelector(".ix-hd-keys")?.textContent]);
    const was = [["Stalled 5h", "(widgets#12 Idle 5h)"], ["Idle", "(widgets#40)"]];
    expect(said()).toEqual(was);
    await act(async () => {
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => void (await vi.advanceTimersByTimeAsync(2 * 3600_000)));
    expect(said()).toEqual(was);
  });

  it("keeps a folded group's ticket sequence while a held arrival waits and after it is shown", async () => {
    const tree = (later: boolean) => [
      ticket(13, { parentIssue: "acme/widgets#100" }),
      ticket(12, { parentIssue: "acme/widgets#100", status: "running" }),
      ticket(100, { isEpicWatcher: true, status: "running", title: "Epic 100" }),
      ...(later ? [ticket(14, { parentIssue: "acme/widgets#100" })] : []),
      ticket(23, { parentIssue: "acme/widgets#200" }),
      ticket(22, { parentIssue: "acme/widgets#200", status: "running" }),
      ticket(200, { isEpicWatcher: true, status: "running", title: "Epic 200" }),
    ];
    const { emit } = await mount({ tree: tree(false) });
    const keys = (id: string) => head(id).querySelector(".ix-hd-keys")?.textContent;
    const list = screen.getByRole("list", { name: "Issues in progress" });
    expect(keys(EPIC)).toBe("(widgets#12, widgets#100, widgets#13)");
    fireEvent.pointerEnter(list);
    await emit(boardState({ rev: 2, tree: tree(true) }));
    expect(keys(EPIC)).toBe("(widgets#12, widgets#100, widgets#13)");
    expect(keys("epic:acme/widgets#200")).toBe("(widgets#22, widgets#200, widgets#23)");
    fireEvent.click(screen.getByRole("button", { name: "Show 1 new in Issues in progress" }));
    expect(keys(EPIC)).toBe("(widgets#12, widgets#100, widgets#13, widgets#14)");
    expect(head(EPIC)).toHaveAccessibleName("Epic 100, 4 tickets · 1 running · 2 idle, collapsed (widgets#12, widgets#100, widgets#13, widgets#14)");
    expect(keys("epic:acme/widgets#200")).toBe("(widgets#22, widgets#200, widgets#23)");
  });

  it("folds healthy groups on Fold healthy while the pointer rests in the list", async () => {
    const { user } = await mount({ tree: epicTree(), cards: [blocker] });
    await user.click(screen.getByRole("button", { name: "Expand every group in Issues in progress" }));
    fireEvent.pointerEnter(screen.getByRole("list", { name: "Issues in progress" }));
    fireEvent.click(screen.getByRole("button", { name: "Fold healthy groups in Issues in progress" }));
    expect(head(EPIC)).toHaveAttribute("aria-expanded", "false");
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
  });

  it("groups by State and by Repo, remembers the choice, and folds healthy groups there too", async () => {
    const { user } = await mount({ tree: epicTree(), cards: [blocker] });
    await user.click(screen.getByRole("button", { name: "State" }));
    expect(screen.getByRole("button", { name: "State" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("status")).toHaveTextContent("Issues in progress grouped by state.");
    expect(localStorage.getItem("t3board.tixBy")).toBe("state");
    expect(groupIds()).toEqual(["blocked", "stalled", "run", "idle"]);
    expect(rowKeys(group("stalled"))).toEqual(["th-1"]);
    expect(head("run")).toHaveTextContent("Running");
    expect(head("run")).toHaveTextContent("3 tickets");
    expect(head("run")).not.toHaveTextContent("running");
    expect(rowKeys(group("run"))).toEqual(["th-100", "th-12", "th-3"]);
    expect(within(row("th-12")).getByText("of widgets#100")).toBeInTheDocument();
    expect(group("run").querySelector(".ix-sub")).toBeNull();
    expect(row("th-100")).not.toHaveAttribute("data-watcher");
    expect(head("idle")).toHaveAttribute("aria-expanded", "true");
    await user.click(screen.getByRole("button", { name: "Fold healthy groups in Issues in progress" }));
    expect(head("blocked")).toHaveAttribute("aria-expanded", "true");
    expect(head("idle")).toHaveAttribute("aria-expanded", "false");

    await user.click(screen.getByRole("button", { name: "Repo" }));
    expect(groupIds()).toEqual(["acme/ledger", "acme/widgets", ""]);
    expect(head("")).toHaveTextContent("No repository");
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    expect(screen.getByRole("button", { name: "Repo" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "State" }));
    expect(head("idle")).toHaveAttribute("aria-expanded", "false");
  });

  it("groups under flow initiatives with the run line and nested epics from the rollup", async () => {
    const init = rollup("run-1", {
      name: "Pane port",
      nestedEpics: [{ id: "acme/widgets#50", title: "Sub epic", parentId: "acme/widgets#100", openChildTickets: ["acme/widgets#13"] }],
    });
    const flow = flowWith([init], [node(100, "run-1"), node(12, "run-1"), node(13, "run-1")]);
    const tree = [
      ticket(100, { isEpicWatcher: true, status: "idle" }),
      ticket(12, { parentIssue: "acme/widgets#100", status: "running" }),
      ticket(13, { parentIssue: "acme/widgets#50" }),
    ];
    const { user } = await mount({ flow: true, tree }, flow);
    await user.click(head("run-1"));
    expect(head("run-1")).toHaveTextContent("Pane port");
    expect(head("run-1")).toHaveTextContent("run-1 · epic widgets#100");
    expect(head("run-1").querySelector(".ix-hd-r")).toHaveTextContent(/^3 tickets$/);
    expect(head("run-1")).toHaveAccessibleName(/3 tickets · 1 running · 1 idle · 2\/6 done/);
    expect(within(row("th-100")).getByText("epic watcher · run-1")).toBeInTheDocument();
    expect(within(row("th-100")).getByText("2/6 done · 1 running · 1 idle · 2 ready")).toHaveAttribute("data-run");
    expect(group("run-1").querySelector(".ix-sub")).toHaveTextContent("└─ Sub-epic widgets#50 Sub epic (of widgets#100)");
    expect(within(row("th-13")).getByText("of widgets#50 → #100")).toBeInTheDocument();
  });

  it("nests a child on a renamed repo's old-slug placeholder under its sub-epic by its live parent", async () => {
    const init = rollup("run-1", {
      name: "Pane port",
      nestedEpics: [{ id: "acme/widgets#50", title: "Sub epic", parentId: "acme/widgets#100", openChildTickets: ["acme/widgets#13"] }],
    });
    const placeholder = node(13, "run-1", { id: "acme/gadgets#13", repo: "acme/gadgets", state: null, parent: "acme/gadgets#50", liveParent: "acme/widgets#50" });
    const flow = flowWith([init], [node(100, "run-1"), placeholder]);
    const tree = [
      ticket(100, { isEpicWatcher: true, status: "idle" }),
      ticket(13, { issue: "acme/gadgets#13", label: "gadgets#13", repo: "acme/gadgets", parentIssue: "acme/gadgets#50" }),
    ];
    const { user } = await mount({ flow: true, tree }, flow);
    await user.click(head("run-1"));
    expect(row("th-13")).toHaveAttribute("data-rel", "nested");
    expect(group("run-1").querySelector(".ix-sub")).toHaveTextContent("└─ Sub-epic widgets#50 Sub epic (of widgets#100)");
    expect(within(row("th-13")).getByText("of widgets#50 → #100")).toBeInTheDocument();
  });

  it("keeps a renamed watcher in the rollup listing its thread and an uncovered ticket under its repo", async () => {
    const init = rollup("run-1", { name: "Pane port", ticketThreads: ["th-100", "th-12"] });
    const adHoc = rollup("ad_hoc", { kind: "ad_hoc", name: "Standalone", ticketThreads: ["th-7"] });
    const jira = rollup("epic:PROJ-8", { kind: "epic", name: "PROJ-8", ticketThreads: ["th-9"] });
    const moved = rollup("epic:acme/widgets#200", { kind: "epic", name: "Moved epic", ticketThreads: ["th-21"] });
    const flow = flowWith([init, adHoc, jira, moved], [node(100, "run-1", { ticket: null }), node(12, "run-1")]);
    const tree = [
      ticket(100, { issue: "acme/gadgets#100", label: "gadgets#100", repo: "acme/gadgets", isEpicWatcher: true, status: "idle" }),
      ticket(12, { parentIssue: "acme/widgets#100", status: "running" }),
      ticket(7, { issue: "acme/z#7", label: "z#7", repo: "acme/z" }),
      ticket(8, { issue: "PROJ-8", label: "PROJ-8", repo: null, tracker: "jira", parentIssue: "PROJ-1" }),
      ticket(9, { issue: "PROJ-9", label: "PROJ-9", repo: null, tracker: "jira", parentIssue: "PROJ-8" }),
      ticket(21, { issue: "acme/gadgets#21", label: "gadgets#21", repo: "acme/gadgets", parentIssue: "acme/gadgets#200" }),
    ];
    await mount({ flow: true, tree }, flow);
    expect([...groupIds()].sort()).toEqual(["epic:acme/widgets#200", "epic:proj-1", "repo:acme/z", "run-1"]);
    expect(rowKeys(group("run-1"))).toEqual(expect.arrayContaining(["th-100", "th-12"]));
  });

  it("shows no step on a ticket with a single PR", async () => {
    await mount({ tree: [ticket(12, { status: "running", progress: { step: 1, of: 1, merged: 0 }, workers: [worker("w-a", { status: "running" })] })] });
    expect(row("th-12").querySelector(".ix-step")).toBeNull();
  });

  it("shows a multi-PR ticket's step, a blocked ticket's holds, and the card jump", async () => {
    const flow = flowWith([], [node(41, null, { directUnlocksCount: 2, transitiveUnlocksCount: 5 })]);
    const tree = [
      ticket(12, {
        status: "running",
        progress: { step: 2, of: 3, merged: 1 },
        workers: [worker("w-a", { status: "running" }), worker("w-b"), worker("w-c", { done: true, label: "w-c label" })],
      }),
      ticket(41, { status: "failed" }),
      ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger" }),
    ];
    await mount({ flow: true, tree, cards: [blocker] }, flow);
    expect(within(row("th-12")).getByText("Step 2/3")).toHaveAttribute("title", "Step 2 of 3 · 1 merged");
    expect(row("th-12")).toHaveAttribute("data-step");
    expect(within(row("th-41")).getByText("Holds 2/5")).toBeInTheDocument();
    expect(within(row("th-41")).getByText("Failed")).toBeInTheDocument();
    const jump = within(row("th-40")).getByRole("button", { name: /View the blocker for ledger#40 in Needs you$/ });
    expect(jump).toHaveTextContent(/^Merge or hold\?$/);
    expect(jump).toHaveAttribute("data-tone", "fail");
    expect(row("th-40").querySelector(".mark.spill")).toBeNull();
  });

  it("gives each of two cards on one ticket its own numbered link", async () => {
    const gate = card({ id: "c8", token: "t8", ticket: "th-40", label: "ledger#40", text: "Merge https://github.com/acme/ledger/pull/95 at d4db97c?" });
    await mount({ tree: [ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger" })], cards: [blocker, gate] });
    const links = within(row("th-40")).getAllByRole("button", { name: /View the / });
    expect(links.map((b) => b.dataset.ask).sort()).toEqual(["c8", "c9"]);
    expect(new Set(links.map((b) => b.getAttribute("aria-label"))).size).toBe(2);
    expect(links.map((b) => b.textContent?.replace(/^View \w+ /, "")).sort()).toEqual(["1", "2"]);
  });

  it("counts the crew on the row and names every worker in the story", async () => {
    const tree = [
      ticket(12, {
        status: "running",
        workers: [worker("w-b", { label: "widgets#12 PR 2/2" }), worker("w-a", { label: "widgets#12 PR 1/2", status: "running" }), worker("w-c", { done: true, label: "widgets#12 PR 0" })],
      }),
    ];
    const { user } = await mount({ tree });
    await user.click(head("repo:acme/widgets"));
    const r = row("th-12");
    expect(r.querySelector(".ix-crew")).toHaveTextContent("2 workers");
    expect(r.querySelectorAll(".ix-crew svg")).toHaveLength(1);
    expect([...r.querySelectorAll<HTMLElement>(".story .ix-w")].map((w) => w.dataset.worker)).toEqual(["w-b", "w-a", "w-c"]);
  });

  it("unfolds a row into its story in place by button, row click and arrow keys", async () => {
    const { user } = await mount({ tree: [ticket(12, { status: "running", pr: pr(81) })] });
    await user.click(head("repo:acme/widgets"));
    const r = row("th-12");
    const story = r.querySelector<HTMLElement>(".story")!;
    const toggle = within(r).getByRole("button", { name: "Unfold widgets#12" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).toHaveAttribute("aria-controls", story.id);
    expect(story).toHaveAttribute("inert");
    expect(r.querySelector(".jr")).toHaveTextContent("Review stage, 3 of 4");
    expect(r.querySelector(".ix-stage")).toHaveTextContent("Review");
    await user.click(toggle);
    expect(within(r).getByRole("button", { name: "Fold widgets#12" })).toHaveAttribute("aria-expanded", "true");
    expect(story).not.toHaveAttribute("inert");
    expect(r).toHaveAttribute("data-open");
    fireEvent.keyDown(r, { key: "ArrowLeft" });
    expect(story).toHaveAttribute("inert");
    fireEvent.keyDown(r, { key: "ArrowRight" });
    expect(story).not.toHaveAttribute("inert");
    await user.click(r.querySelector(".ix-when")!);
    expect(story).toHaveAttribute("inert");
    expect(r).not.toHaveAttribute("data-inspected");
    await user.click(within(story).getByRole("button", { name: "Open widgets#12 in the inspector", hidden: true }));
    expect(r).toHaveAttribute("data-inspected", "true");
  });

  it("pauses, resumes and closes tickets through the API", async () => {
    const tree = [
      ticket(12, { status: "running", workers: [worker("w-p", { label: "widgets#12 PR 1/1", status: "paused", paused: true })] }),
      ticket(7, { status: "paused", paused: true }),
    ];
    const { user, api } = await mount({ tree });
    await user.click(screen.getByRole("button", { name: "Expand every group in Issues in progress" }));
    expect(within(row("th-12")).queryByRole("button", { name: "Close widgets#12" })).toBeNull();
    await user.click(within(row("th-12")).getByRole("button", { name: "Pause ticket widgets#12" }));
    expect(api.pauseLink).toHaveBeenCalledWith("th-12", true);
    await user.click(within(row("th-12")).getByRole("button", { name: "Resume worker widgets#12 PR 1/1" }));
    expect(api.pauseLink).toHaveBeenCalledWith("w-p", false);
    await user.click(within(row("th-7")).getByRole("button", { name: "Resume widgets#7" }));
    expect(api.pauseLink).toHaveBeenCalledWith("th-7", false);
    await user.click(within(row("th-7")).getByRole("button", { name: "Close widgets#7" }));
    expect(api.closeTicket).toHaveBeenCalledWith("th-7");
  });

  it("holds an action button while its request runs and shows a failure until closed", async () => {
    const tree = [ticket(7)];
    const { user, api } = await mount({ tree });
    let fail: (e: unknown) => void = () => {};
    vi.mocked(api.closeTicket).mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
    await user.click(head("repo:acme/widgets"));
    const close = within(row("th-7")).getByRole("button", { name: "Close widgets#7" });
    await user.click(close);
    expect(close).toHaveAttribute("aria-disabled", "true");
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    const again = within(row("th-7")).getByRole("button", { name: "Close widgets#7" });
    expect(again).toHaveAttribute("aria-disabled", "true");
    await user.click(again);
    expect(api.closeTicket).toHaveBeenCalledTimes(1);
    await act(async () => fail(new ApiError("http", "widgets#7 is still running.", 409, null)));
    expect(screen.getByRole("alert")).toHaveTextContent("widgets#7 is still running.");
    expect(again).not.toHaveAttribute("aria-disabled");
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("offers Retry and Drop on a pending launch and reports a failed relaunch", async () => {
    const tree = [
      ticket(8, { thread: null, joined: false, launch: "stuck", status: "stuck", launchId: "L8" }),
      ticket(9, { thread: "th-9", joined: false, launch: "joining", status: "launching", launchId: "L9" }),
    ];
    const { user, api } = await mount({ tree });
    expect(screen.getByRole("button", { name: "Fold healthy groups in Issues in progress" })).toBeInTheDocument();
    const stuck = row("pending:widgets#8");
    expect(within(stuck).getByText("did not start")).toHaveAttribute("data-stuck");
    expect(within(stuck).getByText("Launch did not start", { selector: ".ix-cause" })).toBeInTheDocument();
    expect(within(stuck).queryByRole("button", { name: /^Pause/ })).toBeNull();
    const joining = row("th-9");
    expect(within(joining).getByText("not joined yet")).toBeInTheDocument();
    expect(within(joining).queryByRole("button", { name: "Retry the launch of widgets#9" })).toBeNull();
    expect(within(joining).queryByRole("button", { name: /^(Pause|Close)/ })).toBeNull();

    await user.click(within(stuck).getByRole("button", { name: "Retry the launch of widgets#8" }));
    expect(api.pendingLaunch).toHaveBeenCalledWith("widgets#8", "retry", "L8");
    await settle();
    expect(screen.getByRole("status")).toHaveTextContent("Launching widgets#8 again.");
    await user.click(within(joining).getByRole("button", { name: "Drop the launch of widgets#9" }));
    expect(api.pendingLaunch).toHaveBeenCalledWith("widgets#9", "drop", "L9");
    await settle();
    expect(screen.getByRole("status")).toHaveTextContent("Dropped widgets#9's launch. Its slot is free.");

    vi.mocked(api.pendingLaunch).mockResolvedValueOnce({ dropped: null, launch: { ok: false, error: "no free slot" } });
    await user.click(within(stuck).getByRole("button", { name: "Retry the launch of widgets#8" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Could not launch widgets#8 again: no free slot");

    vi.mocked(api.pendingLaunch).mockResolvedValueOnce({ dropped: { label: "widgets#8" }, launch: { ok: false, error: "T3 refused" } });
    await user.click(within(stuck).getByRole("button", { name: "Retry the launch of widgets#8" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Dropped widgets#8, but launching it again failed: T3 refused");
  });

  it("relaunches by the service's label when the shown one drops Markdown", async () => {
    const label = "widgets: Fix `plain()` in [PR 81](https://github.com/acme/widgets/pull/81)";
    const twin = "widgets: Fix plain() in PR 81";
    const stuck = (n: number, over: string) => ticket(n, { thread: null, label: over, joined: false, launch: "stuck", status: "stuck", launchId: `L${n}` });
    const { user, api } = await mount({ tree: [stuck(8, label), stuck(9, twin)] });
    await user.click(within(row(`pending:${label}`)).getByRole("button", { name: `Retry the launch of ${twin}` }));
    expect(api.pendingLaunch).toHaveBeenCalledWith(label, "retry", "L8");
    await settle();
    expect(screen.getByRole("status")).toHaveTextContent(`Launching ${twin} again.`);
    await user.click(within(row(`pending:${twin}`)).getByRole("button", { name: `Drop the launch of ${twin}` }));
    expect(api.pendingLaunch).toHaveBeenLastCalledWith(twin, "drop", "L9");
    await settle();
    vi.mocked(api.pendingLaunch).mockResolvedValueOnce({ dropped: null, launch: { ok: false, error: "[PR 81](https://github.com/acme/widgets/pull/81) holds `main`" } });
    await user.click(within(row(`pending:${label}`)).getByRole("button", { name: `Retry the launch of ${twin}` }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent(`Could not launch ${twin} again: PR 81 holds main`);
  });

  it("inspects a ticket from its title, a worker, or its pull request chip", async () => {
    const tree = [ticket(12, { status: "running", pr: pr(81, { readiness: { checks: "passing", mergeStateStatus: "CLEAN" } }), workers: [worker("w-1", { status: "running" })] })];
    const { user, inspected } = await mount({ tree });
    await user.click(head("repo:acme/widgets"));
    await user.click(screen.getByRole("button", { name: "Inspect widgets#12: Ticket 12" }));
    expect(row("th-12")).toHaveAttribute("data-inspected", "true");
    await user.click(within(row("th-12")).getByText("w-1 label"));
    act(() => within(row("th-12")).getByRole("button", { name: "Inspect worker w-1 label, running" }).focus());
    await user.keyboard("{Enter}");
    const chip = within(row("th-12")).getByRole("link", { name: "PR #81 ready to merge for widgets#12" });
    expect(chip).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    expect(chip).toHaveTextContent("#81 ready");
    await user.click(chip);
    expect(inspected).toEqual([
      { kind: "ticket", key: "th-12", worker: null },
      { kind: "ticket", key: "th-12", worker: "w-1" },
      { kind: "ticket", key: "th-12", worker: "w-1" },
      { kind: "ticket", key: "th-12", worker: null },
    ]);
  });

  it("keeps the ticket's PR chip beside a merge card, links back to the card, and shows its last message otherwise", async () => {
    const gate = card({ ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" });
    const tree = [ticket(12, { pr: pr(81) }), ticket(14, { last: { kind: "report", head: "Built the pane, see https://github.com/acme/widgets/pull/90" } })];
    await mount({ tree, cards: [gate] });
    expect(within(row("th-12")).getByRole("link", { name: /^PR #81/ })).toBeInTheDocument();
    expect(within(row("th-12")).getByRole("button", { name: /View the decision for widgets#12 in Needs you$/ })).toHaveTextContent(/^Merge\?$/);
    expect(row("th-12")).not.toHaveTextContent("d4db97c");
    expect(within(row("th-14")).getByText("Built the pane, see #90")).toBeInTheDocument();
  });

  it("says how many tickets failed when no card asks about them", async () => {
    await mount({ tree: [ticket(12, { status: "stuck" }), ticket(13, { status: "running" })] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2 1 failed blocker$/);
  });

  const silent = (over: object = {}) => ticket(12, { status: "running", upAt: minsAgo(600), lastProgressAt: minsAgo(600), ...over });

  it("puts a stalled issue in its own State group, with the header's count", async () => {
    const { user } = await mount({ tree: [silent(), ticket(13, { status: "running" })] });
    await user.click(screen.getByRole("button", { name: /State/ }));
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2 1 stalled$/);
    expect(groupIds()).toEqual(["stalled", "run"]);
    expect(rowKeys(group("stalled"))).toEqual(["th-12"]);
    expect(head("stalled")).toHaveTextContent("Stalled");
  });

  it("does not judge silence while T3 Code cannot be read", async () => {
    const service = { ...boardState().service, t3: { ...boardState().service.t3, connected: false } };
    await mount({ service, tree: [silent()] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1\s*$/);
  });

  it("adds blocked and failed work into one red count that says what it holds", async () => {
    await mount({ tree: [ticket(12, { status: "stuck" }), ticket(13, { status: "running" })], cards: [card({ ticket: "th-13", kind: "blocker" })] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2 2 to fix blocker$/);
    render(<TallyMarks tallies={[{ tone: "blocker", n: 2, word: "to fix", parts: "1 blocked, 1 failed" }]} />);
    expect(screen.getByRole("img", { name: "2 to fix: 1 blocked, 1 failed" })).toHaveTextContent("2to fix");
  });

  it("keeps the asks in a watcher's run line", async () => {
    const flow = flowWith([rollup("run-1", { name: "Pane port" })], [node(100, "run-1"), node(12, "run-1")]);
    const tree = [ticket(100, { isEpicWatcher: true, status: "idle" }), ticket(12, { parentIssue: "acme/widgets#100", status: "running" })];
    const { user } = await mount({ flow: true, tree, cards: [card({ ticket: "th-12" })] }, flow);
    if (head("run-1").getAttribute("aria-expanded") === "false") await user.click(head("run-1"));
    expect(row("th-100").querySelector("[data-run]")).toHaveTextContent("1 needs you");
  });

  it("keeps an open run's done count in its header while the watcher shows an ask", async () => {
    const flow = flowWith([rollup("run-1", { name: "Pane port" })], [node(100, "run-1"), node(12, "run-1")]);
    const tree = [ticket(100, { isEpicWatcher: true, status: "idle" }), ticket(12, { parentIssue: "acme/widgets#100", status: "running" })];
    const { user } = await mount({ flow: true, tree, cards: [card({ ticket: "th-100", label: "widgets#100" })] }, flow);
    if (head("run-1").getAttribute("aria-expanded") === "false") await user.click(head("run-1"));
    expect(row("th-100").querySelector("[data-run]")).toBeNull();
    expect(head("run-1").querySelector(".ix-hd-r")).toHaveTextContent(/done$/);
  });

  it("names an untitled epic once in its group heading", async () => {
    const { user } = await mount({ tree: [ticket(12, { parentIssue: "acme/widgets#100", status: "running" })] });
    expect(head(EPIC).querySelector(".ix-hd-t")).toHaveTextContent(/^widgets#100$/);
    expect(head(EPIC).querySelector(".ix-hd-sub")).toHaveTextContent(/^epic$/);
    if (head(EPIC).getAttribute("aria-expanded") === "false") await user.click(head(EPIC));
    expect(within(row("th-12")).getByText("of widgets#100")).toHaveClass("sr");
  });

  it("drops the PR chip's state where the ticket's pill already says it", async () => {
    const review = pr(85, { readiness: { reviewDecision: "REVIEW_REQUIRED", checks: "passing", mergeStateStatus: "BLOCKED" } });
    const { user } = await mount({ tree: [ticket(15, { pr: pr(84) }), ticket(16, { status: "running", pr: pr(86) }), ticket(17, { pr: review })] });
    await user.click(head("repo:acme/widgets"));
    expect(within(row("th-17")).getByRole("link", { name: /^PR #85/ })).toHaveTextContent(/^#85$/);
    const quiet = within(row("th-15")).getByRole("link", { name: /^PR #84/ });
    expect(quiet).toHaveTextContent(/^#84$/);
    expect(quiet).toHaveAttribute("title", "PR #84 open");
    expect(within(row("th-15")).getByText("In review")).toBeInTheDocument();
    expect(within(row("th-16")).getByRole("link", { name: /^PR #86/ })).toHaveTextContent(/^#86 open$/);
    expect(head("repo:acme/widgets").querySelector(".ix-hd-r")).toHaveTextContent(/^3 tickets · 2 idle$/);
  });

  it("says a worker's failing pull request in words, approved or still in review", async () => {
    const failing = (n: number, reviewDecision: string) => pr(n, { readiness: { reviewDecision, checks: "failing", mergeStateStatus: "BLOCKED" } });
    const tree = [
      ticket(50, { status: "running", workers: [worker("w-50", { status: "running", pr: failing(70, "APPROVED") })] }),
      ticket(51, { status: "running", workers: [worker("w-51", { status: "running", pr: failing(71, "REVIEW_REQUIRED") })] }),
    ];
    const { user } = await mount({ tree });
    if (head("repo:acme/widgets").getAttribute("aria-expanded") === "false") await user.click(head("repo:acme/widgets"));
    const approved = within(row("th-50").querySelector<HTMLElement>(".ix-state")!).getByRole("link", { name: /^PR #70/ });
    expect(approved).toHaveTextContent(/^#70 failing$/);
    expect(approved.querySelector("[data-mark]")).toHaveAttribute("data-mark", "alert");
    expect(within(row("th-51").querySelector<HTMLElement>(".ix-state")!).getByRole("link", { name: /^PR #71/ })).toHaveTextContent(/^#71 CI failing$/);
  });

  it("names another repository's pull request with its owner and repository", async () => {
    const gate = card({ ticket: "th-48", text: "Merge https://github.com/acme/storefront/pull/807 at d4db97c?", label: "catalog#48" });
    const tree = [ticket(48, { issue: "acme/catalog#48", label: "catalog#48", repo: "acme/catalog", status: "running", pr: pr(807, { url: "https://github.com/acme/storefront/pull/807" }), progress: { step: 7, of: 8, merged: 6 } })];
    await mount({ tree, cards: [gate] });
    const r = row("th-48");
    expect(within(r).getByRole("link", { name: /^PR acme\/storefront#807/ })).toHaveTextContent("acme/storefront#807");
    expect(within(r).getByText("Step 7/8")).toBeInTheDocument();
    expect(within(r).getByText("Running")).toBeInTheDocument();
    expect(within(r).getByRole("button", { name: /View the decision for catalog#48 in Needs you$/ })).toBeInTheDocument();
  });

  it("keeps a group open under the focused row until focus leaves the list", async () => {
    const gate = card({ ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" });
    const { emit } = await mount({ tree: [ticket(12)], cards: [gate] });
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
    const row = screen.getByRole("button", { name: "Inspect widgets#12: Ticket 12" });
    act(() => row.focus());
    await emit(boardState({ rev: 2, tree: [ticket(12)], cards: [] }));
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
    expect(row).toHaveFocus();
    act(() => row.blur());
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "false");
  });

  it("lets focus move to another row when the list re-renders mid-move", async () => {
    const { user } = await mount({ tree: [ticket(12), ticket(13)] });
    await user.click(head("repo:acme/widgets"));
    const from = screen.getByRole("button", { name: "Inspect widgets#12: Ticket 12" });
    const to = screen.getByRole("button", { name: "Inspect widgets#13: Ticket 13" });
    act(() => from.focus());
    const list = screen.getByRole("list", { name: "Issues in progress" });
    Object.defineProperty(list, "scrollTop", { configurable: true, value: 120 });
    const landed: Element[] = [];
    const onIn = (e: FocusEvent) => landed.push(e.target as Element);
    const onOut = () => flushSync(() => list.dispatchEvent(new Event("scroll")));
    document.addEventListener("focusin", onIn, true);
    window.addEventListener("focusout", onOut, { once: true });
    act(() => to.focus());
    document.removeEventListener("focusin", onIn, true);
    expect(landed).toEqual([to]);
    expect(to).toHaveFocus();
  });

  it("keeps a group open when a live update lands while focus moves to one of its rows", async () => {
    const tree = [ticket(12), ticket(13)];
    const gate = card({ ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" });
    const { push } = await mount({ tree, cards: [gate] });
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
    act(() => screen.getByRole("button", { name: "Inspect widgets#12: Ticket 12" }).focus());
    const landed: Element[] = [];
    const onIn = (e: FocusEvent) => landed.push(e.target as Element);
    const onOut = () => flushSync(() => push(boardState({ rev: 2, tree, cards: [] })));
    document.addEventListener("focusin", onIn, true);
    window.addEventListener("focusout", onOut, { once: true });
    act(() => screen.getByRole("button", { name: "Inspect widgets#13: Ticket 13" }).focus());
    document.removeEventListener("focusin", onIn, true);
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
    expect(landed).toEqual([screen.getByRole("button", { name: "Inspect widgets#13: Ticket 13" })]);
  });

  describe("latest activity", () => {
    const PARENT = { kind: "note", head: "Investigating the release", at: "10:11", iso: minsAgo(19) };
    const fromWorker = (thread: string, label: string, head: string, mins: number, kind = "event") => ({ kind, head, at: "10:29", iso: minsAgo(mins), role: "worker", label, thread });
    const quiet = (latest: object, extra: Parameters<typeof ticket>[1] = {}) =>
      ticket(12, {
        upAt: minsAgo(19),
        lastProgressAt: minsAgo(1),
        last: PARENT,
        latest,
        workers: [worker("w-1", { label: "widgets#12 PR 1/2", upAt: minsAgo(1), pr: pr(42), status: "running" }), worker("w-2", { label: "widgets#12 PR 2/2", upAt: minsAgo(5), status: "running" })],
        ...extra,
      });
    const noteOfRow = () => row("th-12").querySelector(".ix-note");
    const ageOfRow = () => row("th-12").querySelector(".ix-age")?.getAttribute("title");

    it("shows a quiet parent's newer worker report with the worker's name and time", async () => {
      await mount({ tree: [quiet(fromWorker("w-1", "widgets#12 PR 1/2", "PR 1/2 opened: #42, checks pending", 1))] });
      expect(noteOfRow()).toHaveTextContent("PR 1/2: PR 1/2 opened: #42, checks pending");
      expect(noteOfRow()?.querySelector(".ix-by")).toHaveTextContent("PR 1/2:");
      expect(noteOfRow()).toHaveAttribute("title", "PR 1/2: PR 1/2 opened: #42, checks pending");
      expect(ageOfRow()).toBe(minsAgo(1));
      expect(row("th-12")).not.toHaveTextContent("Investigating the release");
    });

    it("names whichever of two workers spoke last", async () => {
      await mount({ tree: [quiet(fromWorker("w-2", "widgets#12 PR 2/2", "Tests green", 3, "note"))] });
      expect(noteOfRow()).toHaveTextContent("PR 2/2: Tests green");
      expect(ageOfRow()).toBe(minsAgo(3));
    });

    it("shows a newer parent message, or the parent's on a tie, without a worker's name", async () => {
      const own = { kind: "note", head: "Both PRs are open", at: "10:30", iso: minsAgo(0), role: "ticket", label: "widgets#12", thread: "th-12" };
      await mount({ tree: [quiet(own, { last: own })] });
      expect(noteOfRow()).toHaveTextContent(/^Both PRs are open$/);
      expect(noteOfRow()?.querySelector(".ix-by")).toBeNull();
      expect(ageOfRow()).toBe(minsAgo(0));
    });

    it("keeps an open card's link and time ahead of the latest activity", async () => {
      const gate = card({ ticket: "th-12", at: minsAgo(7), text: "Merge https://github.com/acme/widgets/pull/42 at d4db97c?" });
      await mount({ tree: [quiet(fromWorker("w-1", "widgets#12 PR 1/2", "Tests green", 1, "note"))], cards: [gate] });
      expect(noteOfRow()).toBeNull();
      expect(within(row("th-12")).getByRole("button", { name: /View the decision for widgets#12 in Needs you$/ })).toBeInTheDocument();
      expect(ageOfRow()).toBe(minsAgo(7));
    });

    it("reads a worker's dismissed gate as dismissed under the worker's name", async () => {
      const gate = { ...fromWorker("w-1", "widgets#12 PR 1/2", "**ACTION NEEDED:** decide the review finding, here: https://github.com/acme/widgets/pull/42", 2, "gate"), dismissed: true };
      await mount({ tree: [quiet(gate)] });
      expect(noteOfRow()).toHaveTextContent(/^PR 1\/2: Dismissed: /);
    });

    it("shows a worker's gate that no card has answered as it was sent, and an answered one as answered", async () => {
      const gate = fromWorker("w-1", "widgets#12 PR 1/2", "PR 1/2 ready to merge: #42, head d4db97c, checks passed, here: https://github.com/acme/widgets/pull/42", 2, "gate");
      const { emit } = await mount({ tree: [quiet(gate)] });
      expect(noteOfRow()).toHaveTextContent(/^PR 1\/2: PR 1\/2 ready to merge: #42/);
      expect(noteOfRow()).not.toHaveTextContent("Answered");
      await emit(boardState({ rev: 2, tree: [quiet({ ...gate, answered: true })] }));
      expect(noteOfRow()).toHaveTextContent(/^PR 1\/2: Answered: /);
    });

    it("leaves the row as it was when the same state arrives again", async () => {
      const tree = () => [quiet(fromWorker("w-1", "widgets#12 PR 1/2", "PR 1/2 opened: #42, checks pending", 1))];
      const { emit, api } = await mount({ tree: tree() });
      const before = [noteOfRow()?.textContent, ageOfRow()];
      await emit(boardState({ rev: 2, tree: tree() }));
      expect([noteOfRow()?.textContent, ageOfRow()]).toEqual(before);
      expect(api.runAction).not.toHaveBeenCalled();
    });

    it("names no worker beside a watcher's run line", async () => {
      const flow = flowWith([rollup("run-1", { name: "Pane port" })], [node(100, "run-1"), node(12, "run-1")]);
      const latest = fromWorker("w-9", "widgets#100 PR 1/1", "Tests green", 1, "note");
      const tree = [ticket(100, { isEpicWatcher: true, status: "idle", latest }), ticket(12, { parentIssue: "acme/widgets#100", status: "running" })];
      const { user } = await mount({ flow: true, tree, cards: [card({ ticket: "th-12" })] }, flow);
      if (head("run-1").getAttribute("aria-expanded") === "false") await user.click(head("run-1"));
      expect(row("th-100").querySelector("[data-run]")).toHaveTextContent("1 needs you");
      expect(row("th-100").querySelector(".ix-by")).toBeNull();
    });
  });

  describe("live updates", () => {
    const list = () => screen.getByRole("list", { name: "Issues in progress" });
    const base = () => [ticket(12, { status: "running" }), ticket(13)];

    it("flashes a ticket that arrives while the list is live", async () => {
      const { user, emit } = await mount({ tree: base() });
      await user.click(head("repo:acme/widgets"));
      act(() => (document.activeElement as HTMLElement).blur());
      fireEvent.pointerLeave(list());
      await emit(boardState({ rev: 2, tree: [...base(), ticket(14)] }));
      expect(row("th-14")).toHaveAttribute("data-arrive");
      expect(row("th-12")).not.toHaveAttribute("data-arrive");
    });

    it("holds a new ticket while the pointer is over the list, then shows it from N new and focuses it", async () => {
      const { user, emit } = await mount({ tree: base() });
      await user.click(head("repo:acme/widgets"));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [...base(), ticket(14)] }));
      expect(row("th-14")).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: "Show 1 new in Issues in progress" }));
      expect(row("th-14")).toHaveAttribute("data-arrive");
      expect(document.activeElement).toBe(row("th-14"));
      expect(screen.queryByRole("button", { name: /new in Issues in progress/ })).toBeNull();
    });

    it("keeps a stand-in line for a ticket that leaves while held", async () => {
      const { user, emit } = await mount({ tree: [...base(), ticket(14)] });
      await user.click(head("repo:acme/widgets"));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [ticket(12, { status: "running", done: true }), ticket(14)] }));
      const lines = () => [...group("repo:acme/widgets").querySelectorAll<HTMLElement>("[data-key]")].map((el) => (el.dataset.gone === undefined ? el.dataset.key : el.textContent));
      expect(lines()).toEqual(["widgets#12 finished and moved to Done", "widgets#13 left the board", "th-14"]);
      await act(() => vi.advanceTimersByTimeAsync(4000));
      expect(lines()).toEqual(["th-14"]);
    });

    it("expires a held ticket's stand-in even when the timer wakes early", async () => {
      const { user, emit } = await mount({ tree: base() });
      await user.click(head("repo:acme/widgets"));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [ticket(13)] }));
      vi.setSystemTime(Date.now() - 1);
      await act(() => vi.advanceTimersByTimeAsync(4000));
      expect(list().querySelector("[data-gone]")).toHaveTextContent("widgets#12 left the board");
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(list().querySelector("[data-gone]")).toBeNull();
    });

    it("drops the stand-ins and shows held tickets once the pointer leaves", async () => {
      const { user, emit } = await mount({ tree: base() });
      await user.click(head("repo:acme/widgets"));
      act(() => (document.activeElement as HTMLElement).blur());
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [ticket(13), ticket(14)] }));
      expect(group("repo:acme/widgets").querySelector("[data-gone]")).toHaveTextContent("widgets#12 left the board");
      fireEvent.pointerLeave(list());
      expect(group("repo:acme/widgets").querySelector("[data-gone]")).toBeNull();
      expect(row("th-14")).not.toBeNull();
    });
  });

  describe("row menu", () => {
    it("opens on right click with the ticket's actions and runs them", async () => {
      const tree = [
        ticket(12, {
          status: "running",
          link: "https://app.t3.codes/threads/p/th-12",
          pr: pr(81),
          last: { kind: "note", head: "Ready for review" },
          workers: [worker("w-b", { label: "widgets#12 PR 2/2" }), worker("w-a", { label: "widgets#12 PR 1/2", status: "running" }), worker("w-c", { done: true, label: "widgets#12 PR 0" })],
        }),
      ];
      const { user, api, inspected } = await mount({ tree });
      await user.click(head("repo:acme/widgets"));
      fireEvent.contextMenu(row("th-12").querySelector(".ix-note")!, { clientX: 20, clientY: 30 });
      const menu = screen.getByRole("menu", { name: "Actions for widgets#12" });
      expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Unfold the story", "Open thread", "Open PR #81", "Pause ticket"]);
      expect(within(menu).getByRole("menuitem", { name: "Open thread widgets#12" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-12");
      expect(within(menu).getByRole("menuitem", { name: /^PR #81 / })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
      await user.click(within(menu).getByRole("menuitem", { name: "Pause ticket widgets#12" }));
      expect(api.pauseLink).toHaveBeenCalledWith("th-12", true);
      fireEvent.contextMenu(row("th-12").querySelector(".ix-note")!);
      await user.click(screen.getByRole("menuitem", { name: "Unfold widgets#12" }));
      expect(row("th-12")).toHaveAttribute("data-open");
      fireEvent.contextMenu(row("th-12").querySelector(".ix-note")!);
      expect(screen.getByRole("menuitem", { name: "Fold widgets#12" })).toHaveTextContent("Fold the story");
      await user.click(screen.getByRole("menuitem", { name: /^Inspect widgets#12/ }));
      expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: null });
    });

    it("opens from the keyboard with Go to card, Close, Retry and Drop where the row has them", async () => {
      const tree = [ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger" }), ticket(8, { thread: null, joined: false, launch: "stuck", status: "stuck", launchId: "L8" })];
      const { user, api } = await mount({ tree, cards: [blocker] });
      const t = row("th-40").querySelector<HTMLElement>(".ix-t")!;
      t.focus();
      fireEvent.keyDown(t, { key: "F10", shiftKey: true });
      const menu = screen.getByRole("menu", { name: "Actions for ledger#40" });
      expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Unfold the story", "Go to card", "Pause", "Close ticket"]);
      await user.keyboard("{Escape}");
      expect(document.activeElement).toBe(t);
      fireEvent.keyDown(row("pending:widgets#8").querySelector(".ix-act")!, { key: "ContextMenu" });
      const stuck = screen.getByRole("menu", { name: "Actions for widgets#8" });
      expect(within(stuck).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Unfold the story", "Retry launch", "Drop launch"]);
      await user.click(within(stuck).getByRole("menuitem", { name: "Drop the launch of widgets#8" }));
      expect(api.pendingLaunch).toHaveBeenCalledWith("widgets#8", "drop", "L8");
    });
  });

  it("shows the current activity label beside the existing state while keeping the note visible", async () => {
    const tree = [
      ticket(12, {
        status: "running",
        latest: {
          handle: "m20",
          kind: "note",
          head: "Tests passed, now reading review comments",
          activity: "review",
          iso: minsAgo(1),
          at: "14:00",
          thread: "th-12",
          label: "widgets#12",
          role: "ticket",
        },
      }),
      ticket(13, {
        status: "running",
        latest: {
          handle: "m21",
          kind: "event",
          head: "PR opened #82",
          activity: "review",
          iso: minsAgo(2),
          at: "13:59",
          thread: "th-13",
          label: "widgets#13",
          role: "ticket",
        },
      }),
    ];
    await mount({ tree });
    const r12 = row("th-12");
    expect(within(r12).getByText("Running")).toBeInTheDocument();
    expect(r12.querySelector(".ix-activity")).toHaveTextContent("Review");
    expect(r12.querySelector(".ix-note")).toHaveTextContent("Tests passed, now reading review comments");
    expect(row("th-13").querySelector(".ix-activity")).toBeNull();
  });

  it("keeps the activity chip visible on an epic watcher row alongside its run summary", async () => {
    const flow = flowWith([rollup("run-1", { name: "Pane port" })], [node(100, "run-1"), node(12, "run-1")]);
    const tree = [
      ticket(100, {
        isEpicWatcher: true,
        status: "running",
        latest: {
          handle: "m30",
          kind: "note",
          head: "Tests passed, now reading review comments",
          activity: "review",
          iso: minsAgo(1),
          at: "14:00",
          thread: "th-100",
          label: "widgets#100",
          role: "ticket",
        },
      }),
      ticket(12, { parentIssue: "acme/widgets#100", status: "running" }),
    ];
    const { user } = await mount({ flow: true, tree }, flow);
    if (head("run-1").getAttribute("aria-expanded") === "false") await user.click(head("run-1"));
    const watcher = row("th-100");
    expect(watcher.querySelector("[data-run]")).not.toBeNull();
    expect(watcher.querySelector(".ix-activity")).toHaveTextContent("Review");
    expect(watcher).toHaveTextContent("Tests passed, now reading review comments");
  });

  it("keeps the classified note visible beside card links when a ticket has an open card", async () => {
    const tree = [
      ticket(12, {
        status: "running",
        latest: {
          handle: "m31",
          kind: "note",
          head: "Tests passed, now reading review comments",
          activity: "review",
          iso: minsAgo(1),
          at: "14:00",
          thread: "th-12",
          label: "widgets#12",
          role: "ticket",
        },
      }),
    ];
    await mount({ tree, cards: [card({ id: "c12", kind: "gate", ticket: "th-12", label: "widgets#12" })] });
    const r12 = row("th-12");
    expect(r12.querySelector(".ix-activity")).toHaveTextContent("Review");
    expect(r12.querySelector(".ix-needs")).toHaveTextContent(/^Merge\?$/);
    expect(r12.querySelector(".ix-note")).toHaveTextContent("Tests passed, now reading review comments");
  });

  it("reflows rows by container width", () => {
    const css = readFileSync(resolve(__dirname, "issues.css"), "utf8");
    const blocks = new Map([...css.matchAll(/@container pane \(([^)]+)\) \{([\s\S]*?)\n\}/g)].map((m) => [m[1], m[2] ?? ""]));
    expect(css).toMatch(/\.ix-list \{[^}]*overflow: auto/);
    expect(blocks.get("max-width: 360px")).toMatch(/\.ix-seg-btn \{[^}]*flex: 1 1 0/);
    expect(blocks.get("max-width: 220px")).toMatch(/\.ix-seg \{ flex-direction: column; \}/);
    expect(blocks.get("max-width: 220px")).toMatch(/\.ix-age \{ display: none; \}/);
  });

  it("auto-opens PR trouble and active groups only when they fit whole, handles 40 issues, and sums counts by ticket", () => {
    const tree = [
      ticket(12, { repo: "acme/alpha", issue: "acme/alpha#12", label: "alpha#12", status: "running" }),
      ticket(20, { repo: "acme/beta", issue: "acme/beta#20", label: "beta#20", status: "idle" }),
      ticket(30, { repo: "acme/gamma", issue: "acme/gamma#30", label: "gamma#30", status: "running", pr: { url: "https://github.com/acme/gamma/pull/30", number: 30, state: "open", verdict: "checksFailing" } }),
    ];
    const d = dispatchOf(tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    const L = issueLayout(d, "initiative", { fx: new FlowIndex(null), cards: [], tree });
    expect([...autoOpenGroups(L.groups, 0)]).toEqual([]);
    expect([...autoOpenGroups(L.groups, 130)]).toEqual([]);
    expect([...autoOpenGroups(L.groups, 160)]).toEqual(["repo:acme/gamma"]);
    expect([...autoOpenGroups(L.groups, 360)].sort()).toEqual(["repo:acme/alpha", "repo:acme/beta", "repo:acme/gamma"]);
    const alpha = L.groups.find((g) => g.id === "repo:acme/alpha")!;
    const gamma = L.groups.find((g) => g.id === "repo:acme/gamma")!;
    expect(groupCounts(alpha, "initiative").map((c) => c.label)).toEqual(["1 running"]);
    expect(groupCounts(gamma, "initiative").map((c) => c.label)).toEqual(["1 CI failing"]);
    const mixed = [
      ticket(40, { repo: "acme/delta", issue: "acme/delta#40", label: "delta#40", status: "running", pr: pr(40, { verdict: "checksFailing" }) }),
      ticket(41, { repo: "acme/delta", issue: "acme/delta#41", label: "delta#41", status: "running", pr: pr(41, { verdict: "conflict" }) }),
      ticket(42, { repo: "acme/delta", issue: "acme/delta#42", label: "delta#42", status: "running" }),
    ];
    const countsFor = (rows: typeof mixed) => groupCounts(issueLayout(dispatchOf(rows, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW }), "initiative", { fx: new FlowIndex(null), cards: [], tree: rows }).groups[0]!, "initiative").map((c) => c.label);
    expect(countsFor(mixed)).toEqual(["2 to fix", "1 running"]);
    expect(countsFor(mixed.slice(1))).toEqual(["1 in conflict", "1 running"]);
    const failing = { isDraft: false, checks: "failing", mergeStateStatus: "BLOCKED", reviewDecision: null };
    expect(
      countsFor([
        ticket(43, { repo: "acme/delta", issue: "acme/delta#43", label: "delta#43", status: "paused", paused: true, pr: pr(43, { verdict: "checksFailing" }) }),
        ticket(44, { repo: "acme/delta", issue: "acme/delta#44", label: "delta#44", status: "idle", pr: pr(44, { verdict: undefined, state: "merged", readiness: failing }) }),
      ]),
    ).toEqual(["1 paused", "1 idle"]);
    const alphaStalled = groupCounts(alpha, "initiative", () => true).map((c) => [c.label, c.state]);
    expect(alphaStalled).toEqual([["1 stalled", "pause"]]);
    expect(groupCounts(gamma, "initiative", () => true).map((c) => c.label)).toEqual(["1 CI failing"]);
    expect(groupCounts(alpha, "state", () => true).map((c) => c.label)).toEqual(["1 stalled"]);
    const chosen = new Map([["repo:acme/alpha", true]]);
    expect([...autoOpenGroups(L.groups, 160, { chosen })]).toEqual(["repo:acme/alpha"]);
    expect([...autoOpenGroups(L.groups, 160, { chosen: new Map([["repo:acme/gamma", false]]) })]).toEqual(["repo:acme/alpha"]);
    const forty = Array.from({ length: 40 }, (_, i) => ticket(100 + i, { repo: `acme/r${i % 8}`, issue: `acme/r${i % 8}#${100 + i}`, label: `r${i % 8}#${100 + i}`, status: i % 2 === 0 ? "running" : "idle" }));
    const d40 = dispatchOf(forty, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    const L40 = issueLayout(d40, "initiative", { fx: new FlowIndex(null), cards: [], tree: forty });
    expect(autoOpenGroups(L40.groups, 280).size).toBe(0);
    expect(autoOpenGroups(L40.groups, 500).size).toBe(1);
    const css = readFileSync(resolve(__dirname, "issues.css"), "utf8");
    expect(css).toMatch(/\.ix-silent\[data-stalled\] \+ \.ix-age \{[^}]*color: var\(--pause\)/);
    expect(css).not.toMatch(/\.ix-hd-w\[data-stall\]/);
  });

  it("counts a broken pull request beside the ticket's main one in the same words for eyes and screen readers", async () => {
    const clean = { isDraft: false, checks: "passing", mergeStateStatus: "BLOCKED", reviewDecision: null };
    const tree = [
      ticket(12, {
        status: "running",
        pr: pr(80, { verdict: "open" }),
        workers: [
          worker("w-1", { label: "widgets#12 PR 1/2", status: "running", otherPrs: [pr(81, { verdict: "checksFailing", readiness: { ...clean, checks: "failing" } })] }),
          worker("w-2", { label: "widgets#12 PR 2/2", done: true, pr: pr(82, { verdict: "conflict", readiness: { ...clean, mergeStateStatus: "DIRTY" } }) }),
        ],
      }),
      ticket(13, { status: "running" }),
    ];
    await mount({ tree });
    const h = head("repo:acme/widgets");
    expect(h.querySelector(".ix-counts")).toHaveTextContent("1 CI failing·1 running");
    expect(h.getAttribute("aria-label")).toMatch(/^acme\/widgets, 2 tickets · 1 CI failing · 1 running, collapsed/);
    expect(h.querySelector(".ix-hd-r")).toHaveTextContent("2 tickets · 1 CI failing · 1 running");
    expect([...row("th-12").querySelectorAll(".ix-state .ix-pr")].map((a) => a.getAttribute("href"))).toEqual(["https://github.com/acme/widgets/pull/81", "https://github.com/acme/widgets/pull/82"]);
  });

  it("keeps what the fold button does while focus rests on it, then offers what fits the board", async () => {
    const tree = [ticket(12, { status: "running" })];
    const { emit } = await mount({ tree });
    fireEvent.click(head("repo:acme/widgets"));
    const button = screen.getByRole("button", { name: "Fold healthy groups in Issues in progress" });
    act(() => button.focus());
    await emit(boardState({ rev: 2, tree: [...tree, ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo" })] }));
    expect(head("repo:acme/gizmo")).toHaveAttribute("aria-expanded", "false");
    expect(button).toHaveAccessibleName("Fold healthy groups in Issues in progress");
    act(() => button.blur());
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(button).toHaveAccessibleName("Expand every group in Issues in progress");
  });

  it("does not count a pull request in the merge queue as broken when its own checks fail", async () => {
    const readiness = { isDraft: false, checks: "failing", mergeStateStatus: "BLOCKED", reviewDecision: "APPROVED" };
    await mount({ tree: [ticket(12, { status: "running", pr: pr(81, { state: "queued", verdict: "queued", readiness }) })] });
    expect(head("repo:acme/widgets").querySelector(".ix-counts")).toHaveTextContent(/^1 running$/);
    expect(row("th-12")).not.toHaveTextContent("CI failing");
  });

  it("keeps an idle Standalone ticket with a broken pull request in sight", async () => {
    await mount({ tree: [ticket(1, { repo: null }), ticket(2, { repo: null, pr: pr(81, { verdict: "checksFailing" }) })] });
    if (head("ad_hoc").getAttribute("aria-expanded") === "false") fireEvent.click(head("ad_hoc"));
    expect(row("th-2")).toBeVisible();
    expect(row("th-2")).toHaveTextContent("CI failing");
    expect(row("th-1")).not.toBeVisible();
  });

  it("counts idle Standalone tickets you unfolded toward the room a group takes", () => {
    const tree = [ticket(1), ticket(2), ticket(3), ticket(12, { issue: "acme/gamma#12", label: "gamma#12", repo: "acme/gamma", status: "running" })];
    const flow = new FlowIndex(null);
    const L = issueLayout(dispatchOf(tree, [], flow, { stallThresholdMins: 240, now: NOW }), "initiative", { fx: flow, cards: [], tree });
    const standalone = { ...L.groups[0]!, id: "ad_hoc", items: L.groups[0]!.items.map((x) => ("r" in x && x.r ? { ...x, r: { ...x.r, quiet: true } } : x)) };
    const groups = [standalone, L.groups.find((g) => g.id === "repo:acme/gamma")!];
    const chosen = new Map([["ad_hoc", true]]);
    expect(autoOpenGroups(groups, 170, { chosen }).has("repo:acme/gamma")).toBe(true);
    expect(autoOpenGroups(groups, 170, { chosen, quietOpen: (id) => id === "ad_hoc" }).has("repo:acme/gamma")).toBe(false);
    expect(autoOpenGroups(groups, 170, { chosen, headOf: () => 60 }).has("repo:acme/gamma")).toBe(false);
  });

  it("calls the same pull requests broken in the row and the header, says how many more there are, and opens the one you press", async () => {
    const at = (over: object) => ({ isDraft: false, checks: "passing", mergeStateStatus: "BLOCKED", reviewDecision: null, ...over });
    const tree = [
      ticket(12, {
        status: "running",
        workers: [
          worker("w-1", {
            label: "widgets#12 PR 1/2",
            status: "running",
            pr: pr(80, { verdict: "draft", readiness: at({ isDraft: true, checks: "failing" }) }),
            otherPrs: [pr(81, { verdict: "changes", readiness: at({ reviewDecision: "CHANGES_REQUESTED", checks: "failing" }) }), pr(82, { verdict: "checksFailing", readiness: at({ checks: "failing" }) }), pr(83, { verdict: "conflict", readiness: at({ mergeStateStatus: "DIRTY" }) })],
          }),
        ],
      }),
    ];
    const { user, inspected } = await mount({ tree });
    expect(head("repo:acme/widgets").querySelector(".ix-counts")).toHaveTextContent("1 to change");
    await user.click(head("repo:acme/widgets"));
    const shown = [...row("th-12").querySelectorAll(".ix-state .ix-pr")];
    expect(shown.map((a) => a.getAttribute("href"))).toEqual(["https://github.com/acme/widgets/pull/81", "https://github.com/acme/widgets/pull/82"]);
    await user.click(shown[1]!);
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: "w-1", pr: "https://github.com/acme/widgets/pull/82" });
    const more = screen.getByRole("button", { name: "Inspect widgets#12: 1 more pull request to fix" });
    expect(more).toHaveTextContent("+1");
    expect(more).toHaveAttribute("title", expect.stringContaining("#83"));
    await user.click(more);
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: null });
  });

  it("keeps the owner's fold over automatic opening, freezes on resize while the pointer rests on a row, and formats crew and silence clearly", async () => {
    const callbacks: ResizeObserverCallback[] = [];
    let height = 420;
    const origRO = globalThis.ResizeObserver;
    class MockRO {
      constructor(cb: ResizeObserverCallback) {
        callbacks.push(cb);
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    vi.stubGlobal("ResizeObserver", MockRO);
    const origClientHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get() {
        return this.classList.contains("pane-body") || this.querySelector(":scope > .ix-pane") ? height : 0;
      },
    });
    try {
      const crewWorkers = Array.from({ length: 9 }, (_, i) => worker(`w-${i}`, { label: `widgets#12 PR 1/2 ${i + 1}`, status: "running", upAt: minsAgo(1) }));
      const tree = [
        ticket(12, { repo: "acme/widgets", issue: "acme/widgets#12", label: "widgets#12", status: "running", workers: crewWorkers }),
        ticket(20, { repo: "acme/gizmo", issue: "acme/gizmo#20", label: "gizmo#20", status: "idle", lastProgressAt: minsAgo(49 * 60 + 1) }),
      ];
      const { user } = await mount({ tree });
      expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
      expect(head("repo:acme/gizmo")).toHaveAttribute("aria-expanded", "true");
      expect(row("th-12").querySelector(".ix-crew")).toHaveTextContent("9 workers");
      expect(row("th-20").querySelector(".ix-silent")).toHaveTextContent("stalled");
      expect(row("th-20").querySelector(".ix-age")).toHaveTextContent(/^49h$/);
      expect(row("th-12").querySelector(".ix-silent")).toBeNull();

      await user.click(head("repo:acme/gizmo"));
      expect(head("repo:acme/gizmo")).toHaveAttribute("aria-expanded", "false");
      expect(head("repo:acme/gizmo").querySelector(".ix-hd-w")).toHaveTextContent("Stalled, silent 49h");
      height = 600;
      act(() => callbacks.forEach((cb) => cb([], {} as ResizeObserver)));
      expect(head("repo:acme/gizmo")).toHaveAttribute("aria-expanded", "false");

      head("repo:acme/gizmo").blur();
      const list = document.querySelector<HTMLElement>(".ix-list")!;
      fireEvent.pointerEnter(list);
      height = 120;
      act(() => callbacks.forEach((cb) => cb([], {} as ResizeObserver)));
      expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");

      const pane = document.querySelector<HTMLElement>(".ix-pane")!;
      const byState = screen.getByRole("button", { name: "Initiative" });
      act(() => byState.focus());
      fireEvent.pointerLeave(list);
      fireEvent.pointerLeave(pane);
      await act(() => vi.advanceTimersByTimeAsync(1100));
      expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");

      act(() => byState.blur());
      act(() => callbacks.forEach((cb) => cb([], {} as ResizeObserver)));
      await act(() => vi.advanceTimersByTimeAsync(60_000));
      expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "false");
    } finally {
      vi.stubGlobal("ResizeObserver", origRO);
      if (origClientHeight) Object.defineProperty(HTMLElement.prototype, "clientHeight", origClientHeight);
      else delete (HTMLElement.prototype as { clientHeight?: number }).clientHeight;
    }
  });
});
