import { fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card, newIssue } from "../test/fixtures";
import { mountPane, NOW, pr, ticket, worker } from "../test/tickets";
import { Markdown } from "./Markdown";
import { mdBlocks } from "./markdown";
import { cardKey } from "../api/board";
import { CardGo, REPLY_EVENT, RefLeave, RefText, RefTime, TicketGo } from "./RefChip";

const state = boardState({
  tree: [
    ticket(12, {
      link: "https://app.t3.codes/threads/p/th-12",
      status: "running",
      pr: pr(81, { head: "d4db97c0ffee1234" } as never),
      workers: [worker("w-12", { label: "#12 PR 2/4", link: "https://app.t3.codes/threads/p/w-12", status: "running" })],
    }),
    ticket(14, { link: null, status: "running" }),
  ],
  settled: { tickets: [ticket(5, { done: true }) as JsonValue], asks: [] },
  cards: [card({ id: "b7", ticket: "th-12", label: "widgets#12", at: "2026-12-01T10:00:00Z" })],
  newIssues: [newIssue("n1", "acme/widgets", 30)],
});

const md = (text: string, at = "2026-12-01T10:20:00Z", cut = false) => (
  <RefTime at={at}>
    <Markdown blocks={mdBlocks(text, cut)} />
  </RefTime>
);

