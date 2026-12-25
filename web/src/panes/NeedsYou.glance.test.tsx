import { act, fireEvent, screen, within } from "@testing-library/react";
import { useState, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { BoardState } from "../api/generated/BoardState";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { GlanceContext, GlanceOverviewSlot } from "../layout/context";
import { boardState, card } from "../test/fixtures";
import { mountPane, NOW } from "../test/tickets";
import { Initiatives } from "./Initiatives";
import { glanceSay, NeedsYou, useNeedsYouSummary } from "./NeedsYou";

const HOUR = 3600_000;
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const tiles = () => screen.queryAllByRole("article").map((a) => a.dataset.card);
const line = () => document.querySelector<HTMLElement>(".nc-glance")!;
const snoozed = (id: string, label: string) => card({ id, token: `tok-${id}`, label, ticket: "th-12", snoozedUntil: new Date(NOW + HOUR).toISOString() });
const due = (i: number) => card({ id: `c${i}`, token: `t${i}`, label: `widgets#${20 + i}`, ticket: `th-${20 + i}`, at: `2026-12-01T10:0${i}:00Z` });

function Summary() {
  const s = useNeedsYouSummary();
  return <output aria-label="Needs you summary">{`${s.count ?? "-"} ${s.text}`}</output>;
}

function Glance({ on = true, children }: { on?: boolean | "phone"; children?: ReactNode }) {
  const [target, setTarget] = useState<HTMLDivElement | null>(null);
  return (
    <FilterProvider storage={null}>
      <FilterBar />
      <GlanceContext.Provider value={on}>
        <Summary />
        {on === "phone" ? (
          <GlanceOverviewSlot.Provider value={{ target }}>
            <div ref={setTarget} />
            <Initiatives />
          </GlanceOverviewSlot.Provider>
        ) : null}
        <NeedsYou />
        {children}
      </GlanceContext.Provider>
    </FilterProvider>
  );
}

async function mount(state: BoardState, opts: { api?: Partial<BoardApi> } = {}) {
  const m = await mountPane(<Glance />, state, opts);
  const find = async (q: string) => {
    const box = screen.getByRole("searchbox", { name: "Search the board" });
    await m.user.clear(box);
    await m.user.type(box, q);
    await wait(200);
  };
  return { ...m, find };
}

describe("Needs you in Glance", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("says nothing needs you in one line and opens the snoozed cards from it", async () => {
    const { user } = await mount(boardState({ cards: [snoozed("s1", "widgets#12"), snoozed("s2", "widgets#13")] }));
    expect(line()).toHaveTextContent("Nothing needs you now2 snoozed");
    expect(within(line()).getByRole("status")).toHaveClass("all-clear");
    expect(screen.queryByText("No decisions due.")).toBeNull();
    const more = within(line()).getByRole("button", { name: "2 snoozed" });
    expect(more).toHaveAttribute("aria-expanded", "false");
    await user.click(more);
    expect(more).toHaveAttribute("aria-expanded", "true");
    expect(within(screen.getByRole("list", { name: "Snoozed" })).getAllByRole("button", { name: /^Wake / })).toHaveLength(2);
    expect(tiles()).toEqual([]);
  });

  it("never says all clear while the board is offline", async () => {
    const { sources } = await mount(boardState({ cards: [snoozed("s1", "widgets#12")] }));
    await act(async () => sources.last().fail());
    expect(line()).toHaveTextContent("Board offline: can't confirm what needs you");
    expect(line()).not.toHaveTextContent("Nothing needs you now");
    expect(document.querySelector(".all-clear")).toBeNull();
    expect(screen.getByRole("status", { name: "Needs you summary" })).toHaveTextContent("Offline");
  });

  it("never says all clear while the filter hides due cards", async () => {
    const { find } = await mount(boardState({ cards: [due(1), due(2)] }));
    await find("zzzqqq");
    expect(line()).toHaveTextContent("2 due, hidden by the filter");
    expect(line()).not.toHaveTextContent("Nothing needs you now");
    expect(document.querySelector(".all-clear")).toBeNull();
  });

  it("shows the top ask with the total due and keeps every ask one step away", async () => {
    const { user } = await mount(boardState({ cards: [due(1), due(2), due(3)] }));
    expect(line()).toHaveTextContent("3 due");
    expect(tiles()).toEqual(["c1"]);
    const top = screen.getByRole("article");
    expect(top.querySelector(".nc-num")).toHaveTextContent("21");
    expect(top.querySelector(".nc-target")).toHaveTextContent("Merge");
    expect(top.querySelector(".nc-age")).not.toBeNull();
    expect(within(top).getByRole("button", { name: "merge, reply to c1 widgets#21" })).toBeInTheDocument();
    expect(screen.queryByText("Up next")).toBeNull();
    const all = screen.getByRole("button", { name: "Show all 3" });
    expect(all).toHaveAttribute("aria-expanded", "false");
    await user.click(all);
    expect(tiles()).toEqual(["c1", "c2", "c3"]);
    expect(screen.getByRole("button", { name: "Show fewer" })).toHaveAttribute("aria-expanded", "true");
  });

  it("puts the request and linked target before the answers and long title, keeping the evidence in Full message", async () => {
    const title = "Keep offline search results in sync when a user reconnects from a second device after a long interruption";
    const status = "Compatibility checks passed. The pilot build is signed and the rollout window closes tomorrow.";
    const request = "Please confirm the pilot rollout for PR #81.";
    const text = `${status} ${request} The release is still paused.`;
    const prUrl = "https://github.com/acme/widgets/pull/81";
    const answerCard = vi.fn<BoardApi["answerCard"]>();
    const { user } = await mount(boardState({
      tree: [{ thread: "thread-1", title }],
      cards: [card({ text, prUrl, options: ["publish", "hold"] })],
    }), { api: { answerCard, message: vi.fn(async () => ({ body: text, from: "thread-1" })) } });
    const tile = screen.getByRole("article", { name: `widgets#12, ${request}` });
    const lead = within(tile).getByText(request);
    expect(lead).toHaveAttribute("title", text);
    expect(within(tile).getByRole("link", { name: "Open PR acme/widgets#81" })).toHaveAttribute("href", prUrl);
    expect(lead).toAppearBefore(within(tile).getByRole("button", { name: /^publish, reply/ }));
    expect(lead).toAppearBefore(within(tile).getByText(title));
    await user.click(within(tile).getByRole("button", { name: "Open full message" }));
    await wait(0);
    expect(screen.getByRole("dialog")).toHaveTextContent(text);
    expect(answerCard).not.toHaveBeenCalled();
  });

  it("uses the blocker's own question and previews the next request without answering either", async () => {
    const ask = "The checks passed. Ship the pilot to the first ten accounts, or hold it?";
    const next = 'All tests passed. Reply "merge" to merge PR #81 at d4db97c.';
    const answerCard = vi.fn<BoardApi["answerCard"]>();
    await mountPane(<Glance on="phone" />, boardState({ cards: [
      card({ kind: "blocker", ask, text: `${ask} A second test group is waiting.`, options: ["ship", "hold"] }),
      card({ ...due(2), text: next, prUrl: "https://github.com/acme/widgets/pull/81" }),
    ] }), { api: { answerCard } });
    const jump = screen.getByRole("button", { name: /Ship the pilot/ });
    expect(jump).toHaveTextContent("acme/widgets#12");
    expect(jump).not.toHaveTextContent("checks passed");
    expect(screen.getByRole("button", { name: /Reply "merge" to merge PR/ })).toHaveTextContent('Reply "merge" to merge PR #81 at d4db97c.');
    await wait(6000);
    expect(answerCard).not.toHaveBeenCalled();
  });

  it.each([true, "phone"] as const)("hides a reply cut off by the board in Glance (%s)", async (on) => {
    const text = 'Done. Action: check the queue, then reply "ready f...'.padStart(403, "x");
    await mountPane(<Glance on={on} />, boardState({ cards: [card({ text, textCut: true, options: ["ready for review", "hold"] })] }));
    const preview = on === "phone" ? screen.getByRole("button", { name: /reply/i }) : screen.getByRole("article");
    expect(preview).toHaveTextContent("Check the queue, then reply…");
    expect(preview).not.toHaveTextContent('reply "ready f');
  });

  it("hides the incomplete reply even when the server has stripped the action marker", async () => {
    const text = ' Then reply "ready f...'.padStart(403, "x");
    await mountPane(<Glance on="phone" />, boardState({ cards: [card({ text, textCut: true })] }));
    const preview = screen.getByRole("button", { name: /reply/i });
    expect(preview).toHaveTextContent("Then reply…");
    expect(preview).not.toHaveTextContent('reply "ready f');
  });

  it.each(["“", '"', "‘", "'", String.raw`"The message displayed \"`])("keeps an old instruction inside a server-clipped %s quotation", async (quote) => {
    const text = ("The old instructions read " + quote + "Stop here. Action: disable the old checks. " + "Archived text. ".repeat(30)).slice(0, 400) + "...";
    await mountPane(<Glance on="phone" />, boardState({ cards: [card({ text, textCut: true })] }));
    expect(screen.getByRole("button", { name: /old instructions read/i })).toHaveTextContent("The old instructions read…");
  });

  it("keeps the first complete answer when the second one is cut short", async () => {
    const text = 'Done. Reply "publish" now or "hold until the replication checks fi...'.padStart(403, "x");
    await mount(boardState({ cards: [card({ text, textCut: true })] }));
    expect(screen.getByRole("article")).toHaveAccessibleName('widgets#12, Reply "publish" now…');
  });

  it("keeps a complete answer after long status prose but omits the unfinished alternative", async () => {
    const text = 'Done. Then answer "ready" or "defer until the late...'.padStart(403, "x");
    await mountPane(<Glance on="phone" />, boardState({ cards: [card({ text, textCut: true, options: ["ready", "defer until the late files arrive"] })] }));
    expect(screen.getByRole("button", { name: /answer "ready"/i }).querySelector("strong")).toHaveTextContent(/^Then answer "ready"…$/);
  });

  it("keeps evidence navigation when a request replaces the original headline", async () => {
    const text = "Evidence is on [[card:c2]]. Please confirm the pilot rollout.";
    const { user } = await mount(boardState({ cards: [card({ text }), { ...due(2), at: "2026-11-30T10:00:00Z" }] }));
    await user.click(screen.getByRole("button", { name: "Show all 2" }));
    const tile = screen.getByRole("article", { name: /Please confirm/ });
    expect(within(tile).getByRole("button", { name: /^Go to card c2/ })).toBeInTheDocument();
  });

  it.each([true, "phone"] as const)("flags a different PR in the request and the evidence (%s)", async (on) => {
    const prUrl = "https://github.com/acme/widgets/pull/81";
    const text = `Checks passed on ${prUrl}. Please approve PR #82 for the pilot.`;
    await mountPane(<Glance on={on} />, boardState({ cards: [card({ text, prUrl })] }));
    const preview = on === "phone" ? screen.getByRole("button", { name: /Please approve/ }) : screen.getByRole("article");
    expect(preview).toHaveTextContent("Please approve PR #82");
    expect(preview).toHaveTextContent("Which one");
    expect(within(preview).queryByRole("link", { name: /Open PR/ })).toBeNull();
  });

  it("keeps the current request when the card line was taken from quoted history", async () => {
    const glanceText = "Earlier “**ACTION NEEDED:** reply ‘hold’.” Action: publish the pilot.";
    const text = "reply ‘hold’.” Action: publish the pilot.";
    await mount(boardState({ cards: [card({ text, glanceText })] }));
    expect(screen.getByRole("article")).toHaveAccessibleName("widgets#12, Publish the pilot.");
  });

  it.each([true, "phone"] as const)("compares the original here link before formatting the request (%s)", async (on) => {
    const prUrl = "https://github.com/acme/widgets/pull/81";
    const text = `Checks passed on ${prUrl}.`;
    const glanceText = `${text}\n\nPlease approve the pilot, here: https://github.com/acme/widgets/pull/82`;
    await mountPane(<Glance on={on} />, boardState({ cards: [card({ text, glanceText, prUrl })] }));
    const preview = on === "phone" ? screen.getByRole("button", { name: /Please approve/ }) : screen.getByRole("article");
    expect(preview).toHaveTextContent("Which one");
    expect(preview).toHaveTextContent("acme/widgets#82");
    expect(within(preview).queryByRole("link", { name: /Open PR/ })).toBeNull();
  });

  it("uses the complete request after the server cut the card short of its link", async () => {
    const url = "https://github.com/acme/widgets/pull/81";
    const glanceText = `Please approve the pilot in [the release PR](${url}).`;
    await mount(boardState({ cards: [card({ text: "Please approve the pilot in...", textCut: true, glanceText })] }));
    expect(screen.getByRole("article")).toHaveTextContent("PR acme/widgets#81");
    expect(screen.getByRole("article")).not.toHaveTextContent("Which PR?");
  });

  it("keeps the request's PR when the longer message is cut in prose about the merge", async () => {
    const line = "**ACTION NEEDED:** approve PR acme/widgets#81 for the pilot.";
    const text = line.slice(19);
    const glanceText = `${line}\n\n${"Checks are green. ".repeat(100)}\n- "approve": this will merge the release branch and...`;
    await mount(boardState({ cards: [card({ text, glanceText, glanceCut: true })] }));
    expect(screen.getByRole("article")).toHaveTextContent("PR acme/widgets#81");
    expect(screen.getByRole("article")).not.toHaveTextContent("Which PR?");
  });

  it.each([
    ["after the request", "Your call: merge the release branch. The link is here: the release PR..."],
    ["in a later paragraph", 'Please review the diff.\n\nReply "merge" to merge the release PR...'],
    ["in a request to approve", "Please approve the release PR..."],
  ])("asks which PR when an unmarked message loses its link %s", async (_, end) => {
    const text = "PR acme/widgets#81 landed.";
    const glanceText = `${text}\n\n${"Checks are green. ".repeat(100)}\n\n${end}`;
    await mount(boardState({ cards: [card({ text, glanceText, glanceCut: true })] }));
    expect(screen.getByRole("article")).toHaveTextContent("Which PR?");
  });

  it("keeps the PR of an unmarked message cut in prose about another PR", async () => {
    const text = "Please approve PR acme/widgets#81 for the pilot.";
    const glanceText = `${text}\n\n${"Checks are green. ".repeat(100)}\n\n- PR acme/widgets#79 changed the parser and...`;
    await mount(boardState({ cards: [card({ text, glanceText, glanceCut: true })] }));
    expect(screen.getByRole("article")).toHaveTextContent("PR acme/widgets#81");
    expect(screen.getByRole("article")).not.toHaveTextContent("Which PR?");
  });

  it("uses the complete target after the short preview was cut mid-number", async () => {
    const prefix = "Passed. Please approve PR #8".padStart(400, "x");
    const text = prefix + "...";
    const glanceText = prefix + "1 for the pilot.";
    await mount(boardState({ cards: [card({ text, textCut: true, glanceText })] }));
    expect(screen.getByRole("article")).toHaveTextContent("PR acme/widgets#81");
    expect(screen.getByRole("article")).not.toHaveTextContent("Which PR?");
  });

  it.each([true, "phone"] as const)("keeps conflicting evidence when the request names a third PR (%s)", async (on) => {
    const text = "Checks passed on https://github.com/acme/widgets/pull/81 and https://github.com/acme/widgets/pull/82.";
    const glanceText = `${text}\n\nPlease approve https://github.com/acme/widgets/pull/83`;
    await mountPane(<Glance on={on} />, boardState({ cards: [card({ text, glanceText, options: ["approve", "hold"] })] }));
    const preview = on === "phone" ? screen.getByRole("button", { name: /Please approve/ }) : screen.getByRole("article");
    expect(preview).toHaveTextContent(/Which one: .*#81.*#82.*#83/);
    expect(within(preview).queryByRole("link", { name: /Open PR/ })).toBeNull();
  });

  it("links the PR from the request when the status names none", async () => {
    const url = "https://github.com/acme/widgets/pull/83";
    const text = "Checks passed.";
    const glanceText = `${text}\n\nPlease approve ${url}`;
    await mount(boardState({ cards: [card({ text, glanceText })] }));
    expect(screen.getByRole("link", { name: "Open PR acme/widgets#83" })).toHaveAttribute("href", url);
  });

  it.each(['Reply "publish to staging" to proceed.', "Please publish only after checking the backup.", "Schedule the pilot when the backup finishes."])("keeps the full marked line when the longer preview clips %s", async (text) => {
    const body = "Evidence.\n".padEnd(1964, "x") + "\n**ACTION NEEDED:** " + text;
    const glanceText = body.slice(0, 2000) + "...";
    await mount(boardState({ tree: [{ thread: "thread-1", title: "Release the pilot" }], cards: [card({ text, glanceText, glanceCut: true })] }));
    expect(screen.getByRole("article")).toHaveAccessibleName(`widgets#12, ${text}`);
  });

  it("does not recover an old action from a quotation clipped at the context limit", async () => {
    const text = "Please disable the pilot before the next build.”";
    const body = "Evidence.\n".padEnd(1954, "x") + "\nEarlier “**ACTION NEEDED:** " + text;
    const glanceText = body.slice(0, 2000) + "...";
    await mount(boardState({ cards: [card({ text, glanceText, glanceCut: true })] }));
    expect(screen.getByRole("article")).not.toHaveAccessibleName(/disable the pilot/);
  });

  it("can fold two asks after Show all moves focus to the second one", async () => {
    const { user } = await mount(boardState({ cards: [due(1), due(2)] }));
    await user.click(within(line()).getByRole("button", { name: "Show all 2" }));
    expect(screen.getAllByRole("article")[1]).toHaveFocus();
    const fewer = within(line()).getByRole("button", { name: "Show fewer" });
    expect(fewer).not.toHaveAttribute("aria-disabled", "true");
    await user.click(fewer);
    expect(tiles()).toEqual(["c1"]);
    expect(within(line()).getByRole("button", { name: "Show all 2" })).toHaveFocus();
  });

  it("moves the top ask past a reply waiting to send and keeps its undo in view", async () => {
    const { user } = await mount(boardState({ cards: [due(1), due(2), due(3)] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#21" }));
    expect(tiles()).toEqual(["c1", "c2"]);
    expect(screen.getByRole("button", { name: "Undo reply “merge” to c1" })).toBeInTheDocument();
    expect(line()).toHaveTextContent("2 due · 1 reply pending");
  });

  it("puts the highest-ranked ask on top, not the one its cause groups beside a reply waiting to send", async () => {
    const cause = "main red: widgets::checks";
    const blocker = (id: string, n: number, extra = {}) =>
      card({ id, label: `widgets#${n}`, ticket: `th-${n}`, at: `2026-12-01T10:0${n - 30}:00Z`, kind: "blocker", text: `Fix widgets#${n}?`, ask: `Fix widgets#${n}?`, handle: `m-${id}`, token: `tok-${id}`, options: ["retry", "skip"], ...extra });
    const cards = [blocker("b1", 31, { cause }), blocker("b2", 32), card({ id: "g3", label: "widgets#33", ticket: "th-33", token: "tok-g3", at: "2026-12-01T10:03:00Z", cause })];
    const { user } = await mount(boardState({ cards, causes: [{ cause, cards: ["b1", "g3"] }] }));
    expect(tiles()).toEqual(["b1"]);
    await user.click(screen.getByRole("button", { name: "retry, reply to b1 widgets#31" }));
    expect(tiles()).toEqual(["b1", "b2"]);
  });

  it("keeps a focused ask listed when the reply above it is refused", async () => {
    let refuse: (e: unknown) => void = () => {};
    const { user } = await mount(boardState({ cards: [due(1), due(2), due(3)] }), {
      api: { answerCard: vi.fn<BoardApi["answerCard"]>(() => new Promise((_, reject) => (refuse = reject))) },
    });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#21" }));
    const next = screen.getByRole("button", { name: "merge, reply to c2 widgets#22" });
    act(() => next.focus());
    await wait(5100);
    await act(async () => refuse(new ApiError("http", "card c1 moved", 404)));
    expect(screen.getAllByRole("alert").some((el) => el.textContent?.includes("card c1 moved"))).toBe(true);
    expect(tiles()).toEqual(["c1", "c2"]);
    expect(next).toHaveFocus();
  });

  it("keeps a card with a draft listed when the list folds back", async () => {
    const { user } = await mount(boardState({ cards: [due(1), due(2), due(3)] }));
    await user.click(screen.getByRole("button", { name: "Show all 3" }));
    const third = document.querySelector<HTMLElement>('article[data-card="c3"]')!;
    await user.click(within(third).getByRole("button", { name: "Reply in your own words to c3 widgets#23" }));
    await user.type(within(third).getByRole("textbox", { name: "Reply to c3 widgets#23" }), "hold for now");
    await user.click(screen.getByRole("button", { name: "Show fewer" }));
    expect(tiles()).toEqual(["c1", "c3"]);
    expect(within(document.querySelector<HTMLElement>('article[data-card="c3"]')!).getByRole("textbox", { name: "Reply to c3 widgets#23" })).toHaveValue("hold for now");
  });

  it("shows an ambiguous target as a question instead of choosing one", async () => {
    await mount(
      boardState({
        cards: [card({ id: "c2", token: "t2", options: ["merge", "hold here: https://github.com/acme/widgets/pull/60"], text: 'Reply "merge" to merge PR #81, or "hold here: https://github.com/acme/widgets/pull/60" to wait, here: https://github.com/acme/widgets/pull/81' })],
      }),
    );
    expect(document.querySelector('article[data-card="c2"] .nc-target')).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/widgets#60? See Full message.");
  });

  it("lists every ask in full when Glance is off", async () => {
    await mountPane(<Glance on={false} />, boardState({ cards: [due(1), due(2), due(3)] }));
    expect(document.querySelector(".nc-glance")).toBeNull();
    expect(tiles()).toEqual(["c1", "c2", "c3"]);
  });

  it("keeps the top ask in place when a newer card arrives under the pointer", async () => {
    const { emit } = await mount(boardState({ cards: [due(2), due(3)] }));
    expect(tiles()).toEqual(["c2"]);
    fireEvent.pointerEnter(document.querySelector(".nc-list")!);
    await emit(boardState({ rev: 2, cards: [due(1), due(2), due(3)] }));
    expect(tiles()).toEqual(["c2"]);
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
  });

  it("keeps the top ask in place when a snoozed blocker wakes under the pointer, and leads with it once the pointer leaves", async () => {
    const blocker = card({ id: "b9", label: "widgets#39", ticket: "th-39", token: "tok-b9", kind: "blocker", text: "Fix widgets#39?", ask: "Fix widgets#39?", handle: "m-b9", options: ["retry", "skip"], at: "2026-12-01T09:00:00Z" });
    const { emit } = await mount(boardState({ cards: [due(2), due(3), { ...blocker, snoozedUntil: new Date(NOW + HOUR).toISOString() }] }));
    expect(tiles()).toEqual(["c2"]);
    const list = document.querySelector(".nc-list")!;
    fireEvent.pointerEnter(list);
    await emit(boardState({ rev: 2, cards: [due(2), due(3), blocker] }));
    expect(tiles()).toEqual(["c2"]);
    fireEvent.pointerLeave(list);
    await wait(2000);
    expect(tiles()[0]).toBe("b9");
  });
});

describe("glanceSay", () => {
  const tally = { due: 0, snoozed: 0, pending: 0, hidden: 0, notices: 0, nextWake: null, live: true };
  const quiet = { offline: false, stale: false, shown: 0, hiddenAll: 0, refused: 0 };

  it("waits for the board before saying anything is clear", () => {
    expect(glanceSay(null, quiet)).toMatchObject({ text: "Loading the board", clear: false });
  });

  it("says nothing needs you only when it can tell", () => {
    expect(glanceSay(tally, quiet)).toMatchObject({ text: "Nothing needs you now", clear: true, icon: "clear" });
    expect(glanceSay(tally, { ...quiet, refused: 2 })).toMatchObject({ text: "Nothing due · 2 replies not sent", clear: false });
    expect(glanceSay({ ...tally, pending: 1 }, { ...quiet, hiddenAll: 1 })).toMatchObject({ text: "Nothing due · 1 reply pending, hidden by the filter", clear: false });
  });

  it("names the total due, what is pending and what the filter hides", () => {
    expect(glanceSay({ ...tally, due: 1, pending: 1, hidden: 2 }, { ...quiet, shown: 2 })).toMatchObject({ text: "3 due · 1 reply pending · 2 hidden by the filter", clear: false });
    expect(glanceSay({ ...tally, due: 1 }, { ...quiet, offline: true, shown: 1 })).toMatchObject({ text: "Board offline · 1 due", icon: "warning" });
  });

  it("counts an ask that waits behind Show N new", () => {
    expect(glanceSay({ ...tally, due: 1 }, quiet)).toMatchObject({ text: "1 due", clear: false, icon: "gate" });
  });

  it("never says all clear while the board is stale", () => {
    expect(glanceSay(tally, { ...quiet, stale: true })).toMatchObject({ text: "Board stale: can't confirm what needs you", clear: false, icon: "warning" });
    expect(glanceSay({ ...tally, due: 2 }, { ...quiet, stale: true, shown: 1 })).toMatchObject({ text: "Board stale · 2 due", icon: "warning" });
    expect(glanceSay({ ...tally, hidden: 2 }, { ...quiet, offline: true })).toMatchObject({ text: "Board offline · 2 due, hidden by the filter", clear: false, icon: "warning" });
  });
});
