import { act, fireEvent, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import { boardState, card } from "../test/fixtures";
import { mountPane, NOW } from "../test/tickets";
import { IDLE_MS } from "./liveEdge";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useAskJump } from "./AskLink";
import { NeedsYou, TILE_LIMIT, useNeedsYouSummary } from "./NeedsYou";
import { localInput, tomorrowAt, wakeText } from "./snooze";

const HOUR = 3600_000;
const c1 = card({ ticket: "th-12" });
const c2 = card({ id: "c2", token: "t2", label: "widgets#13", ticket: "th-13", at: "2026-12-01T10:10:00Z" });
const snoozedTill = (until: number, readyWhen: string | null = null) => card({ ticket: "th-12", snoozedUntil: new Date(until).toISOString(), readyWhen });

const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const tiles = () => screen.queryAllByRole("article").map((a) => a.dataset.card);

function Count() {
  const s = useNeedsYouSummary();
  return <output aria-label="Needs you count">{String(s.count)}</output>;
}

function Pane() {
  return (
    <>
      <Count />
      <NeedsYou />
    </>
  );
}

function Jump({ to }: { to: PlacedCard }) {
  const jump = useAskJump();
  return (
    <button type="button" onClick={(e) => jump(to, e.currentTarget)}>
      Jump to {to.id}
    </button>
  );
}

function Toggle() {
  const [on, setOn] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setOn((o) => !o)}>
        Toggle the pane
      </button>
      {on ? <Pane /> : null}
    </>
  );
}

const count = () => screen.getByRole("status", { name: "Needs you count" }).textContent;

async function settle() {
  act(() => (document.activeElement as HTMLElement | null)?.blur());
  await wait(IDLE_MS * 2);
}

