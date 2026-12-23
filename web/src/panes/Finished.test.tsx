import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card, newIssue } from "../test/fixtures";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { PaneNavContext } from "../layout/nav";
import { minsAgo, mountPane, NOW, pr, ticket } from "../test/tickets";
import { Finished, useFinishedSummary } from "./Finished";

function Summary() {
  const s = useFinishedSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text}`}</p>;
}

function archive(over: Partial<BoardState> = {}): BoardState {
  return boardState({
    tree: [
      ticket(12, { done: true, title: "Add retry", pr: pr(81, { state: "merged" }), link: "https://example.test/t/12" }),
      ticket(13, { done: true, title: "Wire export", repo: "acme/gizmo" }),
      ticket(14, { title: "Still running", status: "running" }),
    ],
    settled: {
      tickets: [{ ...(ticket(5, { title: "Old work" }) as object), settledIso: minsAgo(90), settledAt: "01:00" } as JsonValue],
      asks: [{ id: "a2", question: "How do I deploy?", answer: "Use the **tag** workflow.\nThen watch CI.", link: "https://example.test/t/a2" }] as unknown as JsonValue[],
    },
    counts: { cards: 0, tickets: 3, running: 1, settled: 2, newIssues: 0, closedAsks: 0 },
    ...over,
  });
}

const mount = (state: BoardState) =>
  mountPane(
    <>
      <Summary />
      <div className="pane-body">
        <Finished />
      </div>
    </>,
    state,
  );

const doneList = () => screen.getByRole("list", { name: "Done tickets" });

describe("Finished pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    window.history.replaceState(null, "", "#activity");
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("lists finished tickets with Settle, and Settle all done", async () => {
    const { api, user, inspected } = await mount(archive());
    expect(screen.getByRole("tab", { name: "Done, 2" })).toHaveAttribute("aria-selected", "true");
    const items = within(doneList()).getAllByRole("listitem");
    expect(items.map((r) => r.getAttribute("aria-label"))).toEqual(["widgets#12, done", "widgets#13, done"]);
    expect(within(items[0]!).getByRole("link", { name: "PR #81 merged for widgets#12" })).toBeInTheDocument();
    await user.click(within(items[0]!).getByRole("button", { name: "Inspect widgets#12: Add retry" }));
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: null });
    await user.click(screen.getByRole("button", { name: "Settle widgets#13" }));
    expect(api.settleTicket).toHaveBeenCalledWith("th-13", true);
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("status")).toHaveTextContent("Settled widgets#13.");
    await user.click(screen.getByRole("button", { name: "Settle all done" }));
    expect(api.settleDone).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to settle");
  });

  it("links a Done row's issue, pull request and parent issue", async () => {
    const tree = [ticket(12, { done: true, pr: pr(81, { state: "merged" }), parentIssue: "acme/widgets#100" })];
    await mount(archive({ tree }));
    const row = within(doneList()).getAllByRole("listitem")[0]!;
    expect(row.querySelector(".fin-ids")).toHaveTextContent(/^of #100$/);
    expect(within(row).getByRole("link", { name: "Issue acme/widgets#12 for widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/12");
    expect(row.querySelectorAll('a[href="https://github.com/acme/widgets/pull/81"]')).toHaveLength(1);
    expect(within(row).getByRole("link", { name: "PR #81 merged for widgets#12" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    expect(within(row).getByRole("link", { name: "Parent issue acme/widgets#100 for widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/100");
  });

  it("retains both identifiers if a Done label names a different repository", async () => {
    const tree = [ticket(12, { done: true, repo: "acme/other", label: "other#12", issue: "acme/widgets#12" })];
    await mount(archive({ tree }));
    const row = within(doneList()).getByRole("listitem");
    expect(row.querySelector(".fin-l")).toHaveTextContent("other#12");
    expect(within(row).getByRole("link", { name: "Issue acme/widgets#12 for other#12 on GitHub" })).toHaveTextContent("acme/widgets#12");
  });

  it("names each Done row's change on its own forge", async () => {
    const mr = pr(48, { state: "merged", url: "https://gitlab.acme.example/group/gizmo/-/merge_requests/48" });
    const tree = [
      ticket(12, { done: true, pr: pr(81, { state: "merged" }) }),
      ticket(7, { done: true, tracker: "gitlab", label: "gizmo#7", issue: "gitlab.acme.example/group/gizmo#7", repo: "gitlab.acme.example/group/gizmo", pr: mr }),
    ];
    await mount(archive({ tree }));
    const [hub, lab] = within(doneList()).getAllByRole("listitem");
    const hubPr = within(hub!).getByRole("link", { name: "PR #81 merged for widgets#12" });
    expect(hubPr).toHaveTextContent("#81 merged");
    const labPr = within(lab!).getByRole("link", { name: "MR !48 merged for gizmo#7 on GitLab" });
    expect(labPr).toHaveTextContent("!48 merged");
    expect(labPr).toHaveAttribute("href", "https://gitlab.acme.example/group/gizmo/-/merge_requests/48");
    expect(lab).not.toHaveTextContent(/PR|GitHub|#48/);
    expect(within(hub!).queryByText(/GitHub|GitLab/)).toBeNull();
    fireEvent.contextMenu(lab!.querySelector(".fin-age")!);
    expect(within(screen.getByRole("menu", { name: "Actions for gizmo#7" })).getByRole("menuitem", { name: "MR !48 merged for gizmo#7 on GitLab" })).toHaveTextContent(/^Open MR !48 on GitLab$/);
  });

  it("opens a Done row's menu with Inspect, its links and Settle", async () => {
    const { user, api, inspected } = await mount(archive());
    const row = within(doneList()).getAllByRole("listitem")[0]!;
    fireEvent.contextMenu(row.querySelector(".fin-age")!);
    const menu = screen.getByRole("menu", { name: "Actions for widgets#12" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Open thread", "Open PR #81", "Settle"]);
    expect(within(menu).getByRole("menuitem", { name: "Open thread widgets#12" })).toHaveAttribute("href", "https://example.test/t/12");
    await user.click(within(menu).getByRole("menuitem", { name: "Settle widgets#12" }));
    expect(api.settleTicket).toHaveBeenCalledWith("th-12", true);
    const t = row.querySelector<HTMLElement>("button.fin-t")!;
    t.focus();
    fireEvent.keyDown(t, { key: "F10", shiftKey: true });
    await user.click(screen.getByRole("menuitem", { name: "Inspect widgets#12: Add retry" }));
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: null });
    await user.click(screen.getByRole("tab", { name: "Settled, 2" }));
    fireEvent.contextMenu(screen.getByRole("list", { name: "Settled tickets and asks" }).querySelector(".fin-row")!);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("searches Done and Settled and says when nothing matches", async () => {
    const { user } = await mount(archive({ counts: { cards: 0, tickets: 3, running: 1, settled: 9, newIssues: 0, closedAsks: 0 } }));
    const find = screen.getByRole("searchbox", { name: "Search Done and Settled" });
    await user.type(find, "gizmo");
    expect(within(doneList()).getAllByRole("listitem")).toHaveLength(1);
    expect(screen.getByRole("tab", { name: "Done, 1/2" })).toBeInTheDocument();
    await user.clear(find);
    await user.type(find, "nothing here");
    expect(screen.getByText("No finished tickets match the search.")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(find).toHaveValue("");
  });

  it("offers search once more than five items are finished, and keeps it while someone is using it", async () => {
    const many = (settled: number) => archive({ counts: { cards: 0, tickets: 3, running: 1, settled, newIssues: 0, closedAsks: 0 } });
    const { emit, user } = await mount(many(3));
    expect(screen.queryByRole("searchbox", { name: "Search Done and Settled" })).toBeNull();
    await emit(many(4));
    const find = screen.getByRole("searchbox", { name: "Search Done and Settled" });
    await user.click(find);
    await emit(many(3));
    expect(find).toHaveFocus();
  });

  it("does not push the list down with a search box while it is in use", async () => {
    const many = (settled: number) => archive({ counts: { cards: 0, tickets: 3, running: 1, settled, newIssues: 0, closedAsks: 0 } });
    const { emit } = await mount(many(2));
    const pane = document.querySelector(".fin-pane")!;
    fireEvent.pointerEnter(pane);
    await emit(many(9));
    expect(screen.queryByRole("searchbox", { name: "Search Done and Settled" })).toBeNull();
    fireEvent.pointerLeave(pane);
    await act(() => vi.advanceTimersByTimeAsync(6000));
    expect(screen.getByRole("searchbox", { name: "Search Done and Settled" })).toBeInTheDocument();
  });

  it("gives a row the commit and method of its own pull request only", async () => {
    const note = (handle: string, thread: string, head: string, repo: string) => ({ handle, label: "w", ticket: thread, head, kind: "note", iso: minsAgo(4), repo });
    const mr = pr(48, { state: "merged", url: "https://gitlab.acme.example/group/gizmo/-/merge_requests/48", repository: "group/gizmo" });
    const tree = [ticket(12, { done: true, pr: pr(81, { state: "merged" }) }), ticket(13, { done: true, pr: pr(82, { state: "merged" }) }), ticket(7, { done: true, repo: "group/gizmo", label: "gizmo#7", pr: mr })];
    const feed = [
      note("a", "th-12", "Merged #80 at abc0000 (squash)", "acme/widgets"),
      note("b", "th-12", "Merged #81 at 80487d8 (rebase)", "acme/widgets"),
      note("c", "th-13", "Merged other/gizmo#82 at f1023ce (squash)", "acme/widgets"),
      note("d", "th-7", "Merged !48 at 1234567 (merge)", "group/gizmo"),
    ] as unknown as JsonValue[];
    await mount(archive({ tree, feed }));
    const rows = within(doneList()).getAllByRole("listitem");
    expect(rows[0]).toHaveTextContent("80487d8 · rebase");
    expect(rows[1]).not.toHaveTextContent(/f1023ce|squash/);
    expect(rows[2]).toHaveTextContent("1234567 · merge");
  });

  it("shows settled tickets and asks with Restore", async () => {
    const { api, user } = await mount(archive());
    await user.click(screen.getByRole("tab", { name: "Settled, 2" }));
    expect(window.location.hash).toBe("#activity-settled");
    const list = screen.getByRole("list", { name: "Settled tickets and asks" });
    const items = within(list).getAllByRole("listitem");
    expect(items[0]).toHaveTextContent("settled 1h 30m");
    await user.click(within(items[0]!).getByRole("button", { name: "Restore widgets#5" }));
    expect(api.settleTicket).toHaveBeenCalledWith("th-5", false);
    expect(within(items[1]!).getByRole("link", { name: 'Open thread for the question "How do I deploy?"' })).toBeInTheDocument();
    const all = within(items[1]!).getByRole("button", { name: 'Show all of the answer to "How do I deploy?"' });
    await user.click(all);
    expect(all).toHaveAttribute("aria-expanded", "true");
    await user.click(within(items[1]!).getByRole("button", { name: 'Restore the question "How do I deploy?"' }));
    expect(api.settleAsk).toHaveBeenCalledWith("a2", false);
  });

  it("draws board reference tokens in a settled answer", async () => {
    const asks = [{ id: "a3", question: "What shipped?", at: "2026-12-01T10:00:00Z", answer: "[[ticket:widgets#12]] merged [[pr:widgets#81]]." }] as unknown as JsonValue[];
    const { user } = await mount(archive({ settled: { ...archive().settled, asks } }));
    await user.click(screen.getByRole("tab", { name: /^Settled/ }));
    const row = within(screen.getByRole("list", { name: "Settled tickets and asks" })).getAllByRole("listitem").find((el) => el.textContent?.includes("What shipped?"))!;
    expect(row.querySelector(".fin-a")).toHaveTextContent("widgets#12 merged #81.");
    expect(within(row).getByRole("link", { name: "Open thread widgets#12, done" })).toHaveAttribute("href", "https://example.test/t/12");
    expect(within(row).getByRole("link", { name: /^Open PR #81, / })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  });

  it("resolves a card token against the time the answer came, not the question", async () => {
    const asks = [{ id: "a4", question: "What waits?", at: "2026-12-01T09:00:00Z", answeredAt: "2026-12-01T11:00:00Z", answer: "Only [[card:b7]]." }] as unknown as JsonValue[];
    const cards = [card({ id: "b7", ticket: "th-12", at: "2026-12-01T10:00:00Z" })];
    const { user } = await mount(archive({ cards, settled: { ...archive().settled, asks } }));
    await user.click(screen.getByRole("tab", { name: /^Settled/ }));
    const row = within(screen.getByRole("list", { name: "Settled tickets and asks" })).getAllByRole("listitem").find((el) => el.textContent?.includes("What waits?"))!;
    expect(row.querySelector('[data-ref="card"]')).not.toBeNull();
  });

  it("resolves a card raised in the same second as a settled local answer", async () => {
    const at = "2026-12-01T10:00:00Z";
    const asks = [
      { id: "a5", question: "What needs me?", at, answeredAt: at, thread: "", answer: "1. [[card:b7]]", local: { intent: "needsMe", provider: "typesafe" } },
      { id: "a6", question: "What waits?", at, answeredAt: at, answer: "Only [[card:b7]]." },
    ] as unknown as JsonValue[];
    const cards = [card({ id: "b7", ticket: "th-12", at })];
    const { user } = await mount(archive({ cards, settled: { ...archive().settled, asks } }));
    await user.click(screen.getByRole("tab", { name: /^Settled/ }));
    const rows = within(screen.getByRole("list", { name: "Settled tickets and asks" })).getAllByRole("listitem");
    const row = (q: string) => rows.find((el) => el.textContent?.includes(q))!;
    expect(row("What needs me?").querySelector('[data-ref="card"]')).not.toBeNull();
    expect(row("What waits?").querySelector('[data-ref="card"]')).toBeNull();
  });

  it("reports a failed action and lets it be dismissed", async () => {
    const { api, user } = await mount(archive());
    vi.mocked(api.settleTicket).mockRejectedValueOnce(new Error("ticket is still open"));
    await user.click(screen.getByRole("button", { name: "Settle widgets#12" }));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("alert")).toHaveTextContent("Settle widgets#12: ticket is still open");
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Settle widgets#12" }));
  });

  it("returns focus to the Finished tab when the failed control has gone", async () => {
    const { api, user, emit } = await mount(archive());
    vi.mocked(api.settleTicket).mockRejectedValueOnce(new Error("ticket is still open"));
    await user.click(screen.getByRole("button", { name: "Settle widgets#12" }));
    await act(() => vi.advanceTimersByTimeAsync(0));
    const next = archive();
    await emit({ ...next, tree: next.tree.slice(1) });
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Done, 1" }));
  });

  it("holds a newly finished ticket while the pointer is over Done", async () => {
    const { emit } = await mount(archive());
    fireEvent.pointerEnter(doneList());
    const next = archive();
    await emit({ ...next, tree: [ticket(15, { done: true, title: "Fresh" }), ...next.tree] });
    expect(within(doneList()).getAllByRole("listitem")).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "Show 1 new in Done" }));
    expect(within(doneList()).getAllByRole("listitem")[0]).toHaveAttribute("aria-label", "widgets#15, done");
    expect(document.activeElement).toBe(within(doneList()).getAllByRole("listitem")[0]);
  });

  it("keeps a stand-in for a focused row that leaves, then goes back to the live edge", async () => {
    const { emit } = await mount(archive());
    const settle = within(doneList()).getAllByRole("button", { name: /^Settle/ })[1]!;
    act(() => settle.focus());
    const next = archive();
    const kept = next.tree.filter((t) => (t as { thread?: string }).thread !== "th-13");
    await emit({ ...next, tree: kept });
    const gone = document.querySelector<HTMLElement>('[data-key="th-13"][data-gone]')!;
    expect(gone).toHaveTextContent("widgets#13 settled");
    expect(document.activeElement).toBe(gone);
    await emit({ ...next, tree: [ticket(15, { done: true, title: "Fresh" }), ...kept] });
    expect(screen.getByRole("button", { name: "Show 1 new in Done" })).toBeInTheDocument();
    await act(async () => gone.blur());
    expect(within(doneList()).getAllByRole("listitem").map((r) => r.getAttribute("aria-label"))).toEqual(["widgets#15, done", "widgets#12, done"]);
    expect(screen.queryByRole("button", { name: /new in Done/ })).toBeNull();
  });

  it("holds a new row that comes in the snapshot that took the focused row away", async () => {
    const { emit } = await mount(archive());
    act(() => within(doneList()).getAllByRole("button", { name: /^Settle/ })[1]!.focus());
    const next = archive();
    const kept = next.tree.filter((t) => (t as { thread?: string }).thread !== "th-13");
    await emit({ ...next, tree: [ticket(15, { done: true, title: "Fresh" }), ...kept] });
    expect(within(doneList()).getAllByRole("listitem").map((r) => r.getAttribute("aria-label"))).toEqual(["widgets#12, done", "widgets#13 settled"]);
    expect(screen.getByRole("button", { name: "Show 1 new in Done" })).toBeInTheDocument();
  });

  it("shows a settled row's stand-in for a moment while Done is held", async () => {
    const { emit } = await mount(archive());
    fireEvent.pointerEnter(doneList());
    const next = archive();
    await emit({ ...next, tree: next.tree.filter((t) => (t as { thread?: string }).thread !== "th-12") });
    expect(within(doneList()).getAllByRole("listitem").map((r) => r.getAttribute("aria-label"))).toEqual(["widgets#12 settled", "widgets#13, done"]);
    await act(() => vi.advanceTimersByTimeAsync(4000));
    expect(within(doneList()).getAllByRole("listitem").map((r) => r.getAttribute("aria-label"))).toEqual(["widgets#13, done"]);
  });

  it("says Restored where a restored settled row was", async () => {
    const { user, emit } = await mount(archive());
    await user.click(screen.getByRole("tab", { name: "Settled, 2" }));
    const list = screen.getByRole("list", { name: "Settled tickets and asks" });
    fireEvent.pointerEnter(list);
    const next = archive();
    await emit({ ...next, settled: { ...next.settled, tickets: [] } });
    const first = within(list).getAllByRole("listitem")[0]!;
    expect(first).toHaveAttribute("data-gone");
    expect(first).toHaveTextContent("Restored");
  });

  it("says how many items Settle all done settled", async () => {
    const { api, user } = await mount(archive());
    vi.mocked(api.settleDone).mockResolvedValueOnce({ tickets: 0, asks: 0 });
    await user.click(screen.getByRole("button", { name: "Settle all done" }));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("status")).toHaveTextContent("Nothing was settled.");
    vi.mocked(api.settleDone).mockResolvedValueOnce({ tickets: 2, asks: 1 });
    await user.click(screen.getByRole("button", { name: "Settle all done" }));
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("status")).toHaveTextContent("Settled 2 tickets and 1 question.");
  });

  it("does not link a URL the server cut short in a settled answer", async () => {
    const asks = [{ id: "a3", question: "Which PR?", answer: "It is https://github.com/acme/widgets/pull/8...", answerCut: true }] as unknown as JsonValue[];
    const { user } = await mount(archive({ settled: { tickets: [], asks } }));
    await user.click(screen.getByRole("tab", { name: /^Settled/ }));
    const list = screen.getByRole("list", { name: "Settled tickets and asks" });
    expect(within(list).queryByRole("link", { name: /pull\/8/ })).toBeNull();
    expect(list).toHaveTextContent("It is ...");
  });

  it("counts only the done tickets the board filter shows", async () => {
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <Summary />
        <Finished />
      </FilterProvider>,
      archive(),
    );
    const find = async (q: string) => {
      const box = screen.getByRole("searchbox", { name: "Search the board" });
      await user.clear(box);
      await user.type(box, q);
      await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    };
    expect(screen.getByTestId("summary")).toHaveTextContent("2 2 to settle");
    await find("export");
    expect(screen.getByTestId("summary")).toHaveTextContent("1/2 1 to settle");
    await find("nothing like this");
    expect(screen.getByTestId("summary")).toHaveTextContent("0/2 None match");
  });

  it("opens the dismissed Triage list when nothing waits for triage, even when closed or routed reports remain", async () => {
    const reveal = vi.fn();
    const closed = newIssue("n2", "acme/widgets", 11, { disposition: "closed", reason: "closed", why: "Closed on GitHub." });
    const state = archive({
      newIssues: [closed],
      dismissedIssues: [newIssue("n4", "acme/ledger", 3, { dismissed: true })],
      counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 0, closedAsks: 0 },
    });
    const { user } = await mountPane(
      <PaneNavContext.Provider value={reveal}>
        <Finished />
      </PaneNavContext.Provider>,
      state,
    );
    await user.click(screen.getByRole("button", { name: "Show 1 dismissed issue" }));
    expect(reveal).toHaveBeenCalledWith("newIssues");
  });

  it("hides the dismissed shortcut when reports still wait for triage", async () => {
    const open = newIssue("n1", "acme/widgets", 12, { disposition: "triage", reason: "open" });
    const state = archive({
      newIssues: [open],
      dismissedIssues: [newIssue("n4", "acme/ledger", 3, { dismissed: true })],
      counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 1, closedAsks: 0 },
    });
    await mountPane(<Finished />, state);
    expect(screen.queryByRole("button", { name: /dismissed issue/ })).toBeNull();
  });

  it("opens on the Settled tab from the hash and hides Settle all done with nothing to settle", async () => {
    window.history.replaceState(null, "", "#activity-settled");
    const { user } = await mountPane(<Finished />, boardState({ tree: [ticket(14)] }));
    expect(screen.getByRole("tab", { name: "Settled" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByText("Nothing settled yet.")).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Done" }));
    expect(screen.getByText("Nothing to settle.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Settle all done" })).toBeNull();
  });

  it("shows Settle all done for a closed question behind eight open ones", async () => {
    const open = Array.from({ length: 8 }, (_, n) => ({ id: `q${n + 2}`, question: `Open ${n}?`, status: "running" }));
    const state = boardState({ tree: [ticket(14)], asks: open as unknown as JsonValue[] });
    const { api, user } = await mount({ ...state, counts: { ...state.counts, closedAsks: 1 } });
    expect(screen.getByTestId("summary")).toHaveTextContent("1 question to settle");
    expect(screen.getByText("1 question to settle.")).toBeInTheDocument();
    expect(document.querySelector(".fin-quiet-line .mark")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Settle all done" }));
    expect(api.settleDone).toHaveBeenCalled();
  });
});
