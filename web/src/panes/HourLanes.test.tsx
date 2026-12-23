import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { boardState, card } from "../test/fixtures";
import { minsAgo, mountPane, NOW } from "../test/tickets";
import { sinceOf } from "./digest";
import { HourLanes, type HourLanesProps } from "./HourLanes";
import type { HourLane, LaneItem, LaneKind } from "./lanes";
import { HOUR_MS, type ActivityStoryModel } from "./story";

type Lanes = Partial<Record<LaneKind, LaneItem[]>>;

const LABEL: Record<LaneKind, string> = { fail: "Broken", done: "Merged", need: "Waiting", start: "Started" };

const ask = (n: number, mins = n): LaneItem => {
  const c: PlacedCard = card({ id: `c${n}`, ticket: `th-${n}`, kind: "gate", at: minsAgo(mins) });
  const at = Date.parse(minsAgo(mins));
  return { id: `card:c${n}`, at, from: at, began: "question", ticket: `th-${n}`, row: null, title: `Ask ${n}`, ref: `widgets#${n}`, href: null, said: `question, ${mins}m ago`, card: c, pr: null, note: null, told: [] };
};

function storyOf(lanes: Lanes): ActivityStoryModel {
  const kinds: LaneKind[] = ["fail", "done", "need", "start"];
  const list: HourLane[] = kinds.map((kind) => ({ kind, label: LABEL[kind], items: lanes[kind] ?? [], atLeast: false }));
  return { windowStart: NOW - HOUR_MS, windowEnd: NOW, visitAt: null, lanes: list, headline: "Quiet", headlineTone: "quiet", changed: 0, sound: false, lastLifeAt: null, lastLifeTone: "quiet", silentMs: 0, rows: new Map(), topSilence: null };
}

const ui = (lanes: Lanes, more: Partial<HourLanesProps> = {}) => (
  <HourLanes story={storyOf(lanes)} since={sinceOf(null, NOW)} now={NOW} full={false} sound={false} steady={false} sig="" activeTicket={null} onScrub={vi.fn()} onRow={vi.fn()} onAsk={vi.fn()} toSettle={0} onSettle={vi.fn()} {...more} />
);

function mount(first: Lanes) {
  const onAsk = vi.fn();
  const view = render(ui(first, { onAsk }));
  return { onAsk, update: (lanes: Lanes, more: Partial<HourLanesProps> = {}) => view.rerender(ui(lanes, { onAsk, ...more })) };
}

const items = () => within(screen.getByRole("list", { name: "Waiting" })).getAllByRole("listitem");
const names = () => items().map((li) => li.querySelector(".hl-list-t")!.textContent);
const openWaiting = () => fireEvent.click(screen.getByRole("button", { name: /^Waiting, / }));