describe("Snoozing Needs you cards", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("snoozes a card for an hour from its more menu, lists it under Snoozed, and brings it back at the wake time", async () => {
    const { user, api, emit } = await mountPane(<Pane />, boardState({ cards: [c1, c2] }));
    expect(count()).toBe("2");
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze 1 hour, c1 widgets#12" }));
    await wait(0);
    expect(api.snoozeCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1", token: "tok-1" }), new Date(NOW + HOUR).toISOString(), null);
    expect(document.querySelector(".nc-pane > .sr[role=status]")).toHaveTextContent(`Snoozed widgets#12. It wakes ${wakeText(NOW + HOUR, NOW)}.`);

    await emit(boardState({ rev: 2, cards: [snoozedTill(NOW + HOUR), c2] }));
    expect(count()).toBe("1");
    expect(screen.getByText("c1 snoozed")).toBeInTheDocument();
    await settle();
    expect(tiles()).toEqual(["c2"]);

    const head = screen.getByRole("button", { name: "Snoozed (1)" });
    expect(head).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("list", { name: "Snoozed" })).toBeNull();
    await user.click(head);
    const row = within(screen.getByRole("list", { name: "Snoozed" })).getByRole("listitem");
    expect(row).toHaveTextContent("widgets#12");
    expect(row).toHaveTextContent(`Wakes ${wakeText(NOW + HOUR, NOW)}`);

    await wait(HOUR);
    expect(tiles()).toEqual(["c1", "c2"]);
    expect(count()).toBe("2");
    expect(screen.queryByRole("button", { name: /^Snoozed/ })).toBeNull();
  });

  it("brings a card back when the next board data carries it awake", async () => {
    const { emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + 4 * HOUR), c2] }));
    expect(tiles()).toEqual(["c2"]);
    expect(count()).toBe("1");
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    expect(tiles()).toEqual(["c1", "c2"]);
    expect(count()).toBe("2");
  });

  it("offers 4 hours and tomorrow morning", async () => {
    const { user, api } = await mountPane(<Pane />, boardState({ cards: [c1] }));
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze 4 hours, c1 widgets#12" }));
    expect(api.snoozeCard).toHaveBeenLastCalledWith(expect.objectContaining({ id: "c1" }), new Date(NOW + 4 * HOUR).toISOString(), null);
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: /^Snooze until tomorrow \d\d:\d\d, c1 widgets#12$/ }));
    expect(api.snoozeCard).toHaveBeenLastCalledWith(expect.objectContaining({ id: "c1" }), new Date(tomorrowAt(NOW)).toISOString(), null);
  });

  it("snoozes until a picked time with what the card waits for, and refuses a time already past", async () => {
    const { user, api } = await mountPane(<Pane />, boardState({ cards: [c1] }));
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze c1 widgets#12 until a time you pick" }));
    const form = screen.getByRole("form", { name: "Snooze c1 widgets#12" });
    const at = within(form).getByLabelText("Wake at");
    expect(at).toHaveFocus();
    fireEvent.change(at, { target: { value: localInput(NOW - HOUR) } });
    await user.click(within(form).getByRole("button", { name: "Snooze c1 widgets#12 until that time" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("Pick a time later than now.");
    expect(api.snoozeCard).not.toHaveBeenCalled();

    const pick = NOW + 3 * HOUR;
    fireEvent.change(at, { target: { value: localInput(pick) } });
    await user.type(within(form).getByLabelText("Ready when (optional)"), "the canary finishes");
    await user.click(within(form).getByRole("button", { name: "Snooze c1 widgets#12 until that time" }));
    expect(api.snoozeCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), new Date(Math.floor(pick / 60000) * 60000).toISOString(), "the canary finishes");
    await wait(0);
    expect(screen.queryByRole("form", { name: "Snooze c1 widgets#12" })).toBeNull();
    expect(screen.getByRole("button", { name: "More for c1 widgets#12" })).toHaveFocus();
  });

  it("closes the picked-time form on Escape and returns focus to the more button", async () => {
    const { user, api } = await mountPane(<Pane />, boardState({ cards: [c1] }));
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze c1 widgets#12 until a time you pick" }));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("form", { name: "Snooze c1 widgets#12" })).toBeNull();
    expect(screen.getByRole("button", { name: "More for c1 widgets#12" })).toHaveFocus();
    expect(api.snoozeCard).not.toHaveBeenCalled();
  });

  it("names each snoozed worker approval by its own worker, so two alike asks on one ticket stay apart", async () => {
    const ask = (id: string, w: string, hours: number) =>
      card({ id, token: `tok-${id}`, ticket: "th-12", text: "Approve the rollout?", worker: { thread: `w-${w}`, label: `widgets#12 ${w}`, link: null, gate: "approval" }, snoozedUntil: new Date(NOW + hours * HOUR).toISOString() });
    const { user } = await mountPane(<Pane />, boardState({ cards: [ask("a1", "PR 1/2", 1), ask("a2", "PR 2/2", 3)] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (2)" }));
    const rows = within(screen.getByRole("list", { name: "Snoozed" })).getAllByRole("listitem");
    expect(rows.map((r) => r.querySelector(".nc-snz-key")?.textContent)).toEqual(["widgets#12 PR 1/2", "widgets#12 PR 2/2"]);
    expect(within(rows[1]!).getByRole("button", { name: "Wake a2 widgets#12 now, for widgets#12 PR 2/2" })).toBeInTheDocument();
  });

  it("shows the ready-when condition and wakes a card early", async () => {
    const { user, api, emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + 4 * HOUR, "the canary finishes"), c2] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    const row = within(screen.getByRole("list", { name: "Snoozed" })).getByRole("listitem");
    expect(row).toHaveTextContent("Ready when: the canary finishes");
    expect(row).toHaveTextContent(`Wakes ${wakeText(NOW + 4 * HOUR, NOW)}`);
    const wake = within(row).getByRole("button", { name: "Wake c1 widgets#12 now" });
    await user.click(wake);
    expect(api.wakeCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1", token: "tok-1" }));
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    expect(screen.queryByRole("button", { name: /^Snoozed/ })).toBeNull();
    expect(count()).toBe("2");
    expect(document.activeElement).toBe(screen.getAllByRole("article").find((a) => a.dataset.card === "c1"));
  });

  it("keeps All clear when every card is snoozed", async () => {
    await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }));
    expect(screen.getByText("All clear. Nothing is waiting on you.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Snoozed (1)" })).toBeInTheDocument();
    expect(count()).toBe("0");
  });

  it("says why a snooze failed and keeps the card", async () => {
    const snoozeCard = vi.fn(async () => Promise.reject(new ApiError("http", "snooze until 2026-12-01T10:00:00Z has already passed; send a later time", 400)));
    const { user } = await mountPane(<Pane />, boardState({ cards: [c1] }), { api: { snoozeCard } });
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze 1 hour, c1 widgets#12" }));
    expect(await screen.findByText("c1: could not snooze it: snooze until 2026-12-01T10:00:00Z has already passed; send a later time.")).toBeInTheDocument();
    expect(tiles()).toEqual(["c1"]);
  });

  it("keeps the picked time and note when the board refuses the snooze", async () => {
    const snoozeCard = vi.fn(async () => Promise.reject(new ApiError("http", "card c1 changed", 409)));
    const { user } = await mountPane(<Pane />, boardState({ cards: [c1] }), { api: { snoozeCard } });
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze c1 widgets#12 until a time you pick" }));
    const form = screen.getByRole("form", { name: "Snooze c1 widgets#12" });
    const pick = localInput(NOW + 2 * HOUR);
    fireEvent.change(within(form).getByLabelText("Wake at"), { target: { value: pick } });
    await user.type(within(form).getByLabelText("Ready when (optional)"), "CI is green");
    await user.click(within(form).getByRole("button", { name: "Snooze c1 widgets#12 until that time" }));
    await wait(0);
    expect(snoozeCard).toHaveBeenCalledTimes(1);
    expect(within(form).getByRole("alert")).toHaveTextContent("The board did not snooze it. Change the time or try again.");
    expect(within(form).getByLabelText("Wake at")).toHaveValue(pick);
    expect(within(form).getByLabelText("Ready when (optional)")).toHaveValue("CI is green");
  });

  it("refuses a note longer than 500 characters", async () => {
    const { user, api } = await mountPane(<Pane />, boardState({ cards: [c1] }));
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze c1 widgets#12 until a time you pick" }));
    const form = screen.getByRole("form", { name: "Snooze c1 widgets#12" });
    fireEvent.change(within(form).getByLabelText("Ready when (optional)"), { target: { value: "\u{1F600}".repeat(501) } });
    await user.click(within(form).getByRole("button", { name: "Snooze c1 widgets#12 until that time" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("Keep the note to 500 characters.");
    expect(api.snoozeCard).not.toHaveBeenCalled();
  });

  it("puts a card that wakes while the pane is held back in the list, not behind a new-cards strip", async () => {
    const { emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR), c2] }));
    fireEvent.pointerEnter(screen.getByRole("list", { name: "Needs you" }));
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    expect(tiles().sort()).toEqual(["c1", "c2"]);
    expect(screen.queryByRole("button", { name: /new card/ })).toBeNull();
    expect(count()).toBe("2");
  });

  it("says a card was already awake when the board did not wake it, and lets Wake now be pressed again", async () => {
    const wakeCard = vi.fn(async () => ({ woke: false }));
    const { user } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }), { api: { wakeCard } });
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    const wake = screen.getByRole("button", { name: "Wake c1 widgets#12 now" });
    await user.click(wake);
    await wait(0);
    expect(document.querySelector(".nc-pane > .sr[role=status]")).toHaveTextContent("widgets#12 was already awake. It comes back with the next board update.");
    expect(wake).not.toHaveAttribute("aria-disabled");
  });

  it("closes the Snoozed group once it empties, so the next snooze starts collapsed", async () => {
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR), c2] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    await emit(boardState({ rev: 3, cards: [c1, { ...c2, snoozedUntil: new Date(NOW + HOUR).toISOString() }] }));
    expect(screen.getByRole("button", { name: "Snoozed (1)" })).toHaveAttribute("aria-expanded", "false");
  });

  it("lists the ask under the ticket title on a snoozed row", async () => {
    const { user } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    expect(document.querySelector(".nc-snz-ask")?.textContent).toBeTruthy();
  });

  it("opens the Snoozed group and focuses the row when a link jumps to a snoozed card", async () => {
    const snoozed = snoozedTill(NOW + HOUR);
    await mountPane(
      <div data-pane="needs">
        <Jump to={snoozed} />
        <Pane />
      </div>,
      boardState({ cards: [snoozed, c2] }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Jump to c1" }));
    await wait(100);
    const row = screen.getByRole("list", { name: "Snoozed" }).querySelector<HTMLElement>('[data-card="c1"]');
    expect(row).toHaveFocus();
  });

  it("lands Wake now on the card even when it returns past the Show all fold", async () => {
    const many = Array.from({ length: TILE_LIMIT + 1 }, (_, i) => card({ id: `m${i}`, token: `tm${i}`, label: `widgets#${20 + i}`, ticket: `th-${20 + i}`, at: `2026-12-01T09:0${i}:00Z` }));
    const late = card({ ticket: "th-12", at: "2026-12-01T11:00:00Z" });
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [{ ...late, snoozedUntil: new Date(NOW + HOUR).toISOString() }, ...many] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    await user.click(screen.getByRole("button", { name: "Wake c1 widgets#12 now" }));
    await emit(boardState({ rev: 2, cards: [late, ...many] }));
    await wait(0);
    expect(document.activeElement).toBe(screen.getAllByRole("article").find((a) => a.dataset.card === "c1"));
  });

  it("takes one snooze at a time for a card", async () => {
    const snoozeCard = vi.fn(() => new Promise<never>(() => {}));
    const { user } = await mountPane(<Pane />, boardState({ cards: [c1] }), { api: { snoozeCard } });
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze 1 hour, c1 widgets#12" }));
    await wait(0);
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Snooze 4 hours, c1 widgets#12" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("menuitem", { name: "Snooze c1 widgets#12 until a time you pick" })).toHaveAttribute("aria-disabled", "true");
    expect(snoozeCard).toHaveBeenCalledTimes(1);
  });

  it("keeps a merge gate's whole ask on its snoozed row", async () => {
    const gate = card({ ticket: "th-12", kind: "gate", options: ["merge"], text: 'Reply "merge" to merge PR #81 at d4db97c.', snoozedUntil: new Date(NOW + HOUR).toISOString() });
    const { user } = await mountPane(<Pane />, boardState({ cards: [gate] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    expect(document.querySelector(".nc-snz-ask")).toHaveTextContent(/merge PR #81/);
  });

  it("keeps focus in the pane when a focused snoozed card is resolved elsewhere", async () => {
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR), c2] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    screen.getByRole("button", { name: "Wake c1 widgets#12 now" }).focus();
    await emit(boardState({ rev: 2, cards: [c2] }));
    await wait(0);
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement?.closest(".nc-pane")).not.toBeNull();
  });

  it("keeps one snooze at a time for a card across leaving and coming back to the pane", async () => {
    const snoozeCard = vi.fn(() => new Promise<never>(() => {}));
    const { user } = await mountPane(<Toggle />, boardState({ cards: [c1] }), { api: { snoozeCard } });
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze 1 hour, c1 widgets#12" }));
    await wait(0);
    await user.click(screen.getByRole("button", { name: "Toggle the pane" }));
    await user.click(screen.getByRole("button", { name: "Toggle the pane" }));
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Snooze 4 hours, c1 widgets#12" })).toHaveAttribute("aria-disabled", "true");
    expect(snoozeCard).toHaveBeenCalledTimes(1);
  });

  it("keeps the picked-time form open, Cancel and Escape included, while its snooze is in flight", async () => {
    const snoozeCard = vi.fn(() => new Promise<never>(() => {}));
    const { user } = await mountPane(<Pane />, boardState({ cards: [c1] }), { api: { snoozeCard } });
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze c1 widgets#12 until a time you pick" }));
    const form = screen.getByRole("form", { name: "Snooze c1 widgets#12" });
    await user.click(within(form).getByRole("button", { name: "Snooze c1 widgets#12 until that time" }));
    await wait(0);
    within(form).getByLabelText("Wake at").focus();
    await user.keyboard("{Escape}");
    const cancel = within(form).getByRole("button", { name: "Cancel snoozing c1 widgets#12" });
    expect(cancel).toHaveAttribute("aria-disabled", "true");
    await user.click(cancel);
    expect(screen.getByRole("form", { name: "Snooze c1 widgets#12" })).toBeInTheDocument();
  });

  it("says on the row when the board refuses Wake now", async () => {
    const wakeCard = vi.fn(async () => Promise.reject(new ApiError("http", "card c1 changed", 409)));
    const { user } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }), { api: { wakeCard } });
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    await user.click(screen.getByRole("button", { name: "Wake c1 widgets#12 now" }));
    await wait(0);
    const row = within(screen.getByRole("list", { name: "Snoozed" })).getByRole("listitem");
    expect(within(row).getByRole("alert")).toHaveTextContent("The board did not wake it. Try again.");
  });

  it("keeps a merge gate's ask on its snoozed row when a note follows it", async () => {
    const gate = card({ ticket: "th-12", kind: "gate", options: ["merge"], text: 'Reply "merge" to merge PR #81 at d4db97c. (Checks are green).', snoozedUntil: new Date(NOW + HOUR).toISOString() });
    const { user } = await mountPane(<Pane />, boardState({ cards: [gate] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    expect(document.querySelector(".nc-snz-ask")).toHaveTextContent(/merge PR #81/);
  });

  it("keeps focus on the held placeholder when the last snoozed card is resolved", async () => {
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [c1] }));
    fireEvent.pointerEnter(screen.getByRole("list", { name: "Needs you" }));
    await emit(boardState({ rev: 2, cards: [snoozedTill(NOW + HOUR)] }));
    expect(screen.getByText("c1 snoozed")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    screen.getByRole("button", { name: "Wake c1 widgets#12 now" }).focus();
    await emit(boardState({ rev: 3, cards: [] }));
    await wait(0);
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement?.closest(".nc-pane")).not.toBeNull();
  });

  it("drops a refused Wake now's error once that snooze ends", async () => {
    const wakeCard = vi.fn(async () => Promise.reject(new ApiError("http", "card c1 changed", 409)));
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }), { api: { wakeCard } });
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    await user.click(screen.getByRole("button", { name: "Wake c1 widgets#12 now" }));
    await wait(0);
    expect(screen.getByText("The board did not wake it. Try again.")).toBeInTheDocument();
    await emit(boardState({ rev: 2, cards: [c1] }));
    await emit(boardState({ rev: 3, cards: [snoozedTill(NOW + 2 * HOUR)] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    expect(screen.queryByText("The board did not wake it. Try again.")).toBeNull();
  });

  it("drops a refused Wake now's error when the card is snoozed again to the same time", async () => {
    const wakeCard = vi.fn(async () => Promise.reject(new ApiError("http", "card c1 changed", 409)));
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }), { api: { wakeCard } });
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    await user.click(screen.getByRole("button", { name: "Wake c1 widgets#12 now" }));
    await wait(0);
    expect(screen.getByText("The board did not wake it. Try again.")).toBeInTheDocument();
    await emit(boardState({ rev: 2, cards: [c1] }));
    await emit(boardState({ rev: 3, cards: [snoozedTill(NOW + HOUR)] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    expect(screen.queryByText("The board did not wake it. Try again.")).toBeNull();
  });

  it("ignores a refused Wake now that answers after its snooze ended", async () => {
    let refuse: (e: unknown) => void = () => {};
    const wakeCard = vi.fn(() => new Promise<never>((_, no) => (refuse = no)));
    const { user, emit } = await mountPane(<Pane />, boardState({ cards: [snoozedTill(NOW + HOUR)] }), { api: { wakeCard } });
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    await user.click(screen.getByRole("button", { name: "Wake c1 widgets#12 now" }));
    await emit(boardState({ rev: 2, cards: [c1] }));
    await act(async () => refuse(new ApiError("http", "card c1 changed", 409)));
    await emit(boardState({ rev: 3, cards: [snoozedTill(NOW + HOUR)] }));
    await user.click(screen.getByRole("button", { name: "Snoozed (1)" }));
    expect(screen.queryByText("The board did not wake it. Try again.")).toBeNull();
  });
});