describe("board reference chips", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("draws a ticket with its state, thread, card jump and issue link", async () => {
    const { inspected } = await mountPane(md("Look at [[ticket:widgets#12]]."), state);
    const chip = document.querySelector<HTMLElement>('[data-ref="ticket"]')!;
    expect(chip).toHaveAttribute("title", "widgets#12, needs you");
    expect(within(chip).getByRole("link", { name: "Open thread widgets#12, needs you" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-12");
    expect(within(chip).getByRole("link", { name: "Issue acme/widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/12");
    fireEvent.click(within(chip).getByRole("button", { name: "Go to card b7 for widgets#12" }));
    expect(inspected).toEqual([{ kind: "card", key: "b7" }]);
  });

  it("shows a ticket with no card in its own list: in progress, done or settled", async () => {
    const withDone = boardState({ ...state, tree: [...state.tree, ticket(16, { done: true })] });
    const go = vi.fn();
    const leave = vi.fn();
    const { inspected } = await mountPane(
      <TicketGo.Provider value={go}>
        <RefLeave.Provider value={leave}>{md("[[ticket:widgets#14]], [[ticket:widgets#16]] and [[ticket:widgets#5]]")}</RefLeave.Provider>
      </TicketGo.Provider>,
      withDone,
    );
    expect(screen.getByText("widgets#14").closest("[data-ref]")).toHaveAttribute("data-ref", "ticket");
    fireEvent.click(screen.getByRole("button", { name: "Show widgets#14 in Issues in progress" }));
    fireEvent.click(screen.getByRole("button", { name: "Show widgets#16 in Finished, Done" }));
    fireEvent.click(screen.getByRole("button", { name: "Show widgets#5 in Finished, Settled" }));
    expect(go.mock.calls).toEqual([
      ["th-14", "widgets#14", "issues"],
      ["th-16", "widgets#16", "done"],
      ["th-5", "widgets#5", "settled"],
    ]);
    expect(leave).toHaveBeenCalledTimes(3);
    expect(inspected).toEqual([]);
  });

  it("inspects a ticket with no card where no list can show it", async () => {
    const { inspected } = await mountPane(md("[[ticket:widgets#14]]"), state);
    fireEvent.click(screen.getByRole("button", { name: "Show widgets#14 in Issues in progress" }));
    expect(inspected).toEqual([{ kind: "ticket", key: "th-14", worker: null }]);
  });

  it("draws a worker with its state and thread", async () => {
    await mountPane(md("[[worker:widgets#12 PR 2/4]]"), state);
    expect(screen.getByRole("link", { name: "Open worker thread #12 PR 2/4, running" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/w-12");
  });

  it("links an issue and a pull request", async () => {
    await mountPane(md("[[issue:acme/widgets#30]] then [[pr:widgets#81]]"), state);
    expect(screen.getByRole("link", { name: "Issue acme/widgets#30 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/30");
    const prLink = screen.getByRole("link", { name: /^Open PR #81, / });
    expect(prLink).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    expect(prLink).toHaveTextContent("#81");
  });

  it("goes to a card that was there before the message, and leaves a later one as text", async () => {
    const { inspected } = await mountPane(
      <>
        {md("Answer [[card:b7]].")}
        {md("Old [[card:b7]].", "2026-12-01T09:00:00Z")}
      </>,
      state,
    );
    fireEvent.click(screen.getByRole("button", { name: "Go to card b7 for widgets#12" }));
    expect(inspected).toEqual([{ kind: "card", key: "b7" }]);
    expect(screen.getByText("Old b7.")).toBeInTheDocument();
  });

  it("takes an answer or a reply to the card's own tile, only while it is still the same card", async () => {
    const c = state.cards[0]!;
    const tile = document.createElement("li");
    tile.className = "nc-item";
    tile.dataset.key = cardKey(c);
    const article = document.createElement("article");
    const opt = document.createElement("button");
    opt.dataset.opt = "1";
    const picked = vi.fn();
    opt.addEventListener("click", picked);
    const replied = vi.fn();
    article.addEventListener(REPLY_EVENT, replied);
    article.append(opt);
    tile.append(article);
    document.body.append(tile);
    const go = vi.fn((_id: string, then?: (card: HTMLElement) => void) => then?.(article));
    const leave = vi.fn();
    await mountPane(
      <CardGo.Provider value={go}>
        <RefLeave.Provider value={leave}>{md("Waiting: [[card:b7]].")}</RefLeave.Provider>
      </CardGo.Provider>,
      state,
    );
    fireEvent.click(screen.getByRole("button", { name: "Show the merge answer on b7 widgets#12" }));
    expect(go).toHaveBeenCalledWith("b7", expect.any(Function));
    expect(leave).toHaveBeenCalledTimes(1);
    expect(opt).toHaveFocus();
    expect(picked).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Reply in your own words to b7 widgets#12" }));
    expect(replied).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Go to card b7 for widgets#12" }));
    expect(go).toHaveBeenCalledTimes(3);
    tile.dataset.key = "b7\u0000another";
    opt.blur();
    fireEvent.click(screen.getByRole("button", { name: "Show the merge answer on b7 widgets#12" }));
    expect(opt).not.toHaveFocus();
    fireEvent.click(screen.getByRole("button", { name: "Reply in your own words to b7 widgets#12" }));
    expect(go).toHaveBeenCalledTimes(5);
    expect(picked).not.toHaveBeenCalled();
    expect(replied).toHaveBeenCalledTimes(1);
    tile.remove();
  });

  it("links a commit to its pull request's commit page", async () => {
    await mountPane(md("Head [[commit:d4db97c]]."), state);
    expect(screen.getByRole("link", { name: "Commit d4db97c, head of PR #81" })).toHaveAttribute("href", "https://github.com/acme/widgets/commit/d4db97c0ffee1234");
  });

  it("leaves unknown and cut tokens as their plain id", async () => {
    await mountPane(md("[[ticket:widgets#99]], [[pr:#82]], [[nope:x]] and [[pr:widgets#8...", undefined, true), state);
    expect(document.querySelector("[data-ref]")).toBeNull();
    expect(document.querySelector(".md p")).toHaveTextContent("widgets#99, #82, x and widgets#8...");
  });

  it("draws tokens in plain text too, and a chip click does not reach the text's own handler", async () => {
    const onClick = vi.fn();
    const { inspected } = await mountPane(
      <RefTime at="2026-12-01T10:20:00Z">
        <p onClick={onClick}>
          <RefText text="Merge [[ticket:widgets#14]] now" />
        </p>
      </RefTime>,
      state,
    );
    fireEvent.click(screen.getByRole("button", { name: "Show widgets#14 in Issues in progress" }));
    expect(onClick).not.toHaveBeenCalled();
    expect(inspected).toEqual([{ kind: "ticket", key: "th-14", worker: null }]);
  });
});