describe("hour lanes", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("keeps the list where it is while in use, and never answers another card from a row", async () => {
    const { onAsk, update } = mount({ need: [ask(1), ask(2)] });
    openWaiting();
    await act(async () => {});
    fireEvent.pointerEnter(document.querySelector(".hl-list")!);
    update({ need: [ask(3, 0), ask(2)] });
    expect(names()).toEqual(["Ask 1", "Ask 2"]);
    expect(items()[0]).toHaveTextContent("no longer waiting");
    const answer = screen.getByRole("button", { name: "Answer widgets#1" });
    expect(answer).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(answer);
    expect(onAsk).not.toHaveBeenCalled();
    expect(screen.getByText("1 more since you opened this")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Answer widgets#2" }));
    expect(onAsk.mock.calls[0]![0]).toMatchObject({ id: "c2" });
    fireEvent.pointerLeave(document.querySelector(".hl-list")!);
    await act(() => vi.advanceTimersByTimeAsync(6000));
    expect(names()).toEqual(["Ask 3", "Ask 2"]);
  });

  const listed = (lane: string) => within(screen.getByRole("list", { name: lane })).getAllByRole("listitem");
  const merge = (over: Partial<LaneItem>): LaneItem => ({ ...ask(3), id: "note:1", title: "Add retry", ref: "widgets#99", from: null, card: null, ...over });

  it("keeps the link of a held merge when its note starts to mean another forge", async () => {
    const hub = merge({ href: "https://github.com/acme/widgets/pull/99", pr: { host: "github.com", repo: "acme/widgets", n: "99", gitlab: false } });
    const lab = merge({ href: "https://gitlab.acme.example/acme/widgets/-/merge_requests/99", pr: { host: "gitlab.acme.example", repo: "acme/widgets", n: "99", gitlab: true } });
    let show = (_: LaneItem) => {};
    function Told() {
      const [it, set] = useState(hub);
      show = set;
      return ui({ done: [it] });
    }
    await mountPane(<Told />, boardState());
    fireEvent.click(screen.getByRole("button", { name: "Merged, 1" }));
    const link = screen.getByRole("link", { name: "Open widgets#99" });
    act(() => link.focus());
    act(() => show(lab));
    expect(link).toHaveFocus();
    expect(link).toHaveAttribute("href", hub.href);
    expect(listed("Merged")[0]).not.toHaveAttribute("data-gone");
    expect(screen.getByText("1 more since you opened this")).toBeInTheDocument();
  });

  it("keeps Show row under focus and turns it off once the row has left the feed", async () => {
    const onRow = vi.fn();
    const pr = { host: "", repo: "acme/widgets", n: "99", gitlab: null };
    const view = render(ui({ done: [merge({ row: "f1", pr })] }, { onRow }));
    fireEvent.click(screen.getByRole("button", { name: "Merged, 1" }));
    await act(async () => {});
    const show = screen.getByRole("button", { name: "Show the row for widgets#99" });
    act(() => show.focus());
    view.rerender(ui({ done: [merge({ id: "merge:1", row: null, pr })] }, { onRow }));
    expect(show).toHaveFocus();
    expect(show).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(show);
    expect(onRow).not.toHaveBeenCalled();
    view.rerender(ui({ done: [merge({ id: "merge:1", row: "f1", pr })] }, { onRow }));
    fireEvent.click(show);
    expect(onRow).toHaveBeenCalledWith("f1");
  });

  it("does not say a ticket is no longer broken when only its question was answered", async () => {
    const stuck: LaneItem = { ...ask(1), id: "ticket:th-1", from: null, card: null, said: "failed, last update 1m ago" };
    const { update } = mount({ fail: [ask(1), ask(2)] });
    fireEvent.click(screen.getByRole("button", { name: "Broken, 2" }));
    await act(async () => {});
    fireEvent.pointerEnter(document.querySelector(".hl-list")!);
    update({ fail: [stuck] });
    expect(listed("Broken").map((li) => li.querySelector(".hl-list-m")!.lastElementChild!.textContent)).toEqual(["still broken", "no longer broken"]);
    expect(screen.getByRole("button", { name: "Answer widgets#1" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.queryByText(/more since you opened this/)).toBeNull();
  });

  it("holds which lanes are drawn while the pane is in use and names a late one in words", () => {
    const { update } = mount({ need: [ask(1)] });
    const lanes = () => [...document.querySelectorAll<HTMLElement>(".hl-lane")].map((l) => l.dataset.kind);
    update({ fail: [ask(4)], need: [ask(1)] }, { steady: true });
    expect(lanes()).toEqual(["need"]);
    expect(document.querySelector(".hl-late")).toHaveTextContent("Broken 1");
    update({ fail: [ask(4)], need: [ask(1)] }, { steady: false });
    expect(lanes()).toEqual(["fail", "need"]);
    expect(document.querySelector(".hl-late")).toBeNull();
  });

  it("closes a list that emptied once nobody uses the pane", () => {
    const { update } = mount({ need: [ask(1)], start: [ask(9)] });
    openWaiting();
    update({ start: [ask(9)] }, { steady: true });
    expect(screen.getByRole("button", { name: "Waiting, 0" })).toBeInTheDocument();
    update({ start: [ask(9)] });
    expect(screen.queryByRole("button", { name: /^Waiting/ })).toBeNull();
    update({ need: [ask(2)], start: [ask(9)] });
    expect(screen.getByRole("button", { name: "Waiting, 1" })).toHaveAttribute("aria-expanded", "false");
  });

  it("lands a mark that arrives, but not one a cleared filter brings back", () => {
    const { update } = mount({ need: [ask(1)] });
    const landed = () => [...document.querySelectorAll(".hl-mark[data-new]")].length;
    update({ need: [ask(1), ask(20)] });
    expect(landed()).toBe(1);
    update({ need: [ask(1), ask(20), ask(40)] }, { sig: "other" });
    expect(landed()).toBe(0);
  });

  it("does not land a merge again when the record takes over from its note", () => {
    const pr = { host: "", repo: "acme/widgets", n: "99", gitlab: null };
    const merge = (id: string, over = {}): LaneItem => ({ ...ask(3), id, title: id, from: null, card: null, pr: { ...pr, ...over } });
    const { update } = mount({ done: [merge("note:1")] });
    fireEvent.click(screen.getByRole("button", { name: "Merged, 1" }));
    update({ done: [merge("merge:1", { host: "github.com", gitlab: false })] });
    expect(document.querySelector(".hl-mark[data-new]")).toBeNull();
    update({ done: [merge("merge:1", { host: "github.com", gitlab: false }), merge("merge:2", { host: "gitlab.acme.example", gitlab: true })] });
    expect(document.querySelectorAll(".hl-mark[data-new]")).toHaveLength(1);
  });

  it("gives touching marks each their own half of the space between them", () => {
    mount({ need: [ask(10), ask(10.75), ask(30)] });
    const boxes = [...document.querySelectorAll(".hl-hit")].map((r) => [Number(r.getAttribute("x")), Number(r.getAttribute("width"))] as const);
    expect(boxes).toHaveLength(3);
    for (const [i, [x, w]] of boxes.entries()) if (i) expect(boxes[i - 1]![0] + boxes[i - 1]![1]).toBeLessThanOrEqual(x + 0.001), expect(w).toBeGreaterThan(0);
  });

  it("keeps marks on both sides of the last look apart and says how many asks are new", () => {
    const at = NOW - 10 * 60_000;
    const look = { since: { at, from: at }, story: { ...storyOf({ need: [ask(10.1), ask(9.9), ask(40)] }), visitAt: at } };
    const { update } = mount({ need: [ask(1)] });
    update({}, look);
    expect(document.querySelectorAll(".hl-mark")).toHaveLength(3);
    const line = Number(document.querySelector(".hl-track .hl-visit")!.getAttribute("x1"));
    const [, before, after] = [...document.querySelectorAll(".hl-mark .hl-shape")].map((s) => Number(s.getAttribute("points")!.split(",")[0]));
    expect(line - before!).toBeCloseTo(3.5);
    expect(after! - line).toBeCloseTo(3.5);
    expect(screen.getByRole("button", { name: "Waiting, 3, 1 new" })).toBeInTheDocument();
  });

  it("holds an empty clock as well, so the first lane does not push the feed down", () => {
    const { update } = mount({});
    update({ need: [ask(1)] }, { steady: true });
    expect(document.querySelector(".hl-board")).toBeNull();
    expect(document.querySelector(".hl-late")).toHaveTextContent("Waiting 1");
    update({ need: [ask(1)] });
    expect(document.querySelector(".hl-board")).not.toBeNull();
  });

  it("measures the clock when the first lane arrives after the pane opened", () => {
    const { update } = mount({});
    const width = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({ width: 260 } as DOMRect);
    update({ need: [ask(1)] });
    expect(document.querySelector(".hl-track svg")).toHaveAttribute("viewBox", "0 0 260 24");
    width.mockRestore();
  });

  it("says what began at the start of the oldest line, unless it is too short for the word", () => {
    const from = (mins: number) => Date.parse(minsAgo(mins));
    const { update } = mount({ fail: [{ ...ask(2), from: from(50), began: "blocker" }, { ...ask(3), from: from(30), began: "error" }] });
    expect([...document.querySelectorAll(".hl-began")].map((x) => x.textContent)).toEqual(["blocker"]);
    update({ fail: [{ ...ask(2), from: from(5), began: "blocker" }], need: [ask(9)] });
    expect(document.querySelector(".hl-began")).toBeNull();
  });

  it("links an untitled merge by its reference", async () => {
    const merge: LaneItem = { ...ask(1), id: "merge:x", title: "", ref: "widgets#99", href: "https://github.com/acme/widgets/pull/99", card: null, from: null };
    await mountPane(ui({ done: [merge] }), boardState());
    fireEvent.click(screen.getByRole("button", { name: /^Merged, / }));
    expect(screen.getByRole("link", { name: "Open widgets#99" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/99");
  });

  it("shows eight and opens the rest on request", () => {
    mount({ need: Array.from({ length: 11 }, (_, i) => ask(i + 1)) });
    openWaiting();
    expect(items()).toHaveLength(8);
    fireEvent.click(screen.getByRole("button", { name: "Show 3 more" }));
    expect(items()).toHaveLength(11);
    expect(screen.queryByRole("button", { name: /^Show \d+ more$/ })).toBeNull();
  });

  it("puts a count on marks that share a spot and opens the list from them", () => {
    mount({ need: [ask(1, 5), ask(2, 5), ask(3, 40)] });
    expect([...document.querySelectorAll(".hl-mark")].map((m) => m.querySelector(".hl-many")?.textContent ?? "")).toEqual(["", "2"]);
    const track = screen.getByRole("group", { name: /^Waiting over time/ });
    fireEvent.keyDown(track, { key: "End" });
    expect(document.querySelector(".hl-aim")).toHaveTextContent("+1 more here");
    fireEvent.click(document.querySelectorAll(".hl-mark")[1]!);
    expect(items()).toHaveLength(3);
  });
});
