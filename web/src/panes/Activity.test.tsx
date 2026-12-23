import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { boardState, card } from "../test/fixtures";
import { minsAgo, mountPane, NOW, pr, ticket } from "../test/tickets";
import { Activity, useActivitySummary } from "./Activity";
import { Finished } from "./Finished";
import type { FeedEntry } from "./activity";

function Summary() {
  const s = useActivitySummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text}`}</p>;
}

const ev = (handle: string, label: string, ticket: string, head: string, mins: number): FeedEntry => ({
  handle,
  label,
  ticket,
  ticketLabel: ticket.replace("th-", "widgets#"),
  head,
  kind: "note",
  iso: minsAgo(mins),
  at: "03:00",
  repo: "acme/widgets",
});

function feed(...entries: FeedEntry[]): BoardState {
  return boardState({ tree: [ticket(12), ticket(9)], feed: entries as unknown as JsonValue[] });
}

const BASE = [
  ev("m3", "widgets#12 PR 1/2", "th-12", "PR 1/2 checks green", 2),
  ev("m2", "widgets#12 PR 1/2", "th-12", "review started", 5),
  ev("m1", "widgets#9", "th-9", "built the parser", 9),
];

const mount = (state: BoardState) =>
  mountPane(
    <>
      <Summary />
      <div className="pane-body">
        <Activity />
      </div>
    </>,
    state,
  );

const rows = () => [...document.querySelectorAll<HTMLElement>(".af-list > .af-row")];
const list = () => document.querySelector<HTMLOListElement>(".af-list")!;

describe("Activity pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("names the PR of a note only when the ticket has more than one", async () => {
    await mount(feed(ev("s1", "widgets#12 PR 1/1", "th-12", "checks green", 2), ev("s2", "widgets#9 PR 2/3", "th-9", "review started", 5)));
    expect([...document.querySelectorAll(".af-sub")].map((x) => x.textContent)).toEqual(["PR 2/3"]);
  });

  it("groups consecutive events and folds the earlier ones", async () => {
    const { user, inspected } = await mount(feed(...BASE));
    expect(rows()).toHaveLength(2);
    const first = rows()[0]!;
    expect(first).toHaveTextContent("widgets#12");
    expect(first).toHaveTextContent("PR 1/2");
    expect(first).toHaveTextContent("Checks green");
    expect(first).toHaveTextContent("2m");
    const more = screen.getByRole("button", { name: "Show 1 earlier from PR 1/2" });
    expect(more).toHaveAttribute("aria-expanded", "false");
    await user.click(more);
    expect(screen.getByRole("button", { name: "Hide 1 earlier from PR 1/2" })).toHaveAttribute("aria-expanded", "true");
    expect(first.querySelector(".af-earlier")).toHaveTextContent("Review started");
    await user.click(screen.getByRole("button", { name: "Inspect widgets#9" }));
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-9", worker: null });
    expect(screen.getByTestId("summary")).toHaveTextContent("3 Latest first");
  });

  it("keeps earlier updates and a cut message reachable on a quiet row", async () => {
    const long = `PR 1/2: ${"checked every path in the importer and ".repeat(6)}found nothing`;
    await mount(feed(ev("q1", "widgets#9", "th-9", "waiting on review", 1), ev("q2", "widgets#12 PR 1/2", "th-12", long, 2), ev("q3", "widgets#12 PR 1/2", "th-12", "review started", 5)));
    const quiet = rows()[1]!;
    expect(quiet).toHaveAttribute("data-quiet");
    expect(quiet.querySelector(".af-side .af-history")).not.toBeNull();
    expect(quiet.querySelector(".af-peek > .af-update")).toHaveAttribute("data-touch", "on");
  });

  it("shows what a quiet row said when it has no one word for it", async () => {
    await mount(feed(ev("q1", "widgets#20", "th-20", "waiting on review", 1), { ...ev("q2", "widgets#12", "th-12", "All checks passed on the branch", 2), activity: "review" }, ev("q3", "widgets#9", "th-9", "Shipping waits on the merge decision", 5)));
    const rest = rows().map((r) => r.querySelector(".af-update")!.hasAttribute("data-rest"));
    expect(rows()[1]).toHaveTextContent("In review");
    expect(rest).toEqual([false, false, true]);
  });

  it("draws the line's board references as live chips", async () => {
    await mount(feed(ev("m5", "widgets#9", "th-9", "waiting on [[ticket:widgets#12]]", 1)));
    const msg = rows()[0]!.querySelector(".af-msg")!;
    expect(msg).toHaveTextContent("Waiting on widgets#12");
    expect(msg.querySelector('[data-ref="ticket"]')).not.toBeNull();
    expect(msg).toHaveAttribute("title", "waiting on widgets#12");
  });

  it("shows both endpoints of a move and keeps the thread and reason one click away", async () => {
    const head = "Moved widgets#123 from west to new-thread on north (least loaded)";
    const { user } = await mount(feed({ handle: "m4", label: "board", head, iso: minsAgo(1) }));
    const msg = rows()[0]!.querySelector(".af-msg");
    expect(rows()[0]!.querySelector(".af-who")).toHaveTextContent("widgets#123");
    expect(msg).toHaveTextContent("Moved · west → north");
    await user.click(screen.getByRole("button", { name: "Show full update from board" }));
    expect(msg).toHaveTextContent(head);
  });

  it("shows review and merge outcomes beside their references and keeps all the details in reach", async () => {
    const a = { ...ev("r", "widgets#9", "th-9", "Waiting for CI on the scheduler.", 2), activity: "waiting_for_ci" };
    const b = ev("b", "widgets#12", "th-12", "Merged [[pr:widgets#81]] at [[commit:f1023ce]] (squash, head `acd241326138`): https://github.com/acme/widgets/pull/81", 4);
    const merged = { ...pr(81, { state: "merged", verdict: "merged" }), commit: "f1023ce" };
    const { user } = await mount({ ...feed(a, b), tree: [ticket(12, { pr: merged }), ticket(9)] });
    expect(rows()[0]!.querySelector(".af-msg")?.textContent).toBe("Waiting for CI on the scheduler.");
    const second = rows()[1]!;
    expect(second.querySelector(".af-msg")).toHaveTextContent("squash");
    expect(second.querySelector('[data-ref="pr"]')).not.toBeNull();
    expect(second.querySelector('[data-ref="commit"]')).not.toBeNull();
    await user.click(screen.getByRole("button", { name: "Show full update from widgets#12" }));
    expect(second.querySelector(".af-msg")).toHaveTextContent("acd241326138");
  });

  it("counts a changed ticket only once even if updates arrive around a different ticket", async () => {
    const { emit } = await mount(feed(...BASE));
    await emit(feed(ev("extra", "widgets#9", "th-9", "Testing", 0), ...BASE));
    expect(rows()).toHaveLength(3);
    expect(document.querySelector(".af-lead")).toHaveTextContent("2 tickets changed");
  });

  it("adds the merges and starts no row tells, so the rows match the lane counts", async () => {
    const past = (kind: "merge" | "start", n: number, mins: number, change?: number) => ({
      id: `${kind}:${n}`,
      kind,
      observedAt: minsAgo(mins),
      mergedAt: change ? minsAgo(mins) : null,
      pr: change ? { forge: "github", repo: "acme/widgets", number: change, reference: `acme/widgets#${change}`, url: `https://github.com/acme/widgets/pull/${change}` } : null,
      tickets: [{ thread: `th-${n}`, missing: false, label: `widgets#${n}`, issue: `acme/widgets#${n}`, part: null, initiative: null, done: false }],
      repo: "acme/widgets",
      project: null,
    });
    const events = [past("merge", 12, 1, 81), past("merge", 30, 20, 82), past("start", 9, 14), past("start", 31, 25)];
    const count = { total: 2, shown: 2 };
    const history = { status: "complete", windowMins: 60, from: minsAgo(60), asOf: minsAgo(0), recordedSince: minsAgo(240), observedThrough: minsAgo(0), staleAfter: minsAgo(-30), error: null, gaps: [], merges: count, starts: count, truncated: false, events };
    await mount({ ...feed(...BASE), history } as unknown as BoardState);
    expect([...document.querySelectorAll(".hl-name")].map((x) => x.textContent)).toEqual(["Merged2", "Started2"]);
    expect(rows()[0]).toHaveTextContent("Merged #81");
    const also = document.querySelector(".af-also")!;
    expect([...also.querySelectorAll("b")].map((x) => x.textContent)).toEqual(["1 more merged", "1 more started"]);
    expect(also).toHaveTextContent("widgets#82");
    expect(also).not.toHaveTextContent("#81");
  });

  const HOUR = { status: "complete", windowMins: 60, from: minsAgo(60), asOf: minsAgo(0), recordedSince: minsAgo(240), observedThrough: minsAgo(0), staleAfter: minsAgo(-30), error: null, gaps: [], truncated: false };
  const landed = (mins: number) => ({
    ...HOUR,
    merges: { total: 1, shown: 1 },
    starts: { total: 0, shown: 0 },
    events: [
      {
        id: "merge:81",
        kind: "merge",
        observedAt: minsAgo(mins),
        mergedAt: minsAgo(mins),
        pr: { forge: "github", repo: "acme/widgets", number: 81, reference: "acme/widgets#81", url: "https://github.com/acme/widgets/pull/81" },
        tickets: [{ thread: "th-9", missing: false, label: "widgets#9", issue: "acme/widgets#9", part: null, initiative: null, done: false }],
        repo: "acme/widgets",
        project: null,
      },
    ],
  });
  const also = () => document.querySelector<HTMLElement>(".af-also");
  const ask = (id: string, thread: string, mins: number) => card({ id, ticket: thread, kind: "question", at: minsAgo(mins) });

  it("does not repeat a merge that a row's path already names", async () => {
    await mount({ ...feed(ev("m1", "widgets#9", "th-9", "wrote the notes", 2)), history: landed(8) } as unknown as BoardState);
    expect(rows()[0]!.querySelector(".af-trans")).toHaveTextContent("Merged #81 → Updated in 6m");
    expect(screen.getByRole("button", { name: "Merged, 1" })).toBeInTheDocument();
    expect(also()).toBeNull();
  });

  const began = (mins: number) => ({
    ...landed(mins),
    merges: { total: 0, shown: 0 },
    starts: { total: 1, shown: 1 },
    events: [{ ...landed(mins).events[0]!, id: "start:th-9", kind: "start", mergedAt: null, pr: null }],
  });

  it("names a start that its ticket's row leaves out, and opens its thread like every thread link", async () => {
    const service = { ...boardState().service, openLinks: "desktop" as const };
    const tree = [ticket(9, { link: "https://app.t3.codes/threads/p/th-9" })];
    const at = (said: string) => ({ ...boardState({ service, tree, feed: [ev("m1", "widgets#9", "th-9", said, 1)] as unknown as JsonValue[] }), history: began(2) }) as unknown as BoardState;
    const { api, emit } = await mount(at("Running the unit tests"));
    expect(also()).toHaveTextContent("1 startedwidgets#9");
    fireEvent.click(within(also()!).getByRole("link", { name: "Open widgets#9" }));
    expect(api.openLink).toHaveBeenCalledWith("https://app.t3.codes/threads/p/th-9");
    for (const said of ["CI started for worker branch", "Test runner launched on remote"]) {
      await emit(at(said));
      await act(async () => void (await vi.advanceTimersByTimeAsync(6000)));
      expect(rows()[0]).toHaveTextContent(said);
      expect(also()).toHaveTextContent("1 startedwidgets#9");
    }
  });

  it("keeps the open refs and the focus when the first row arrives and later passes the last look", async () => {
    const tree = [1, 2, 3, 4, 12].map((n) => ticket(n));
    const cards = [1, 2, 3, 4].map((n) => ask(`q${n}`, `th-${n}`, n));
    const { emit } = await mount(boardState({ tree, cards, feed: [] }));
    fireEvent.click(screen.getByRole("button", { name: "Show 1 more waiting" }));
    const first = screen.getByRole("button", { name: "Answer widgets#1" });
    act(() => first.focus());
    for (const mins of [1, 90]) {
      await emit(boardState({ tree, cards, feed: [ev("m1", "widgets#12", "th-12", "wrote the notes", mins)] as unknown as JsonValue[] }));
      expect(first).toHaveFocus();
      expect(screen.getByRole("button", { name: "Show fewer waiting" })).toBeInTheDocument();
    }
  });

  it("links every open question of a ticket that has more than one", async () => {
    await mount({ ...feed(ev("m1", "widgets#9", "th-9", "asked twice", 2)), cards: [ask("q1", "th-9", 3), ask("q2", "th-9", 4)] });
    expect(also()).toHaveTextContent("2 waiting");
    expect(screen.getAllByRole("button", { name: "Answer widgets#9" })).toHaveLength(2);
  });

  it("names what the lanes count when the feed has no row at all", async () => {
    const tree = [ticket(12), ticket(9)];
    await mount({ ...boardState({ tree, cards: [ask("q1", "th-12", 3)], feed: [] }), history: landed(8) } as unknown as BoardState);
    expect([...also()!.querySelectorAll("b")].map((x) => x.textContent)).toEqual(["1 merged", "1 waiting"]);
    expect(screen.getByText("No updates in the feed.")).toBeInTheDocument();
  });

  it("opens the refs behind the count and keeps an answer in place while it is under focus", async () => {
    const tree = [1, 2, 3, 4, 5].map((n) => ticket(n));
    const cards = [1, 2, 3, 4, 5].map((n) => ask(`q${n}`, `th-${n}`, n));
    const { emit } = await mount(boardState({ tree, cards, feed: [] }));
    const answers = () => screen.queryAllByRole("button", { name: /^Answer widgets#/ });
    expect(answers()).toHaveLength(3);
    const more = screen.getByRole("button", { name: "Show 2 more waiting" });
    fireEvent.click(more);
    expect(answers()).toHaveLength(5);
    expect(more).toHaveAttribute("aria-expanded", "true");
    const first = screen.getByRole("button", { name: "Answer widgets#1" });
    act(() => first.focus());
    await emit(boardState({ tree, cards: cards.slice(1), feed: [] }));
    expect(first).toHaveFocus();
    expect(first).toHaveAttribute("aria-disabled", "true");
    expect(answers()).toHaveLength(5);
    act(() => first.blur());
    await act(async () => void (await vi.advanceTimersByTimeAsync(6000)));
    expect(answers()).toHaveLength(4);
  });

  it("keeps the impact of a failure visible in the latest update", async () => {
    const entry = ev("m8", "widgets#9", "th-9", "Import failed. The staging database is offline. Production is still serving traffic.", 1);
    await mount(feed(entry));
    expect(rows()[0]!.querySelector(".af-msg")).toHaveTextContent("Production is still serving traffic.");
  });

  it("opens a long update even without earlier messages, including references after the preview", async () => {
    const entry = ev("m7", "widgets#9", "th-9", "Import failed. The staging database is still offline. The fix depends on [[ticket:widgets#12]].", 1);
    const { user } = await mount(feed(ev("m9", "widgets#12", "th-12", "All tests passed.", 0), entry));
    const toggle = screen.getByRole("button", { name: "Show full update from widgets#9" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(rows()[1]!.querySelector(".af-msg")).toHaveTextContent("Import failed.");
    await user.click(toggle);
    expect(rows()[1]!.querySelector(".af-msg")).toHaveTextContent("The fix depends on widgets#12.");
    expect(rows()[1]!.querySelector('[data-ref="ticket"]')).toBeInTheDocument();
    await user.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).toHaveFocus();
  });

  it("does not cut a worker reference in half or infer a result from a partial clause", async () => {
    const entry = ev("m8", "widgets#9", "th-9", "Still waiting for the scheduled verification of [[worker:#9 PR 2/3]] after yesterday's release.", 1);
    await mount(feed(ev("m9", "widgets#12", "th-12", "All tests passed.", 0), entry));
    const msg = rows()[1]!.querySelector(".af-msg")!;
    expect(msg.textContent).not.toMatch(/\[\[|\]\]/);
    expect(msg).toHaveTextContent(/Still waiting/);
    expect(screen.getByRole("button", { name: "Show full update from widgets#9" })).toBeVisible();
  });

  it("holds new events while scrolled away from the live edge, then shows them on request", async () => {
    const { emit } = await mount(feed(...BASE));
    const el = list();
    el.scrollTop = 120;
    fireEvent.scroll(el);
    await emit(feed(ev("m4", "widgets#9", "th-9", "opened PR 81", 0), ...BASE));
    expect(rows().map((r) => r.dataset.key)).toEqual(["m3", "m1"]);
    const show = screen.getByRole("button", { name: "Show 1 new in Activity" });
    fireEvent.click(show);
    expect(rows().map((r) => r.dataset.key)).toEqual(["m4", "m3", "m1"]);
    expect(document.activeElement).toBe(rows()[0]);
    expect(screen.queryByRole("button", { name: /new in Activity/ })).toBeNull();
  });

  it("holds while the pointer is over the list and flushes when it leaves", async () => {
    const { emit } = await mount(feed(...BASE));
    fireEvent.pointerEnter(list());
    await emit(feed(ev("m4", "widgets#12 PR 1/2", "th-12", "merged", 0), ...BASE));
    expect(rows()[0]!.dataset.key).toBe("m3");
    expect(rows()[0]!.querySelectorAll(".af-earlier li")).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Show 1 new in Activity" })).toBeInTheDocument();
    fireEvent.pointerLeave(list());
    expect(rows()[0]!.dataset.key).toBe("m4");
    expect(screen.getByRole("button", { name: "Show 2 earlier from PR 1/2" })).toBeInTheDocument();
  });

  it("keeps a held row that rolls out of the server's window", async () => {
    const { emit } = await mount(feed(BASE[2]!));
    const el = list();
    el.scrollTop = 80;
    fireEvent.scroll(el);
    await emit(feed(ev("m4", "widgets#12 PR 1/2", "th-12", "merged", 0)));
    expect(rows().map((r) => r.dataset.key)).toEqual(["m1"]);
    expect(screen.getByRole("button", { name: "Show 1 new in Activity" })).toBeInTheDocument();
    expect(screen.queryByText("No activity matches the filter.")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show 1 new in Activity" }));
    expect(rows().map((r) => r.dataset.key)).toEqual(["m4"]);
  });

  it("holds while an outer scroller has moved past the list", async () => {
    const { emit } = await mount(feed(...BASE));
    const outer = document.querySelector<HTMLElement>(".pane-body")!;
    vi.spyOn(list(), "getBoundingClientRect").mockReturnValue({ top: -40 } as DOMRect);
    vi.spyOn(outer, "getBoundingClientRect").mockReturnValue({ top: 0 } as DOMRect);
    fireEvent.scroll(outer);
    await emit(feed(ev("m4", "widgets#9", "th-9", "opened PR 81", 0), ...BASE));
    expect(rows()[0]!.dataset.key).toBe("m3");
    expect(screen.getByRole("button", { name: "Show 1 new in Activity" })).toBeInTheDocument();
  });

  it("finds an event by its ticket's issue title and flashes nothing when a search is cleared", async () => {
    const state = boardState({ tree: [ticket(12), ticket(9, { title: "", humanTitle: "Parse the ledger" })], feed: BASE as unknown as JsonValue[] });
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <div className="pane-body">
          <Activity />
        </div>
      </FilterProvider>,
      state,
    );
    const find = async (q: string) => {
      const box = screen.getByRole("searchbox", { name: "Search the board" });
      await user.clear(box);
      if (q) await user.type(box, q);
      await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    };
    await find("parse the ledger");
    expect(rows().map((r) => r.dataset.key)).toEqual(["m1"]);
    await find("");
    expect(rows().map((r) => r.dataset.key)).toEqual(["m3", "m1"]);
    expect(rows().filter((r) => r.hasAttribute("data-arrive"))).toEqual([]);
  });

  it("says when the feed is empty", async () => {
    await mount(feed());
    expect(screen.getByText("Quiet across the last hour.")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("- Quiet");
  });

  it("shows the current activity label on notes while keeping the original note visible", async () => {
    const entries: FeedEntry[] = [
      { ...ev("m10", "widgets#12 PR 1/2", "th-12", "Tests passed, now reading review comments", 1), activity: "review" },
      { ...ev("m9", "widgets#12 PR 1/2", "th-12", "Running unit tests", 4), activity: "testing" },
      { ...ev("m8", "widgets#9", "th-9", "PR opened #81", 6), kind: "event", activity: "review" },
    ];
    const { user } = await mount(feed(...entries));
    expect(rows()).toHaveLength(2);
    const first = rows()[0]!;
    expect(first.querySelector(".af-act")).toHaveTextContent("In review");
    expect(first.querySelector(".af-msg")).toHaveTextContent("In review · Tests passed, now reading review comments");
    await user.click(screen.getByRole("button", { name: "Show 1 earlier from PR 1/2" }));
    expect(first.querySelector(".af-earlier .af-act")).toHaveTextContent("Testing");
    expect(rows()[1]!.querySelector(".af-act")).toBeNull();
  });

  it("drops stale activity chips on held rows when labeling turns off or the row ages out", async () => {
    const labeled = { ...ev("m10", "widgets#12", "th-12", "Tests passed, now reading review comments", 2), activity: "review" };
    const { emit } = await mount(feed(labeled));
    expect(rows()[0]!.querySelector(".af-act")).toHaveTextContent("In review");
    const el = list();
    el.scrollTop = 80;
    fireEvent.scroll(el);
    // While held, the note ages out of the server feed after labeling is disabled; note text stays, chip drops.
    await emit(feed(ev("m11", "widgets#9", "th-9", "New note", 0)));
    expect(rows().map((r) => r.dataset.key)).toEqual(["m10"]);
    expect(rows()[0]!.querySelector(".af-msg")).toHaveTextContent("Tests passed, now reading review comments");
    expect(rows()[0]!.querySelector(".af-act")).toBeNull();
  });

  it("shows silence breaks, last sign of life, and keyboard scrubbing on the hour timeline", async () => {
    const entries = [
      ev("m2", "widgets#12", "th-12", "Merged [[pr:widgets#81]] at [[commit:f1023ce]] (squash)", 3),
      ev("m1", "widgets#9", "th-9", "Started worker", 38),
    ];
    await mount(feed(...entries));
    expect(document.querySelector(".af-life")).toHaveTextContent("Latest");
    expect(document.querySelector(".af-life")).toHaveTextContent("3m");
    expect(document.querySelector(".af-gap")).toHaveTextContent("35m quiet");
    const laneTrack = screen.getByRole("group", { name: /^Merged over time/ });
    fireEvent.keyDown(laneTrack, { key: "ArrowLeft" });
    expect(document.querySelector(".hl-aim")).toHaveTextContent("widgets#81");
    fireEvent.keyDown(laneTrack, { key: "Escape" });
    expect(document.querySelector(".hl-aim")).toBeEmptyDOMElement();
  });

  it("brings the finished tickets into view from the count to settle, whichever tab was open", async () => {
    window.history.replaceState(null, "", "#activity-settled");
    const { user } = await mountPane(
      <>
        <Activity />
        <section className="pane" data-pane="finished">
          <Finished />
        </section>
      </>,
      boardState({ tree: [ticket(12, { done: true }), ticket(9)], feed: BASE as unknown as JsonValue[] }),
    );
    const done = screen.getByRole("tab", { name: /^Done/ });
    expect(done).toHaveAttribute("aria-selected", "false");
    await user.click(screen.getByRole("button", { name: "1 to settle" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(50)));
    expect(done).toHaveAttribute("aria-selected", "true");
    expect(done).toHaveFocus();
    window.history.replaceState(null, "", "#activity");
  });

  it("marks the count as a minimum only when the whole feed is new", async () => {
    const many = (mins: (i: number) => number) => feed(...Array.from({ length: 50 }, (_, i) => ev(`m${i}`, `widgets#${i}`, `th-${i}`, `Step ${i}`, mins(i))));
    const { emit } = await mount(many((i) => i));
    expect(document.querySelector(".hl-sub")).toHaveTextContent("50+ tickets changed");
    await emit(many((i) => (i < 2 ? i : 60 + i)));
    expect(document.querySelector(".hl-sub")).toHaveTextContent(/^2 tickets changed$/);
    const folded = feed(...Array.from({ length: 50 }, (_, i) => ev(`m${i}`, `widgets#${i % 2}`, `th-${i % 2}`, `Step ${i}`, i < 2 ? i : 60 + i)));
    await emit(folded);
    expect(document.querySelector(".hl-sub")).toHaveTextContent(/^2 tickets changed$/);
  });

  it("keeps the clock while its last card is under focus and the feed is empty", async () => {
    const ask = card({ id: "q1", ticket: "th-9", kind: "question", at: minsAgo(3) });
    const { emit } = await mount(boardState({ tree: [ticket(9)], cards: [ask], feed: [] }));
    fireEvent.click(screen.getByRole("button", { name: "Waiting, 1" }));
    const answer = within(document.querySelector<HTMLElement>(".hl")!).getByRole("button", { name: "Answer widgets#9" });
    act(() => answer.focus());
    await emit(boardState({ tree: [ticket(9)], feed: [] }));
    expect(answer).toHaveFocus();
    expect(answer).toHaveAttribute("aria-disabled", "true");
    act(() => answer.blur());
    await act(async () => void (await vi.advanceTimersByTimeAsync(6000)));
    expect(document.querySelector(".hl")).toBeNull();
  });

  it("says what arrived in an empty pane in use and draws the clock once nobody uses it", async () => {
    const ask = card({ id: "q1", ticket: "th-9", kind: "question", at: minsAgo(3) });
    const { emit } = await mount(boardState({ tree: [ticket(9)], openTickets: 1, feed: [] }));
    const go = screen.getByRole("button", { name: "Open Dispatch" });
    act(() => go.focus());
    await emit(boardState({ tree: [ticket(9)], openTickets: 1, cards: [ask], feed: [] }));
    expect(document.querySelector(".hl")).toBeNull();
    expect(screen.getByText("1 waiting.")).toBeInTheDocument();
    expect(go).toHaveFocus();
    act(() => go.blur());
    await act(async () => void (await vi.advanceTimersByTimeAsync(6000)));
    expect(screen.getByRole("button", { name: "Waiting, 1" })).toBeInTheDocument();
    expect(screen.getByText("No updates in the feed.")).toBeInTheDocument();
  });

  it("does not call the hour quiet above lanes that have marks in them", async () => {
    await mount(boardState({ tree: [ticket(12), ticket(9, { status: "failed" })], feed: [] }));
    expect(screen.getByRole("button", { name: "Broken, 1" })).toBeInTheDocument();
    expect(screen.getByText("No updates in the feed.")).toBeInTheDocument();
    expect(screen.queryByText("Quiet across the last hour.")).toBeNull();
  });

  it("shows the ticket title for a board move note when the ticket is on the board", async () => {
    const state = boardState({
      tree: [ticket(12, { title: "Fold finished branches" })],
      feed: [{ handle: "mv1", label: "board", head: "Moved widgets#12 from worker-1 to th-x on worker-2 (load)", iso: minsAgo(4) }] as unknown as JsonValue[],
    });
    await mount(state);
    expect(rows()[0]).toHaveTextContent("Fold finished branches");
    expect(rows()[0]).toHaveTextContent("Moved · worker-1 → worker-2");
  });
});
