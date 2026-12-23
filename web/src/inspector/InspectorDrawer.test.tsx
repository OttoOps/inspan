import { act, fireEvent, isInaccessible, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { Initiatives } from "../panes/Initiatives";
import { IssuesInProgress } from "../panes/IssuesInProgress";
import { isInspected, useInspector, type InspectTarget } from "../panes/inspect";
import { modalOpen } from "../shell/keys";
import { stubShowModal } from "../test/dialog";
import { boardState, card, flowView, newIssue, splitPlan } from "../test/fixtures";
import { flowWith, minsAgo, mountPane, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { queuedFlow } from "../test/queued";
import { ComposerProvider, useComposer } from "../launch/ComposerProvider";
import { VoiceProvider } from "../voice/Voice";
import { InspectorDrawer } from "./InspectorDrawer";

function Opener({ target, name }: { target: InspectTarget; name: string }) {
  const { inspect, current } = useInspector();
  return (
    <button type="button" data-inspected={isInspected(current, target) ? "true" : undefined} onClick={(e) => inspect(target, e.currentTarget)}>
      {name}
    </button>
  );
}

const goToCard = vi.fn<(id: string | null) => void>();

function scrollable(el: HTMLElement, start: number) {
  let top = start;
  Object.defineProperty(el, "scrollTop", {
    configurable: true,
    get: () => top,
    set: (v: number) => {
      top = v;
    },
  });
}

async function mount(state: Partial<BoardState>, opts: { flow?: FlowView; openers?: [InspectTarget, string][]; docked?: () => void } = {}) {
  return mountPane(
    <>
      <div className="pane-body" data-testid="issues-body">
        <IssuesInProgress />
      </div>
      <div className="pane-body">
        <Initiatives />
      </div>
      {(opts.openers ?? []).map(([t, name]) => (
        <Opener key={name} target={t} name={name} />
      ))}
      <InspectorDrawer onGoToCard={goToCard} docked={!!opts.docked} onLeave={opts.docked} />
    </>,
    boardState(state),
    { flow: opts.flow },
  );
}

const drawer = () => screen.getByRole("dialog");
const announced = () => [...document.querySelectorAll<HTMLElement>('p.sr[role="status"]')].map((p) => p.textContent).join(" | ");
const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

async function rowButton(user: Awaited<ReturnType<typeof mount>>["user"]) {
  const head = document.querySelector<HTMLButtonElement>('[data-group="run-1"] .ix-hd');
  if (head?.getAttribute("aria-expanded") === "false") await user.click(head);
  return screen.getByRole("button", { name: "Inspect widgets#12: Ticket 12" });
}

function epic() {
  const tree = [
    ticket(12, {
      status: "running",
      link: "https://app.t3.codes/threads/p/th-12",
      workers: [worker("w-12", { status: "running", label: "widgets#12 PR 1/2 build", pr: pr(81) })],
    }),
    ticket(13, { status: "idle", lastProgressAt: minsAgo(50) }),
  ];
  const nodes = [
    node(12, "run-1", { blockedBy: ["acme/widgets#7"], unlocks: ["acme/widgets#13"], priority: "high", milestone: { title: "M1", dueOn: "2026-12-20" }, track: "core", trackBy: "label" }),
    node(13, "run-1", { blockedBy: ["acme/widgets#12"], unlocks: ["acme/widgets#14"] }),
    node(14, "run-1", { ticket: null, blockedBy: ["acme/widgets#13"] }),
    node(7, "run-1", { ticket: null, unlocks: ["acme/widgets#12"], flowList: "queue", ready: true }),
    node(8, "run-1", { ticket: null, state: "closed" }),
  ];
  return { tree, flow: flowWith([rollup("run-1")], nodes) };
}

describe("Inspector drawer", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    goToCard.mockReset();
    localStorage.clear();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("renders nothing modal while closed", async () => {
    await mount({ tree: [ticket(12)] });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(modalOpen()).toBe(false);
  });

  it("opens a ticket from its row, follows it, and Escape closes it back onto the row with the scroll restored", async () => {
    const { tree, flow } = epic();
    const { user } = await mount({ flow: true, tree }, { flow });
    const body = screen.getByTestId("issues-body");
    scrollable(body, 120);
    const opener = await rowButton(user);
    await user.click(opener);
    const d = drawer();
    expect(d).toHaveAttribute("aria-modal", "true");
    expect(modalOpen()).toBe(true);
    const h = within(d).getByRole("heading", { level: 2 });
    expect(h).toHaveTextContent("Ticket 12");
    expect(d).toHaveAttribute("aria-labelledby", h.id);
    expect(h).toHaveFocus();
    expect(announced()).toContain("Details opened: Ticket 12.");
    expect(within(d).getByRole("navigation", { name: "Breadcrumb" })).toHaveTextContent("InitiativesInitiative run-1widgets#12");
    expect(d.querySelector(".insp-pills .mark")).toHaveTextContent("running");
    expect(within(d).getByText("priority: high")).toBeInTheDocument();
    expect(within(d).getByText("M1")).toHaveAttribute("title", "Milestone M1, due 2026-12-20");
    expect(within(d).getByText("acme/widgets")).toBeInTheDocument();
    expect(within(d).queryByText("PR 1/2")).toBeNull();
    expect(within(d).getByRole("link", { name: "Open issue widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/12");
    expect(within(d).getByRole("link", { name: "Open PR #81 for widgets#12 on GitHub" })).toBeInTheDocument();
    expect(within(d).getByRole("link", { name: "Open the T3 thread for widgets#12" })).toBeInTheDocument();
    expect(within(d).getByRole("button", { name: "Pause ticket widgets#12" })).toBeInTheDocument();
    const workers = within(d).getByRole("region", { name: /Workers/ });
    expect(within(workers).getByText("PR 1/2 build")).toBeInTheDocument();
    const links = within(d).getByRole("region", { name: /Links & impact/ });
    expect(within(links).getByRole("group", { name: "Blocked by, 1 issue" })).toHaveTextContent("widgets#7ready");
    expect(within(links).getByRole("group", { name: "Unlocks, 2 issues" })).toHaveTextContent("widgets#13");
    expect(within(links).getByRole("group", { name: "Unlocks, 2 issues" })).toHaveTextContent("via widgets#13");
    expect(within(d).getByText(/Track: core/)).toBeInTheDocument();
    expect(document.querySelector('.ix-row[data-thread="th-12"]')).toHaveAttribute("data-inspected", "true");

    body.scrollTop = 0;
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(opener).toHaveFocus();
    expect(body.scrollTop).toBe(120);
    expect(announced()).toContain("Details closed.");
    expect(document.querySelector('.ix-row[data-thread="th-12"]')).not.toHaveAttribute("data-inspected");
  });

  describe("docked beside Needs you", () => {
    it("shows the selection as a region that leaves focus where it is and keeps shortcuts on", async () => {
      const leave = vi.fn();
      const { tree, flow } = epic();
      const { user } = await mount({ flow: true, tree, cards: [card({ ticket: "th-99", label: "widgets#99" })] }, { flow, docked: leave });
      const opener = await rowButton(user);
      await user.click(opener);
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.querySelector(".insp-scrim")).toBeNull();
      expect(modalOpen()).toBe(false);
      const region = document.querySelector<HTMLElement>(".insp[data-docked]");
      expect(region).toHaveAttribute("role", "region");
      expect(region).not.toHaveAttribute("aria-modal");
      expect(within(region!).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
      expect(opener).toHaveFocus();
      expect(within(region!).queryByRole("button", { name: "Close details" })).toBeNull();
      await user.click(within(region!).getByRole("button", { name: "Back to overview" }));
      expect(leave).toHaveBeenCalledTimes(1);
      within(region!).getByRole("heading", { level: 2 }).focus();
      await user.keyboard("{Escape}");
      expect(leave).toHaveBeenCalledTimes(2);
      expect(screen.getByRole("heading", { level: 2, name: "Ticket 12" })).toBeInTheDocument();
    });

    it("says what to do with nothing selected", async () => {
      const leave = vi.fn();
      await mount({ tree: [ticket(12)], cards: [card()] }, { docked: leave });
      const region = screen.getByRole("region", { name: "Details" });
      expect(region).toHaveTextContent("Pick a card in Needs you to see its details here.");
      await mount({ tree: [] }, { docked: leave });
      expect(screen.getAllByRole("region", { name: "Details" }).at(-1)).toHaveTextContent("Nothing needs you right now.");
    });

    it("keeps the selected card's details when that last awake card is snoozed", async () => {
      const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" });
      const { user, emit } = await mount({ tree: [ticket(12)], cards: [c] }, { docked: vi.fn(), openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
      await user.click(screen.getByRole("button", { name: "card c1" }));
      await emit(boardState({ rev: 2, tree: [ticket(12)], cards: [{ ...c, snoozedUntil: new Date(NOW + 3600_000).toISOString() }] }));
      const d = document.querySelector(".insp[data-docked]");
      expect(d).not.toHaveAttribute("data-empty");
      expect(within(d as HTMLElement).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    });

    it("keeps an item that is not a card and says the queue is empty", async () => {
      const { tree, flow } = epic();
      const { user } = await mount({ flow: true, tree }, { flow, docked: vi.fn() });
      await user.click(await rowButton(user));
      const d = document.querySelector(".insp[data-docked]");
      expect(d).not.toHaveAttribute("data-empty");
      expect(d).toHaveTextContent("Nothing needs you right now.");
      expect(within(d as HTMLElement).getByRole("heading", { level: 2 })).toBeInTheDocument();
    });
  });

  it("stops Escape at the dialog so document handlers never see it", async () => {
    const { tree, flow } = epic();
    const { user } = await mount({ flow: true, tree }, { flow });
    const seen = vi.fn();
    document.addEventListener("keydown", seen);
    await user.click(await rowButton(user));
    await user.keyboard("{Escape}");
    document.removeEventListener("keydown", seen);
    expect(seen).not.toHaveBeenCalled();
  });

  it("zooms from an initiative to an item and back through the breadcrumb", async () => {
    const { tree, flow } = epic();
    const { user } = await mount({ flow: true, tree }, { flow });
    const go = screen.getByRole("button", { name: "Inspect Initiative run-1" });
    await user.click(go);
    const d = drawer();
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Initiative run-1");
    expect(announced()).toContain("Initiative opened: Initiative run-1.");
    expect(within(d).getByRole("navigation", { name: "Breadcrumb" })).toHaveTextContent("InitiativesInitiative run-1");
    expect(within(d).getByText("2 slots")).toBeInTheDocument();
    expect(within(d).getByRole("region", { name: "Run progress" })).toHaveTextContent("2/6 done · 1 running · 1 idle · 2 ready");
    const tix = within(d).getByRole("region", { name: /Open tickets/ });
    expect(within(tix).getAllByRole("button").map((b) => b.textContent)).toEqual(["widgets#12Ticket 12", "widgets#13Ticket 13"]);
    const prs = within(d).getByRole("region", { name: /PR chain/ });
    expect(within(prs).getByRole("link", { name: "PR widgets#81" })).toBeInTheDocument();
    const blog = within(d).getByRole("region", { name: "Backlog and done" });
    expect(blog).toHaveTextContent("Waiting on dependencies (1): widgets#14");
    expect(blog).toHaveTextContent("Ready (1): widgets#7");
    expect(blog).toHaveTextContent("Done (1): widgets#8");
    expect(document.querySelector('tr[data-init="run-1"]')).toHaveAttribute("data-inspected", "true");

    await user.click(within(tix).getByRole("button", { name: /widgets#13/ }));
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 13");
    const crumb = within(drawer()).getByRole("navigation", { name: "Breadcrumb" });
    expect(within(crumb).getByText("widgets#13")).toHaveAttribute("aria-current", "page");
    await user.click(within(crumb).getByRole("button", { name: "Initiative run-1" }));
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Initiative run-1");

    await user.click(within(drawer()).getByRole("button", { name: "Initiatives" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(go).toHaveFocus();
  });

  describe("initiative details", () => {
    const later = (m: number) => new Date(NOW + m * 60000).toISOString();
    function asked() {
      const tree = [
        ticket(12, {
          status: "running",
          workers: [worker("w-12", { status: "running", label: "widgets#12 PR 1/2 build", pr: pr(81) })],
          last: { kind: "note", head: "Split into two PRs", iso: minsAgo(30), at: "10:00" },
          latest: { kind: "note", head: "Opened PR #81 for review", iso: minsAgo(4), at: "10:26", role: "worker", label: "widgets#12 PR 1/2 build", thread: "w-12" },
        }),
        ticket(13, { status: "idle", lastProgressAt: minsAgo(20), step: { n: 2, of: 3 }, last: { kind: "gate", head: "Ship the docs change?", iso: minsAgo(5), at: "10:25" } }),
      ];
      const cards = [
        card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" }),
        card({ id: "s2", ticket: "th-13", label: "widgets#13", text: "Ship the docs change?", token: "tok-s2", snoozedUntil: later(120) }),
        card({ id: "s1", ticket: "th-13", label: "widgets#13", text: "Turn on the export flag?", token: "tok-s1", snoozedUntil: later(60), readyWhen: "after the release" }),
      ];
      const nodes = [node(12, "run-1"), node(13, "run-1")];
      return { tree, cards, flow: flowWith([rollup("run-1")], nodes) };
    }

    it("lists every ask, each snooze on its own, each ticket's step and latest note, and keeps Needs you in the top bar", async () => {
      const { tree, cards, flow } = asked();
      const { user } = await mount({ flow: true, tree, cards }, { flow });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const d = drawer();
      const needs = within(d).getByRole("region", { name: /^Needs you/ });
      expect(within(needs).getByRole("heading", { level: 3 })).toHaveTextContent("Needs you1 due · 2 snoozed");
      const items = [...needs.querySelectorAll<HTMLElement>("[data-ask-item]")];
      expect(items.map((li) => li.dataset.askItem)).toEqual(["c1", "s1", "s2"]);
      expect(items[1]).toHaveTextContent("Turn on the export flag?");
      expect(items[1]).toHaveTextContent(/Snoozed, wakes in 1h 0m, at \S+ · ready when after the release/);
      expect(items[2]).toHaveTextContent(/Snoozed, wakes in 2h/);
      expect(within(items[2] as HTMLElement).getByRole("button", { name: "Go to card s2 widgets#13 in Needs you" })).toBeInTheDocument();
      expect(within(items[0] as HTMLElement).getByRole("button", { name: /^Full message/ })).toBeInTheDocument();
      expect(within(items[2] as HTMLElement).queryByRole("button", { name: /^Full message/ })).toBeNull();
      expect(within(d).getByRole("button", { name: "Go to Needs you, 1 card" })).toHaveTextContent("Needs you 1");

      const tix = within(d).getByRole("region", { name: /Open tickets/ });
      const first = within(tix).getByRole("button", { name: /widgets#12/ }).closest("li") as HTMLElement;
      expect(first).toHaveTextContent("PR 1/2");
      expect(first.querySelector(".insp-znote")).toHaveTextContent("Latest note from PR 1/2 build: Opened PR #81 for review · 4m");
      expect(first.querySelector(".insp-znote")).not.toHaveTextContent("Split into two PRs");
      const second = within(tix).getByRole("button", { name: /widgets#13/ }).closest("li") as HTMLElement;
      expect(second).toHaveTextContent("PR 2/3");
      expect(second.querySelector(".insp-znote")).toHaveTextContent("Ship the docs change?");
      expect(second.querySelector(".insp-znote")).not.toHaveTextContent("Answered");

      await user.click(within(items[2] as HTMLElement).getByRole("button", { name: "Inspect widgets#13" }));
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 13");
    });

    it("keeps an answered ask in place as gone, refuses its buttons and says Nothing due once none are left", async () => {
      const { tree, cards, flow } = asked();
      const { user, emit } = await mount({ flow: true, tree, cards }, { flow });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      await emit(boardState({ flow: true, tree, cards: cards.slice(1), rev: 2 }));
      const d = drawer();
      const needs = within(d).getByRole("region", { name: /^Needs you/ });
      const gone = needs.querySelector<HTMLElement>('[data-ask-item="c1"]') as HTMLElement;
      expect(gone).toHaveAttribute("data-gone", "");
      expect(gone).toHaveTextContent("c1 for widgets#12 is no longer waiting.");
      const go = within(gone).getByRole("button", { name: "Go to card c1 widgets#12 in Needs you" });
      expect(go).toHaveAttribute("aria-disabled", "true");
      await user.click(go);
      expect(goToCard).not.toHaveBeenCalled();
      expect(screen.getByRole("dialog")).toBeInTheDocument();
      expect(announced()).toContain("c1 for widgets#12 is no longer waiting.");
      expect([...needs.querySelectorAll<HTMLElement>("[data-ask-item]")].map((li) => li.dataset.askItem)).toEqual(["c1", "s1", "s2"]);
      expect(within(d).queryByRole("button", { name: /^Go to Needs you/ })).toBeNull();
      expect(d.querySelector('[data-needs="quiet"]')).toHaveTextContent("Nothing due · 2 snoozed");

      await emit(boardState({ flow: true, tree, cards, rev: 3 }));
      expect(within(drawer()).getByRole("button", { name: "Go to Needs you, 1 card" })).toBeInTheDocument();
      expect(announced()).toContain("Needs you 1: a new ask is due.");
    });

    it("keeps a ticket that left in place and refuses to open it, so a click never lands on its neighbour", async () => {
      const { tree, flow } = epic();
      const third = ticket(15, { status: "running" });
      const nodes = [...(flow.graph?.nodes ?? []), node(15, "run-1")];
      const f = flowWith([rollup("run-1")], nodes);
      const { user, emit } = await mount({ flow: true, tree: [...tree, third] }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const keys = () => [...within(drawer()).getByRole("region", { name: /Open tickets/ }).querySelectorAll<HTMLElement>("li")].map((li) => li.querySelector(".insp-zk")?.textContent);
      expect(keys()).toEqual(["widgets#12", "widgets#15", "widgets#13"]);
      const held = within(within(drawer()).getByRole("region", { name: /Open tickets/ })).getByRole("button", { name: /widgets#15/ });
      held.focus();
      await emit(boardState({ flow: true, tree: [...tree], rev: 2 }));
      const tix = within(drawer()).getByRole("region", { name: /Open tickets/ });
      const rows = [...tix.querySelectorAll<HTMLElement>("li")];
      expect(keys()).toEqual(["widgets#12", "widgets#15", "widgets#13"]);
      expect(rows[1]).toHaveAttribute("data-gone", "");
      expect(rows[1]).toHaveTextContent("widgets#15 left the board.");
      const left = within(rows[1] as HTMLElement).getByRole("button", { name: /widgets#15/ });
      expect(left).toBe(held);
      expect(left).toHaveFocus();
      expect(left).toHaveAttribute("aria-disabled", "true");
      await user.click(left);
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Initiative run-1");
      expect(announced()).toContain("widgets#15 left the board.");
      await user.click(within(rows[2] as HTMLElement).getByRole("button", { name: /widgets#13/ }));
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 13");
    });

    it("keeps a PR row with the ticket that reported it when that ticket leaves and another still reports the PR", async () => {
      const t12 = ticket(12, { status: "running", pr: pr(81) });
      const t15 = ticket(15, { status: "running", pr: pr(81) });
      const tree = [t12, t15];
      const f = flowWith([rollup("run-1")], [node(12, "run-1"), node(15, "run-1")]);
      const { user, emit } = await mount({ flow: true, tree }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const rows = () => [...within(drawer()).getByRole("region", { name: /PR chain/ }).querySelectorAll<HTMLElement>("li")];
      expect(rows()).toHaveLength(1);
      const [first] = rows() as [HTMLElement];
      const by = first.textContent?.includes("widgets#12") ? 12 : 15;
      await emit(boardState({ flow: true, tree: [by === 12 ? t15 : t12], rev: 2 }));
      const [gone, live] = rows() as [HTMLElement, HTMLElement];
      expect(gone).toHaveAttribute("data-gone", "");
      expect(live).not.toHaveAttribute("data-gone");
      await user.click(gone.querySelector("button.insp-zgo") as HTMLElement);
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Initiative run-1");
      expect(live).toHaveTextContent(`widgets#${by === 12 ? 15 : 12}`);
    });

    it("opens an initiative with queued work and no ticket on its progress and backlog", async () => {
      const { user } = await mount({ flow: true, tree: [ticket(12, { status: "running" })] }, { flow: queuedFlow() });
      await user.click(screen.getByRole("button", { name: "Inspect Billing" }));
      const d = drawer();
      expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Billing");
      expect(within(d).getByRole("region", { name: "Progress" })).toHaveTextContent("2 open · ? total · 2 ready");
      expect(within(d).getByRole("region", { name: "Backlog and done" })).toHaveTextContent("Ready (2): widgets#30, widgets#31");
      expect(within(d).getByRole("button", { name: "Inspect widgets#30: Invoice export" })).toBeInTheDocument();
      expect(within(d).queryByRole("region", { name: /Open tickets/ })).toBeNull();
    });

    it("keeps the board-wide Needs you button working after the inspected initiative leaves", async () => {
      const other = ticket(20, { status: "running" });
      const tree = [ticket(12, { status: "running" }), other];
      const cards = [card({ id: "c9", ticket: "th-20", label: "widgets#20", text: "Merge #90?" })];
      const f = flowWith([rollup("run-1", { progress: { ...rollup("x").progress, ready: 0, graphReady: [] } })], [node(12, "run-1")]);
      const { user, emit } = await mount({ flow: true, tree, cards }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      await emit(boardState({ flow: true, tree: [other], cards, rev: 2 }));
      expect(drawer()).toHaveAttribute("data-gone");
      await user.click(within(drawer()).getByRole("button", { name: "Go to Needs you, 1 card" }));
      expect(goToCard).toHaveBeenCalledWith(null);
    });

    it("keeps a stop's held row on the report it named when another report, even one reusing its id, takes its place", async () => {
      const tree = [ticket(12, { status: "running" }), ticket(13, { workers: [worker("w-13", { status: "failed", label: "widgets#13 PR 1/2", upAt: minsAgo(90) })] })];
      const report = (id: string, token: string) => card({ id, token, handle: token, kind: "report", ticket: "th-13", label: "widgets#13", text: `Build failed (${token})`, worker: { thread: "w-13", label: "widgets#13 PR 1/2" } as PlacedCard["worker"] });
      const f = flowWith([rollup("run-1")], [node(12, "run-1"), node(13, "run-1")]);
      const { user, emit } = await mount({ flow: true, tree, cards: [report("r1", "tok-a")] }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const rows = () => [...within(drawer()).getByRole("region", { name: /Needs investigation/ }).querySelectorAll<HTMLElement>("li")];
      expect(rows()).toHaveLength(1);
      await emit(boardState({ flow: true, tree, cards: [report("r1", "tok-b")], rev: 2 }));
      const [old, now] = rows() as [HTMLElement, HTMLElement];
      expect(old).toHaveAttribute("data-gone", "");
      expect(now).not.toHaveAttribute("data-gone");
      await user.click(within(old).getByRole("button", { name: "Inspect widgets#13 PR 1/2" }));
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Initiative run-1");
    });

    it("names each ticket and pull request by its exact repository when two repos share an issue number", async () => {
      const gadgets = (n: number, thread: string, owner = "acme", repo = "gadgets") =>
        ticket(n, { thread, label: `${repo}#${n}`, issue: `${owner}/${repo}#${n}`, repo: `${owner}/${repo}`, title: `${owner} ${repo} ${n}`, status: "running", pr: pr(81, { url: `https://github.com/${owner}/${repo}/pull/81` }) });
      const tree = [ticket(12, { status: "running", pr: pr(81) }), gadgets(12, "th-g12"), gadgets(12, "th-x12", "globex", "widgets")];
      const gnode = (thread: string, owner: string, repo: string) => node(12, "run-1", { id: `${owner}/${repo}#12`, repo: `${owner}/${repo}`, label: `${repo}#12`, url: `https://github.com/${owner}/${repo}/issues/12`, ticket: { thread, link: null, status: "running" } });
      const f = flowWith([rollup("run-1")], [node(12, "run-1"), gnode("th-g12", "acme", "gadgets"), gnode("th-x12", "globex", "widgets")]);
      const { user } = await mount({ flow: true, tree }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const d = drawer();
      const tix = within(d).getByRole("region", { name: /Open tickets/ });
      expect([...tix.querySelectorAll(".insp-zk")].map((el) => el.textContent).sort()).toEqual(["acme/widgets#12", "gadgets#12", "globex/widgets#12"]);
      const prs = within(d).getByRole("region", { name: /PR chain/ });
      expect(within(prs).getAllByRole("link").map((a) => a.textContent).sort()).toEqual(["PR acme/widgets#81", "PR gadgets#81", "PR globex/widgets#81"]);
      await user.click(within(tix).getByRole("button", { name: /^gadgets#12/ }));
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("acme gadgets 12");
    });

    it("lists the initiative's stops and opens the failed worker from them", async () => {
      const tree = [ticket(12, { status: "running", workers: [worker("w-12", { status: "running" })] }), ticket(13, { workers: [worker("w-13", { status: "failed", label: "widgets#13 PR 1/2", upAt: minsAgo(90) })] })];
      const f = flowWith([rollup("run-1")], [node(12, "run-1"), node(13, "run-1")]);
      const { user } = await mount({ flow: true, tree }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const inv = within(drawer()).getByRole("region", { name: /Needs investigation/ });
      expect(inv).toHaveTextContent("Worker failed 1h");
      expect(inv).toHaveTextContent("widgets#13 PR 1/2");
      await user.click(within(inv).getByRole("button", { name: "Inspect widgets#13 PR 1/2" }));
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 13");
      expect(drawer().querySelector('.insp-w[data-inspected]')).toHaveAttribute("data-worker", "w-13");
    });

    it("lists the report of a stuck launch that never got a thread", async () => {
      const tree = [ticket(12, { status: "running" }), ticket(14, { thread: null, status: "stuck", lastProgressAt: minsAgo(90) })];
      const cards = [card({ id: "r1", kind: "report", text: "never joined", ticket: null, label: "widgets#14" })];
      const f = flowWith([rollup("run-1")], [node(12, "run-1"), node(14, "run-1")]);
      const { user } = await mount({ flow: true, tree, cards }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const needs = within(drawer()).getByRole("region", { name: /^Needs you/ });
      const item = needs.querySelector<HTMLElement>('[data-ask-item="r1"]') as HTMLElement;
      expect(item).toHaveTextContent("widgets#14");
      expect(item).not.toHaveAttribute("data-snoozed");
      expect(within(item).getByRole("button", { name: "Go to card r1 widgets#14 in Needs you" })).toBeInTheDocument();
    });

    it("names two repositories' stops apart when they share an issue number", async () => {
      const failed = (owner: string, thread: string) =>
        ticket(12, { thread, label: "widgets#12", issue: `${owner}/widgets#12`, repo: `${owner}/widgets`, title: `${owner} widgets 12`, workers: [worker(`w-${owner}`, { status: "failed", label: "widgets#12 PR 1/2", upAt: minsAgo(90) })] });
      const globex = node(12, "run-1", { id: "globex/widgets#12", repo: "globex/widgets", label: "widgets#12", url: "https://github.com/globex/widgets/issues/12", ticket: { thread: "th-x12", link: null, status: "idle" } });
      const f = flowWith([rollup("run-1")], [node(12, "run-1"), globex]);
      const { user } = await mount({ flow: true, tree: [failed("acme", "th-12"), failed("globex", "th-x12")] }, { flow: f });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      const inv = within(drawer()).getByRole("region", { name: /Needs investigation/ });
      expect(within(inv).getByRole("button", { name: "Inspect acme/widgets#12 PR 1/2" })).toBeInTheDocument();
      await user.click(within(inv).getByRole("button", { name: "Inspect globex/widgets#12 PR 1/2" }));
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("globex widgets 12");
    });

    it("announces an ask that falls due in the same update another leaves", async () => {
      const { tree, cards, flow } = asked();
      const { user, emit } = await mount({ flow: true, tree, cards }, { flow });
      await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
      expect(announced()).not.toContain("a new ask is due");
      const swap = card({ id: "c9", token: "tok-c9", ticket: "th-12", label: "widgets#12", text: "Ship PR #81?" });
      await emit(boardState({ flow: true, tree, cards: [swap, ...cards.slice(1)], rev: 2 }));
      expect(announced()).toContain("Needs you 1: a new ask is due.");
    });
  });

  it("keeps a worker's other issue and parent beside the ticket's own action", async () => {
    const w = { ...worker("w-12", { status: "running", label: "widgets#12 PR 1/2", pr: pr(81) }), issue: "acme/gizmo#12", parentIssue: "acme/gizmo#9" };
    const tree = [ticket(12, { status: "running", workers: [w] })];
    const { user } = await mount({ tree }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "ticket"]] });
    await user.click(screen.getByRole("button", { name: "ticket" }));
    const d = within(drawer());
    expect(d.getByRole("link", { name: "Issue acme/gizmo#12 for widgets#12 on GitHub" })).toHaveTextContent("acme/gizmo#12");
    expect(d.getByRole("link", { name: "Issue acme/gizmo#12 for widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/gizmo/issues/12");
    expect(d.getByRole("link", { name: "Parent issue acme/gizmo#9 for widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/gizmo/issues/9");
    expect(d.getByRole("link", { name: "Open issue widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/12");
    expect(d.getByRole("button", { name: "Pause ticket widgets#12" })).toHaveTextContent("Pause ticket");
    expect(d.getByRole("button", { name: "Pause worker widgets#12 PR 1/2" })).toHaveTextContent("Pause worker");
  });

  it("opens the PR picked from the PR chain when a worker has several", async () => {
    const { tree: base, flow } = epic();
    const w = worker("w-12", { status: "running", label: "widgets#12 PR 1/2 build", pr: pr(81), otherPrs: [pr(82)] });
    const tree = [ticket(12, { status: "running", workers: [w] }), ...base.slice(1)];
    const { user } = await mount({ flow: true, tree }, { flow });
    await user.click(screen.getByRole("button", { name: "Inspect Initiative run-1" }));
    const prs = within(drawer()).getByRole("region", { name: /PR chain/ });
    const row = within(prs).getByRole("link", { name: "PR widgets#82" }).closest("li") as HTMLElement;
    await user.click(within(row).getAllByRole("button")[0] as HTMLElement);
    expect(within(drawer()).getByRole("link", { name: "Open PR #82 for widgets#12 on GitHub" })).toBeInTheDocument();
  });

  it("settles a finished ticket and restores a settled one", async () => {
    const { user, api } = await mount(
      { tree: [ticket(12, { done: true })], settled: { tickets: [ticket(13)], asks: [] } },
      {
        openers: [
          [{ kind: "ticket", key: "th-12", worker: null }, "done"],
          [{ kind: "ticket", key: "th-13", worker: null }, "settled"],
        ],
      },
    );
    await user.click(screen.getByRole("button", { name: "done" }));
    expect(within(drawer()).queryByRole("button", { name: "Restore widgets#12" })).toBeNull();
    await user.click(within(drawer()).getByRole("button", { name: "Settle widgets#12" }));
    await settle();
    expect(api.settleTicket).toHaveBeenCalledWith("th-12", true);
    await user.click(within(drawer()).getByRole("button", { name: "Close details" }));
    await user.click(screen.getByRole("button", { name: "settled" }));
    expect(within(drawer()).queryByRole("button", { name: "Settle widgets#13" })).toBeNull();
    await user.click(within(drawer()).getByRole("button", { name: "Restore widgets#13" }));
    await settle();
    expect(api.settleTicket).toHaveBeenLastCalledWith("th-13", false);
  });

  it("moves to a dependency chip's issue and Escape still returns to the first opener", async () => {
    const { tree, flow } = epic();
    const { user } = await mount({ flow: true, tree }, { flow });
    const opener = await rowButton(user);
    await user.click(opener);
    await user.click(within(drawer()).getByRole("button", { name: "Inspect widgets#7: Issue 7, ready" }));
    const d = drawer();
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Issue 7");
    expect(within(d).getByRole("heading", { level: 2 })).toHaveFocus();
    expect(within(d).getByRole("region", { name: "Flow" })).toHaveTextContent("In the ready queue.");
    expect(within(d).getByRole("group", { name: "Unlocks, 3 issues" })).toHaveTextContent("widgets#12running");
    expect(within(d).getByRole("region", { name: /Links & impact/ })).toHaveTextContent("1 direct · 3 total");
    expect(within(d).queryByRole("button", { name: /Pause/ })).toBeNull();
    expect(within(d).getByRole("navigation", { name: "Breadcrumb" })).toHaveTextContent("InitiativesInitiative run-1widgets#7");

    await user.click(within(d).getByRole("button", { name: "Inspect widgets#12: Issue 12, running" }));
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    await user.keyboard("{Escape}");
    expect(opener).toHaveFocus();
  });

  it("labels every dependency action with whether it writes to GitHub", async () => {
    const { tree, flow } = epic();
    flow.graph!.edges = [
      { from: "acme/widgets#12", to: "acme/widgets#13", kind: "fileConflict", source: "code", files: ["src/a.rs"] },
      { from: "acme/widgets#12", to: "acme/widgets#14", kind: "codeDep", source: "code", symbols: ["parse"] },
      { from: "acme/widgets#7", to: "acme/widgets#12", kind: "fileConflict", source: "code", files: ["src/b.rs"] },
    ];
    flow.graph!.dismissedEdges = [{ from: "acme/widgets#12", to: "acme/widgets#8", kind: "fileConflict", at: new Date(NOW).toISOString() }];
    const { api, user } = await mount({ flow: true, tree }, { flow });
    await user.click(await rowButton(user));
    const d = drawer();
    const deps = d.querySelector<HTMLElement>(".insp-deps")!;
    const acts = () => [...deps.querySelectorAll<HTMLButtonElement>("button[data-edge-act]")].map((b) => [b.textContent, b.dataset.writes]);
    expect(acts()).toEqual([]);
    await user.click(within(d).getByRole("button", { name: "Edit flow, links, track and priority" }));
    expect(acts()).toEqual([
      ["Remove GitHub link", "github"],
      ["Remove GitHub link", "github"],
    ]);
    const sug = within(deps).getByRole("button", { name: "Suggested links (3)" });
    expect(sug).toHaveAttribute("aria-expanded", "false");
    await user.click(sug);
    expect(within(deps).getByRole("group", { name: "Suggested links, 3 links" })).toHaveTextContent("Only a file overlap can hold this issue back");
    expect(acts()).toEqual([
      ["Remove GitHub link", "github"],
      ["Remove GitHub link", "github"],
      ["Review blocker for GitHub", "github"],
      ["Ignore (board only)", "board"],
      ["Review blocker for GitHub", "github"],
      ["Ignore (board only)", "board"],
    ]);
    await user.click(within(deps).getByRole("button", { name: "Show 1 more link" }));
    expect(acts().slice(6)).toEqual([
      ["Make blocker on GitHub", "github"],
      ["Ignore (board only)", "board"],
    ]);
    expect([...deps.querySelectorAll("button[data-edge-act]")].every((b) => b.querySelector("svg") === null)).toBe(true);
    expect(within(deps).getByRole("button", { name: "Remove GitHub link: blocked-by link with widgets#7" })).toBeInTheDocument();

    await user.click(within(deps).getByRole("button", { name: "Review blocker for GitHub: mark widgets#13 blocked by widgets#12" }));
    expect(api.editEdge).not.toHaveBeenCalled();
    const review = d.querySelector<HTMLElement>(".insp-edit-msg")!;
    expect(review).toHaveTextContent("Confirm fileConflict: acme/widgets#13 blocked by acme/widgets#12");
    const proposal = within(review).getByText("Confirm fileConflict: acme/widgets#13 blocked by acme/widgets#12");
    expect(proposal).toHaveFocus();
    await user.click(within(review).getByRole("button", { name: "Flip" }));
    expect(review).toHaveTextContent("Confirm fileConflict: acme/widgets#12 blocked by acme/widgets#13");
    expect(within(review).getByRole("button", { name: "Flip" })).toHaveFocus();
    await user.click(within(deps).getByRole("button", { name: "Review blocker for GitHub: mark widgets#13 blocked by widgets#12" }));
    expect(proposal).toHaveTextContent("Confirm fileConflict: acme/widgets#13 blocked by acme/widgets#12");
    expect(within(review).getByText("Confirm fileConflict: acme/widgets#13 blocked by acme/widgets#12")).toHaveFocus();
    await user.click(within(deps).getByRole("button", { name: "Review blocker for GitHub: mark widgets#7 blocked by widgets#12" }));
    expect(within(review).getByText("Confirm fileConflict: acme/widgets#7 blocked by acme/widgets#12")).toHaveFocus();
    await user.click(within(deps).getByRole("button", { name: "Review blocker for GitHub: mark widgets#13 blocked by widgets#12" }));
    expect(api.editEdge).not.toHaveBeenCalled();
    await user.click(within(review).getByRole("button", { name: "Confirm on GitHub" }));
    await settle();
    expect(api.editEdge).toHaveBeenLastCalledWith({ action: "confirm", from: "acme/widgets#13", to: "acme/widgets#12", kind: "fileConflict" });

    await user.click(within(deps).getByRole("button", { name: "Make blocker on GitHub: mark widgets#12 blocked by widgets#14" }));
    await settle();
    expect(api.editEdge).toHaveBeenLastCalledWith({ action: "confirm", from: "acme/widgets#12", to: "acme/widgets#14", kind: "codeDep" });

    await user.click(within(deps).getByRole("button", { name: "Ignore (board only): code dependency with widgets#14" }));
    await settle();
    expect(api.editEdge).toHaveBeenLastCalledWith({ action: "dismiss", from: "acme/widgets#12", to: "acme/widgets#14", kind: "codeDep" });

    const restore = within(d).getByRole("button", { name: "Restore (board only): fileConflict link with widgets#8" });
    expect(restore).toHaveTextContent("Restore (board only)");
    expect(restore).toHaveAttribute("data-writes", "board");
  });

  it("shows what holds an issue and keeps the guesses collapsed and counted", async () => {
    const { tree, flow } = epic();
    flow.graph!.nodes.push(node(15, "run-1", { ticket: null, title: "Issue 15" }), node(16, "run-1", { ticket: null, flowList: "queue" }));
    flow.graph!.edges = [
      { from: "acme/widgets#12", to: "acme/widgets#15", kind: "fileConflict", source: "code", files: ["src/a.rs", "src/b.rs"] },
      { from: "acme/widgets#15", to: "acme/widgets#16", kind: "fileConflict", source: "code", files: ["src/c.rs"] },
      { from: "acme/widgets#15", to: "acme/widgets#14", kind: "codeDep", source: "code", modules: ["parse"] },
    ];
    flow.blocked = [
      {
        repo: "acme/widgets",
        number: 15,
        label: "widgets#15",
        url: "https://github.com/acme/widgets/issues/15",
        title: "Issue 15",
        blockers: [],
        moreBlockers: false,
        external: false,
        fileConflicts: [{ repo: "acme/widgets", number: 12, label: "widgets#12", url: "https://github.com/acme/widgets/issues/12", files: ["src/a.rs", "src/b.rs"] }],
        priority: null,
        milestone: null,
        createdAt: "2026-12-01T00:00:00Z",
        parent: null,
        unblockedBy: [],
      },
    ];
    for (const n of flow.graph!.nodes) if (n.id === "acme/widgets#15") n.flowList = "blocked";
    const { user } = await mount({ flow: true, tree }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#15" }, "issue 15"]] });
    await user.click(screen.getByRole("button", { name: "issue 15" }));
    const d = drawer();
    const flowReg = within(d).getByRole("region", { name: "Flow" });
    expect(flowReg).toHaveTextContent("Held by a file conflict with a running ticket.");
    const blockersList = within(flowReg).getByRole("list", { name: "Blocking issues" });
    expect(blockersList).toHaveTextContent("widgets#12");
    expect(within(blockersList).getByText("Holds this issue")).toHaveAttribute("title", expect.stringContaining("serialization is on"));
    expect(within(blockersList).queryByText("src/a.rs, src/b.rs")).toBeNull();
    await user.click(within(blockersList).getByRole("button", { name: "Show 2 files shared with widgets#12" }));
    expect(within(blockersList).getByText("src/a.rs, src/b.rs")).toBeVisible();
    expect(within(blockersList).getByRole("button", { name: "Review blocker for GitHub: mark widgets#15 blocked by widgets#12" })).toHaveAttribute("data-writes", "github");
    const deps = within(d).getByRole("region", { name: /Links & impact/ });
    expect(deps.querySelectorAll(".insp-dep")).toHaveLength(0);

    const sug = within(deps).getByRole("button", { name: "Suggested links (2)" });
    expect(within(deps).queryByText("widgets#16")).toBeNull();
    await user.click(sug);
    const group = within(deps).getByRole("group", { name: "Suggested links, 2 links" });
    expect(group).toHaveTextContent("then this issue waits while the other one runs, and the flow queue never offers or launches the two together.");
    expect(within(group).getByText("Edits the same files")).toBeInTheDocument();
    expect(within(group).getByRole("button", { name: "Ignore (board only): file overlap with widgets#16" })).toHaveAttribute("data-writes", "board");
    expect(within(group).queryByText("widgets#14")).toBeNull();
    await user.click(within(group).getByRole("button", { name: "Show 1 more link" }));
    expect(within(group).getByText("This issue uses its code")).toBeInTheDocument();
    expect(within(group).getByRole("button", { name: "Make blocker on GitHub: mark widgets#15 blocked by widgets#14" })).toHaveAttribute("data-writes", "github");
    expect(d.querySelector(".insp-tag")?.textContent ?? "").not.toBe("code");
  });

  it("shows holding open PR links with draft state and author when inspecting a blocked issue", async () => {
    const flow = flowView({
      graph: { nodes: [node(21, null, { ticket: null, title: "Issue 21", flowList: "blocked" })], edges: [], warnings: [] },
      blocked: [
        {
          repo: "acme/widgets",
          number: 21,
          label: "widgets#21",
          url: "https://github.com/acme/widgets/issues/21",
          title: "Issue 21",
          blockers: [],
          moreBlockers: false,
          external: false,
          openPrs: [{ repo: "acme/widgets", number: 88, url: "https://github.com/acme/widgets/pull/88", draft: true, author: "contributor", title: "Draft work" }],
          priority: null,
          milestone: null,
          createdAt: "2026-12-01T00:00:00Z",
          parent: null,
          unblockedBy: [],
        },
      ],
    });
    const { user } = await mount({ flow: true, tree: [] }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#21" }, "issue 21"]] });
    await user.click(screen.getByRole("button", { name: "issue 21" }));
    const region = within(drawer()).getByRole("region", { name: "Flow" });
    expect(region).toHaveTextContent("Held by open PR #88 (draft by @contributor) until it merges or closes.");
    const link = within(region).getByRole("link", { name: "Open PR #88 (draft by @contributor) on GitHub" });
    expect(link).toHaveAttribute("href", "https://github.com/acme/widgets/pull/88");
    expect(link).toHaveTextContent("PR #88");
  });

  it("resolves a card to its ticket and shades that card", async () => {
    const tree = [ticket(12, { status: "idle" })];
    const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" });
    const { user } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    const d = drawer();
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    const needs = within(d).getByRole("region", { name: /Needs you/ });
    expect(needs.querySelector("[data-inspected]")).toHaveTextContent("Merge gate");
    expect(screen.getByRole("button", { name: "card c1" })).toHaveAttribute("data-inspected", "true");
    await user.click(within(needs).getByRole("button", { name: "Go to card c1 widgets#12 in Needs you" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(goToCard).toHaveBeenCalledWith("c1");
  });

  it("says a card left the board when its ticket keeps running, and keeps focus and the ticket's buttons", async () => {
    const tree = [ticket(12, { status: "running" })];
    const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" });
    const { user, emit } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    const pause = within(drawer()).getByRole("button", { name: "Pause ticket widgets#12" });
    pause.focus();
    await emit(boardState({ tree, cards: [], rev: 2 }));
    const d = drawer();
    expect(d.querySelector(".insp-gone")).toHaveTextContent("Card c1 was resolved. This ticket's details are below.");
    expect(announced()).toContain("Card c1 was resolved. This ticket's details are below.");
    expect(d).not.toHaveAttribute("data-gone");
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    expect(pause).toHaveFocus();
    expect(pause).not.toHaveAttribute("aria-disabled");
    await emit(boardState({ tree: [], cards: [], rev: 3 }));
    expect(announced()).toContain("This ticket is no longer on the board. Its last known state is below.");
    expect(announced()).not.toContain("Card c1 was resolved.");
  });

  it("still says a card left when a new card reuses its id, on its ticket or another", async () => {
    const tree = [ticket(12, { status: "running" }), ticket(13, { status: "running" })];
    const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" });
    const { user, emit } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    for (const [rev, th] of [[2, "th-12"], [3, "th-13"]] as const) {
      const reused = card({ id: "c1", ticket: th, label: "widgets#12", text: "Merge #82 at d4db97c?", token: "tok-9" });
      await emit(boardState({ tree, cards: [reused], rev }));
      expect(drawer().querySelector(".insp-gone")).toHaveTextContent("Card c1 was resolved.");
      expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
      expect(drawer().querySelector("[data-inspected]")).toBeNull();
    }
  });

  it("says a card moved when another ticket adopts it", async () => {
    const tree = [ticket(12, { status: "running" }), ticket(13, { status: "running" })];
    const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" });
    const { user, emit } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    await emit(boardState({ tree, cards: [{ ...c, ticket: "th-13", token: "tok-1.1" }], rev: 2 }));
    expect(drawer().querySelector(".insp-gone")).toHaveTextContent("Card c1 moved to another ticket. This ticket's details are below.");
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    await emit(boardState({ tree, cards: [{ ...c, token: "tok-1.2" }], rev: 3 }));
    expect(drawer().querySelector(".insp-gone")).toBeNull();
    expect(announced()).not.toContain("moved");
    await emit(boardState({ tree, cards: [{ ...c, ticket: "th-13", token: "tok-1.3" }], rev: 4 }));
    expect(announced()).toContain("Card c1 moved to another ticket.");
  });

  it("asks the card's own question when it names a pull request it does not merge", async () => {
    const c = card({
      id: "c1", ticket: "th-12", label: "widgets#12", kind: "blocker", options: ["retry", "revert"],
      text: 'CI is red on main after the rename. Retry the run, or revert #991?\n\n- "retry": reruns the failed checks\n- "revert": reverts PR #991',
    });
    const { user } = await mount({ tree: [ticket(12)], cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    const needs = within(within(drawer()).getByRole("region", { name: /Needs you/ }));
    expect(needs.getByText("Retry the run, or revert #991?")).toBeVisible();
    expect(needs.getByText("CI is red on main after the rename.")).toBeVisible();
    expect(needs.queryByText(/^Your call on/)).toBeNull();
  });

  it("warns beside Merge when the card names more than one pull request", async () => {
    const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", options: ["merge", "hold"], text: "PR #991 at d4db97c is green. PR #992 is green too. Merge or hold?" });
    const { user } = await mount({ tree: [ticket(12)], cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    expect(drawer().querySelector(".insp-dc-unsure")).toHaveTextContent("See Full message.");
  });

  it("shows the same specific review and both consequences as answerable choices on the ticket", async () => {
    const text = "decide each open review finding: fix it, or ship as is";
    const c = card({ ticket: "th-12", text, options: ["fix it", "ship as is"],
      glanceText: `**ACTION NEEDED:** ${text}\n**Decide:** Handle the duplicate?\n- "fix it": retry safely\n- "ship as is": risk repeated writes`,
    });
    const { user } = await mount({ tree: [ticket(12)], cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    const needs = within(within(drawer()).getByRole("region", { name: /Needs you/ }));
    expect(needs.getByText("Handle the duplicate?")).toBeVisible();
    expect(needs.getByText("acme/widgets#12")).toBeVisible();
    expect(needs.getByRole("button", { name: /fix it, reply/i })).toHaveTextContent("retry safely");
    expect(needs.getByRole("button", { name: /ship as is, reply/i })).toHaveTextContent("risk repeated writes");
  });

  it("keeps the exact consequence of each option, answers with undo, and navigates to the live card", async () => {
    const tree = [ticket(12, { status: "failed" })];
    const c = card({
      id: "c1", ticket: "th-12", label: "widgets#12", kind: "blocker", options: ["retry", "drop"],
      text: 'The worker failed. Retry, or drop the ticket?\n\n- "retry": relaunches the worker\n- "drop": closes widgets#12',
    });
    const { user, api } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
    await user.click(screen.getByRole("button", { name: "card c1" }));
    const needs = within(within(drawer()).getByRole("region", { name: /Needs you/ }));
    expect(needs.getByText("The worker failed.")).toBeVisible();
    const retryBtn = needs.getByRole("button", { name: /Retry, reply/i });
    const dropBtn = needs.getByRole("button", { name: /Drop ticket, reply/i });
    expect(retryBtn).toHaveTextContent("relaunches the worker");
    expect(dropBtn).toHaveTextContent("closes widgets#12");
    expect(needs.getByRole("button", { name: "Full message for card c1 widgets#12" })).toHaveTextContent("Full message");

    await user.click(retryBtn);
    const undo = needs.getByRole("button", { name: /Undo reply .*retry.* to c1/i });
    expect(undo).toHaveFocus();
    await user.click(undo);
    expect(api.answerCard).not.toHaveBeenCalled();

    await user.click(needs.getByRole("button", { name: "Go to card c1 widgets#12 in Needs you" }));
    expect(goToCard).toHaveBeenCalledWith("c1");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("marks a failing pull request as alert rather than review and renders the four-stop journey", async () => {
    const failing = pr(410, {
      url: "https://github.com/acme/widgets/pull/410",
      verdict: "checksFailing",
      readiness: { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "failing" },
    });
    const tree = [
      ticket(12, {
        status: "idle",
        pr: failing,
        workers: [worker("w-12", { status: "failed", label: "widgets#12 PR 1/1", pr: failing })],
      }),
    ];
    const { user } = await mount({ tree }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open ticket 12"]] });
    await user.click(screen.getByRole("button", { name: "open ticket 12" }));
    const d = drawer();
    const prMarks = [...d.querySelectorAll<HTMLElement>(".insp-prl .mark")];
    expect(prMarks).toHaveLength(1);
    expect(prMarks[0]).toHaveAttribute("data-mark", "alert");
    expect(prMarks[0]).toHaveTextContent("#410 CI failing");
    const steps = [...d.querySelectorAll<HTMLElement>(".insp-ribbon .insp-rib-btn")];
    expect(steps.map((s) => s.dataset.status)).toEqual(["past", "past", "now", "next"]);
    expect(d.querySelector(".insp-then-deck")).toHaveTextContent("#410 needs its checks fixed");
  });

  describe("Full message", () => {
    let unstub: () => void = () => {};
    beforeEach(() => {
      unstub = stubShowModal();
    });
    afterEach(() => unstub());

    it("opens the full message over the drawer from a card under its ticket, and Escape closes only the dialog", async () => {
      const tree = [ticket(12, { status: "idle" })];
      const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81 at d4db97c?" });
      const { user, api } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "card c1"]] });
      await user.click(screen.getByRole("button", { name: "card c1" }));
      const d = screen.getByRole("dialog", { name: "Ticket 12" });
      const needs = within(d).getByRole("region", { name: /Needs you/ });
      const full = within(needs).getByRole("button", { name: "Full message for card c1 widgets#12" });
      expect(full).toHaveAttribute("aria-haspopup", "dialog");
      expect(full.closest(".icon-btn-wrap")?.previousElementSibling).toHaveAccessibleName("Go to card c1 widgets#12 in Needs you");
      await user.click(full);
      await settle();
      const msg = screen.getByRole("dialog", { name: "widgets#12 Ticket 12" });
      expect(api.message).toHaveBeenCalledWith("m1");
      expect(within(msg).getByRole("heading", { level: 2 })).toHaveFocus();
      fireEvent.keyDown(msg, { key: "Escape" });
      expect(screen.queryByRole("dialog", { name: "widgets#12 Ticket 12" })).toBeNull();
      expect(screen.getByRole("dialog", { name: "Ticket 12" })).toBeInTheDocument();
      expect(full).toHaveFocus();
    });

    it("opens the full message from a card shown on its own", async () => {
      const c = card({ id: "c5", ticket: "elsewhere", label: "gizmo#5", text: "Review https://github.com/acme/gizmo/pull/9 please" });
      const { user } = await mount({ cards: [c] }, { openers: [[{ kind: "card", key: "c5" }, "card c5"]] });
      await user.click(screen.getByRole("button", { name: "card c5" }));
      const acts = within(drawer()).getByRole("group", { name: "Actions" });
      const full = within(acts).getByRole("button", { name: "Full message for card c5 gizmo#5" });
      expect(full.closest(".icon-btn-wrap")?.nextElementSibling).toHaveAccessibleName("Go to card c5 gizmo#5 in Needs you");
      await user.click(full);
      await settle();
      expect(screen.getByRole("dialog", { name: "gizmo#5" })).toBeInTheDocument();
      await user.click(within(screen.getByRole("dialog", { name: "gizmo#5" })).getByRole("button", { name: "Close" }));
      expect(screen.queryByRole("dialog", { name: "gizmo#5" })).toBeNull();
      expect(full).toHaveFocus();
    });

    it("offers no Full message on a card the drawer kept after it resolved", async () => {
      const c = card({ id: "c5", ticket: "elsewhere", label: "gizmo#5", text: "Review https://github.com/acme/gizmo/pull/9 please" });
      const { user, emit } = await mount({ cards: [c] }, { openers: [[{ kind: "card", key: "c5" }, "card c5"]] });
      await user.click(screen.getByRole("button", { name: "card c5" }));
      expect(within(drawer()).getByRole("button", { name: "Full message for card c5 gizmo#5" })).toBeInTheDocument();
      await emit(boardState({ cards: [], rev: 2 }));
      expect(within(drawer()).getByRole("button", { name: "Go to card c5 gizmo#5 in Needs you" })).toHaveAttribute("aria-disabled", "true");
      expect(within(drawer()).queryByRole("button", { name: "Full message for card c5 gizmo#5" })).toBeNull();
    });
  });

  it("closes the drawer before a full message it cannot show modally", async () => {
    const c = card({ id: "c5", ticket: "elsewhere", label: "gizmo#5", text: "Review please" });
    const { user } = await mount({ cards: [c] }, { openers: [[{ kind: "card", key: "c5" }, "card c5"]] });
    await user.click(screen.getByRole("button", { name: "card c5" }));
    await user.click(within(drawer()).getByRole("button", { name: "Full message for card c5 gizmo#5" }));
    await settle();
    expect(screen.queryByRole("dialog", { name: "gizmo#5" })).toBeInTheDocument();
    expect(document.querySelector(".insp")).toBeNull();
  });

  it("shows a card whose ticket is not on the board at the card level", async () => {
    const c = card({ id: "c5", ticket: "elsewhere", label: "gizmo#5", text: "Review https://github.com/acme/gizmo/pull/9 please" });
    const { user } = await mount({ cards: [c] }, { openers: [[{ kind: "card", key: "c5" }, "card c5"]] });
    await user.click(screen.getByRole("button", { name: "card c5" }));
    const d = drawer();
    expect(within(d).getByRole("region", { name: "Message" })).toHaveTextContent("Review https://github.com/acme/gizmo/pull/9 please");
    expect(within(d).getByRole("link", { name: "Review PR #9 for card c5 gizmo#5" })).toHaveTextContent("Review PR #9 on GitHub");
    await user.click(within(d).getByRole("button", { name: "Go to Needs you, 1 card" }));
    expect(goToCard).toHaveBeenCalledWith(null);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("names a GitLab ticket's merge request and card link on GitLab, and a GitHub one on GitHub", async () => {
    const mrUrl = "https://gitlab.acme.example/group/gizmo/-/merge_requests/48";
    const tree = [
      ticket(12, { pr: pr(81) }),
      ticket(7, { tracker: "gitlab", label: "gizmo#7", issue: "gitlab.acme.example/group/gizmo#7", repo: "group/gizmo", pr: pr(48, { url: mrUrl }) }),
      ticket(9, { label: "gizmo#9", issue: "http://git.acme.example:8081/group/gizmo/-/issues/9", repo: "group/gizmo" }),
    ];
    const c = card({ id: "c6", ticket: "elsewhere", label: "gizmo#7", text: `See https://runbook.example.test/deploy first, then review ${mrUrl} please` });
    const c2 = card({ id: "c7", ticket: "elsewhere", label: "gizmo#7", text: `Review ${mrUrl} please` });
    const openers: [InspectTarget, string][] = [
      [{ kind: "ticket", key: "th-12", worker: null }, "hub"],
      [{ kind: "ticket", key: "th-7", worker: null }, "lab"],
      [{ kind: "ticket", key: "th-9", worker: null }, "lab url"],
      [{ kind: "card", key: "c6" }, "card c6"],
      [{ kind: "card", key: "c7" }, "card c7"],
    ];
    const { user } = await mount({ tree, cards: [c, c2] }, { openers });
    await user.click(screen.getByRole("button", { name: "hub" }));
    expect(within(drawer()).getByRole("link", { name: "Open PR #81 for widgets#12 on GitHub" })).toHaveTextContent("PR #81");
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "lab" }));
    const d = drawer();
    expect(within(d).getByRole("link", { name: "Open MR !48 for gizmo#7 on GitLab" })).toHaveTextContent("MR !48 on GitLab");
    expect(within(d).getByRole("link", { name: "Open issue gizmo#7 on GitLab" })).toHaveAttribute("href", "https://gitlab.acme.example/group/gizmo/-/issues/7");
    expect(d.querySelector(".insp-acts")).not.toHaveTextContent(/GitHub|PR #/);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "lab url" }));
    expect(within(drawer()).getByRole("link", { name: "Open issue gizmo#9 on GitLab" })).toHaveAttribute("href", "http://git.acme.example:8081/group/gizmo/-/issues/9");
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "card c6" }));
    expect(within(drawer()).getByRole("link", { name: "Open link for card c6 gizmo#7" })).toHaveAttribute("href", "https://runbook.example.test/deploy");
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "card c7" }));
    expect(within(drawer()).getByRole("link", { name: "Review MR !48 on GitLab for card c7 gizmo#7" })).toHaveTextContent(/^Review MR !48 on GitLab$/);
  });

  it("keeps the last details and disables its buttons when the ticket leaves the board", async () => {
    const { tree, flow } = epic();
    const { user, emit } = await mount({ flow: true, tree }, { flow });
    await user.click(await rowButton(user));
    await emit(boardState({ flow: true, tree: [tree[1] as JsonValue], rev: 2 }));
    const d = drawer();
    expect(within(d).getByText("This ticket is no longer on the board. Its last known state is below.")).toBeInTheDocument();
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    expect(within(d).getByRole("button", { name: "Pause ticket widgets#12" })).toHaveAttribute("aria-disabled", "true");
    expect(within(d).getByRole("button", { name: "Close details" })).not.toHaveAttribute("aria-disabled");
  });

  it("does not open on an item already gone and says so", async () => {
    const { user } = await mount({ tree: [ticket(12)] }, { openers: [[{ kind: "ticket", key: "th-99", worker: null }, "gone"]] });
    await user.click(screen.getByRole("button", { name: "gone" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(announced()).toContain("This ticket is no longer on the board.");
  });

  it("pauses the ticket and shows a failed action in the error strip", async () => {
    const { tree, flow } = epic();
    const { user, api } = await mount({ flow: true, tree }, { flow });
    await user.click(await rowButton(user));
    await user.click(within(drawer()).getByRole("button", { name: "Pause ticket widgets#12" }));
    await settle();
    expect(api.pauseLink).toHaveBeenCalledWith("th-12", true);
    vi.mocked(api.pauseLink).mockRejectedValueOnce(new Error("link is gone"));
    await user.click(within(drawer()).getByRole("button", { name: "Pause worker widgets#12 PR 1/2 build" }));
    await settle();
    expect(api.pauseLink).toHaveBeenLastCalledWith("w-12", true);
    const strip = within(drawer()).getByRole("alert");
    expect(strip).toHaveTextContent("Pause widgets#12 PR 1/2 build: link is gone");
    await user.click(within(strip).getByRole("button", { name: "Close" }));
    expect(within(drawer()).queryByRole("alert")).toBeNull();
  });

  it("loads the whole latest message when the board holds only its start", async () => {
    const tree = [ticket(12, { last: { kind: "handoff", head: "The start of a long handoff...", handle: "h-1", iso: minsAgo(3), at: "10:27" } as never })];
    const { user, api } = await mount({ tree }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    let done: (v: { body: string }) => void = () => {};
    vi.mocked(api.message).mockImplementationOnce(() => new Promise((r) => (done = r)));
    await user.click(screen.getByRole("button", { name: "open" }));
    const latest = within(drawer()).getByRole("region", { name: /^Progress:/ });
    expect(latest).toHaveTextContent("The start of a long handoff...");
    expect(latest).toHaveTextContent("Handoff · 3m · Loading the full message.");
    await act(async () => done({ body: "The start of a long handoff, and the rest of it." }));
    expect(api.message).toHaveBeenCalledWith("h-1");
    expect(latest).toHaveTextContent("The start of a long handoff, and the rest of it.");
    expect(latest).not.toHaveTextContent("Loading");
  });

  it("reads an answered ticket's split plan and reloads it when a launch is reported", async () => {
    const plan = splitPlan();
    const launched = splitPlan({
      launches: [
        {
          pr: 1,
          thread: "th-w1",
          link: "https://t3.example/thread/th-w1",
          at: "2026-12-01T10:05:00Z",
          atLocal: "2026-12-01 03:05",
          model: "opus",
          effort: "high",
          instance: "claude-2",
          pool: "fleet",
          pick: "most headroom",
          skipped: ["`claude`: held at its 30% reserve with 20% left"],
          differences: ["instance claude-2, not claude"],
          notes: [],
        },
      ],
    });
    const tree = [ticket(12, { status: "running", plan: { id: "p7", at: plan.at, prs: 2, launches: 0, rev: 0 } })];
    const { user, api, emit } = await mount({ tree }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    vi.mocked(api.plan).mockResolvedValueOnce(plan).mockResolvedValueOnce(launched);
    await user.click(screen.getByRole("button", { name: "open" }));
    const sec = within(drawer()).getByRole("region", { name: /Split plan/ });
    await settle();
    expect(api.plan).toHaveBeenCalledWith("p7");
    expect(within(sec).getByRole("list", { name: "PRs in merge order" }).children).toHaveLength(2);
    expect(sec).not.toHaveTextContent("Launched");
    await emit(boardState({ rev: 2, tree: [ticket(12, { status: "running", plan: { id: "p7", at: plan.at, prs: 2, launches: 1, rev: 1 } })] }));
    await settle();
    expect(api.plan).toHaveBeenCalledTimes(2);
    const pr1 = within(sec).getByRole("list", { name: "PRs in merge order" }).children[0] as HTMLElement;
    expect(pr1).toHaveTextContent("Launchedopus, effort high on claude-2, picked from pool fleet (most headroom); skipped claude: held at its 30% reserve with 20% left");
    expect(pr1).toHaveTextContent("Differs from the plan: instance claude-2, not claude");
    expect(within(pr1).getByRole("link", { name: "Open the PR 1 worker thread" })).toHaveAttribute("href", "https://t3.example/thread/th-w1");
    const fixed = splitPlan({ launches: [{ ...launched.launches[0]!, at: "2026-12-01T10:09:00Z", instance: "claude", differences: [], notes: ["first reported at 2026-12-01 03:05 as opus, effort high on `claude-2`"] }] });
    vi.mocked(api.plan).mockResolvedValueOnce(fixed);
    await emit(boardState({ rev: 3, tree: [ticket(12, { status: "running", plan: { id: "p7", at: plan.at, prs: 2, launches: 1, rev: 2 } })] }));
    await settle();
    expect(api.plan).toHaveBeenCalledTimes(3);
    const again = within(sec).getByRole("list", { name: "PRs in merge order" }).children[0] as HTMLElement;
    expect(again).not.toHaveTextContent("Differs from the plan");
    expect(again).toHaveTextContent("first reported at 2026-12-01 03:05 as opus, effort high on claude-2");
  });

  it("shows a relayed card's plan on a ticket that has no plan of its own", async () => {
    const plan = splitPlan();
    const gate = card({ ticket: "th-12", text: "Approve the split?", options: ["approve"], plan });
    const { user, api } = await mount({ tree: [ticket(12, { status: "waiting" })], cards: [gate] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    await settle();
    const sec = within(drawer()).getByRole("region", { name: /Split plan/ });
    expect(api.plan).not.toHaveBeenCalled();
    expect(sec).not.toHaveTextContent("newer plan");
    expect(within(sec).getByRole("list", { name: "PRs in merge order" }).children).toHaveLength(2);
  });

  it("shows the plan the ticket's open card asks about, not a newer one", async () => {
    const plan = splitPlan();
    const gate = card({ ticket: "th-12", text: "Approve the split?", options: ["approve"], plan });
    const tree = [ticket(12, { status: "waiting", plan: { id: "p9", at: plan.at, prs: 3, launches: 0 } })];
    const { user, api } = await mount({ tree, cards: [gate] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    await settle();
    const sec = within(drawer()).getByRole("region", { name: /Split plan/ });
    expect(api.plan).not.toHaveBeenCalled();
    expect(sec).toHaveTextContent("This is the plan widgets#12's open card asks about. The ticket has made a newer plan, p9, since.");
    expect(within(sec).getByRole("list", { name: "PRs in merge order" }).children).toHaveLength(2);
    expect(within(sec).getByRole("button", { name: /^Full message for card/ })).toBeInTheDocument();
  });

  it("says when a ticket's split plan does not load", async () => {
    const tree = [ticket(12, { plan: { id: "p7", prs: 1, launches: 0 } })];
    const { user, api } = await mount({ tree }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    vi.mocked(api.plan).mockRejectedValueOnce(new Error("no split plan"));
    await user.click(screen.getByRole("button", { name: "open" }));
    await settle();
    expect(within(drawer()).getByRole("region", { name: /Split plan/ })).toHaveTextContent("The split plan for widgets#12 did not load: no split plan");
  });

  it("renders the latest message and a card message as Markdown", async () => {
    const tree = [ticket(12, { last: { kind: "handoff", head: "Shipped **the fix**:\n\n- one\n- two", iso: minsAgo(3), at: "10:27" } as never })];
    const c = card({ id: "c5", ticket: "elsewhere", label: "gizmo#5", text: "Please **merge** it:\n\n1. rebase\n2. merge" });
    const { user } = await mount({ tree, cards: [c] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"], [{ kind: "card", key: "c5" }, "card c5"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    const latest = within(drawer()).getByRole("region", { name: /^Progress:/ });
    expect(latest.querySelector("strong")).toHaveTextContent("the fix");
    expect(within(latest).getAllByRole("listitem").map((li) => li.textContent)).toEqual(expect.arrayContaining(["one", "two"]));
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "card c5" }));
    const msg = within(drawer()).getByRole("region", { name: "Message" });
    expect(msg.querySelector("strong")).toHaveTextContent("merge");
    expect(within(msg).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["rebase", "merge"]);
  });

  it("heads a pending launch's note Ticket off the flow graph", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" })];
    const { user } = await mount({ tree }, { openers: [[{ kind: "issue", key: "pending:widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(within(drawer()).getByRole("region", { name: "Ticket" })).toHaveTextContent("Preparing launch; the thread has not joined yet.");
  });

  it("heads a pending launch's note Flow on the flow graph", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" })];
    const flow = flowWith([], [node(8, null, { ticket: { thread: null, link: null, status: "launching" } })]);
    const { user } = await mount({ flow: true, tree }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(within(drawer()).getByRole("region", { name: "Flow" })).toHaveTextContent("Preparing launch; the thread has not joined yet.");
  });

  it("follows a pending launch off the flow graph to the ticket it joins", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" }), ticket(9)];
    const { user, emit } = await mount({ tree }, { openers: [[{ kind: "issue", key: "pending:widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    await emit(boardState({ tree: [ticket(8, { status: "running", launchId: "L8" }), ticket(9)], rev: 2 }));
    const d = drawer();
    expect(d).toHaveAttribute("data-kind", "ticket");
    expect(d).not.toHaveAttribute("data-gone");
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 8");
    expect(within(d).getByRole("button", { name: "Pause ticket widgets#8" })).not.toHaveAttribute("aria-disabled");
  });

  it("follows a pending launch on the flow graph to the ticket it joins", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" })];
    const flow = flowWith([], [node(8, null, { ticket: { thread: null, link: null, status: "launching" } })]);
    const { user, emit } = await mount({ flow: true, tree }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    await emit(boardState({ flow: true, tree: [ticket(8, { status: "running", launchId: "L8" })], rev: 2 }));
    const d = drawer();
    expect(d).toHaveAttribute("data-kind", "ticket");
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 8");
  });

  it("stays on a dropped graph launch when its replacement already has a thread", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" })];
    const flow = flowWith([], [node(8, null, { ticket: { thread: null, link: null, status: "launching" } })]);
    const { user, emit, api, store } = await mount({ flow: true, tree }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    vi.mocked(api.flow).mockResolvedValue(flowWith([], [node(8, null, { ticket: { thread: "th-8", link: "https://t3.example/th-8", status: "running" } })]));
    await emit(boardState({ flow: true, tree: [ticket(8, { status: "running", launchId: "L9" })], rev: 2 }));
    await act(async () => store.refreshFlow());
    expect(drawer()).toHaveAttribute("data-gone");
    expect(drawer()).toHaveAttribute("data-kind", "issue");
  });

  it("does not follow a dropped launch to a later launch of the same issue", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" }), ticket(9)];
    const { user, emit } = await mount({ tree }, { openers: [[{ kind: "issue", key: "pending:widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    await emit(boardState({ tree: [ticket(9)], rev: 2 }));
    expect(drawer()).toHaveAttribute("data-gone");
    await emit(boardState({ tree: [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L9" }), ticket(9)], rev: 3 }));
    expect(drawer()).toHaveAttribute("data-gone");
    await emit(boardState({ tree: [ticket(8, { status: "running", launchId: "L9" }), ticket(9)], rev: 4 }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    expect(within(drawer()).queryByRole("button", { name: "Pause ticket widgets#8" })).toBeNull();
  });

  it("does not follow a dropped launch whose replacement joined in the same update", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" }), ticket(9)];
    const { user, emit } = await mount({ tree }, { openers: [[{ kind: "issue", key: "pending:widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    await emit(boardState({ tree: [ticket(8, { status: "running", launchId: "L9" }), ticket(9)], rev: 2 }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    expect(within(drawer()).queryByRole("button", { name: "Pause ticket widgets#8" })).toBeNull();
  });

  it("does not take a fresh launch of the same issue for the one it showed", async () => {
    const tree = [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L8" }), ticket(9)];
    const { user, emit } = await mount({ tree }, { openers: [[{ kind: "issue", key: "pending:widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    await emit(boardState({ tree: [ticket(8, { thread: null, joined: false, status: "launching", launchId: "L9" }), ticket(9)], rev: 2 }));
    expect(drawer()).toHaveAttribute("data-gone");
    await emit(boardState({ tree: [ticket(8, { status: "running", launchId: "L9" }), ticket(9)], rev: 3 }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
    expect(within(drawer()).queryByRole("button", { name: "Pause ticket widgets#8" })).toBeNull();
  });

  it("leaves an issue that was never pending on the issue", async () => {
    const tree = [ticket(8, { status: "running" })];
    const flow = flowWith([], [node(8, null)]);
    const { user } = await mount({ flow: true, tree }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#8" }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(drawer()).toHaveAttribute("data-kind", "issue");
  });

  it("splits the PR pill on requested changes and discloses each item", async () => {
    const readiness = {
      reviewDecision: "CHANGES_REQUESTED",
      requestedChanges: {
        total: 23,
        items: [
          { id: 1, summary: "Rename the helper", path: "src/a.rs", line: 4, author: "rev", excerpt: "This name hides the intent.", reply: { author: "me", body: "Done" } },
          { id: 2, summary: "Add a test", outdated: true },
        ],
      },
    };
    const tree = [ticket(12, { pr: pr(81, { verdict: null, readiness: readiness as never }) })];
    const { user } = await mount({ tree }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    const d = drawer();
    const tog = within(d).getByRole("button", { name: "Show 23 requested changes on PR #81" });
    expect(tog).toHaveAttribute("aria-expanded", "false");
    expect(within(d).getByRole("link", { name: "Open PR #81 on GitHub, changes requested for widgets#12" })).toHaveTextContent("#81 changes · 23");
    await user.click(tog);
    expect(tog).toHaveAttribute("aria-expanded", "true");
    const panel = document.getElementById(tog.getAttribute("aria-controls") ?? "")!;
    expect(panel).toHaveTextContent("23 requested changesshowing 2 of 23");
    expect(panel).toHaveTextContent("21 more threads not shown");
    expect(within(panel).getByRole("link", { name: "Open review thread src/a.rs:4 on GitHub" })).toBeInTheDocument();
    expect(panel).toHaveTextContent("outdated · unresolved");
    const sum = within(panel).getByRole("button", { name: "Rename the helper" });
    const peek = document.getElementById(sum.getAttribute("aria-controls") ?? "")!;
    expect(peek).not.toBeVisible();
    await user.click(sum);
    expect(peek).toBeVisible();
    expect(peek).toHaveTextContent("This name hides the intent.me: Done");
  });

  it("keeps Tab inside the dialog and closes on a scrim click", async () => {
    const { tree, flow } = epic();
    const { user } = await mount({ flow: true, tree }, { flow });
    const opener = await rowButton(user);
    await user.click(opener);
    const d = drawer();
    const focusables = [...d.querySelectorAll<HTMLElement>("a[href], button")].filter((node) => !isInaccessible(node));
    focusables[focusables.length - 1]!.focus();
    await user.tab();
    expect(focusables[0]).toHaveFocus();
    await user.tab({ shift: true });
    expect(focusables[focusables.length - 1]).toHaveFocus();
    within(d).getByRole("heading", { level: 2 }).focus();
    await user.tab({ shift: true });
    expect(focusables[focusables.length - 1]).toHaveFocus();
    await user.click(document.querySelector<HTMLElement>(".insp-scrim")!);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(opener).toHaveFocus();
  });
});

describe("Inspector drawer on a new issue", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    localStorage.clear();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const ghOpen = (repo = "acme/widgets", number = 22) => ({
    ...newIssue("x").github,
    state: "open" as const,
    checkedAt: "2026-12-01T10:20:00Z",
    stale: null,
    repo,
    number,
  });
  const fresh = newIssue("n1", "acme/widgets", 21, {
    title: "Add retry",
    reason: "open",
    why: "Open on GitHub, and nothing on the board covers it.",
    github: ghOpen("acme/widgets", 21),
    note: "Found while reviewing **#81**.",
  });
  const covered = newIssue("n2", "acme/widgets", 22, {
    title: "Wire export",
    reason: "coverageEnded",
    why: "PR #88 merged, but GitHub still shows the issue open, and nothing else covers it.",
    github: ghOpen("acme/widgets", 22),
    note: "Found while reviewing **#81**.",
    coveredBy: [
      {
        kind: "merged",
        ticket: "widgets#12",
        ticketThread: "th-12",
        worker: "widgets#12 PR 1/1",
        thread: "w-12",
        link: null,
        status: "done",
        pr: { url: "https://github.com/acme/widgets/pull/88", number: 88, state: "merged" },
      },
    ],
  });
  const gone = newIssue("n4", "acme/ledger", 3, { title: "Ledger cleanup", dismissed: true, dismissedAt: "2026-12-01T10:20:00Z" });
  const state = (over: Partial<BoardState> = {}) => ({ tree: [ticket(12)], newIssues: [fresh, covered], dismissedIssues: [gone], ...over });
  const openers: [InspectTarget, string][] = [
    [{ kind: "new", key: "n1" }, "open n1"],
    [{ kind: "new", key: "n2" }, "open n2"],
    [{ kind: "new", key: "n4" }, "open n4"],
    [{ kind: "new", key: "n9" }, "open n9"],
  ];

  function ComposerProbe() {
    const c = useComposer();
    return <p data-testid="composer-probe">{c.open ? `${c.mode}:${c.drafts.launch}` : "closed"}</p>;
  }

  async function mountWithComposer(s: Partial<BoardState>, list: [InspectTarget, string][]) {
    return mountPane(
      <VoiceProvider storage={null}>
        <ComposerProvider>
          <ComposerProbe />
          {list.map(([t, name]) => (
            <Opener key={name} target={t} name={name} />
          ))}
          <InspectorDrawer onGoToCard={goToCard} />
        </ComposerProvider>
      </VoiceProvider>,
      boardState(s),
    );
  }

  it("shows a clean uncovered triage issue with Launch, Dismiss, note and Triage breadcrumb", async () => {
    const { user, api } = await mount(state(), { openers });
    await user.click(screen.getByRole("button", { name: "open n1" }));
    const d = drawer();
    expect(within(d).getByRole("heading", { level: 2 })).toHaveTextContent("Add retry");
    expect(within(d).getByRole("navigation", { name: "Breadcrumb" })).toHaveTextContent("Triagewidgets#21");
    expect(within(d).getByText("acme/widgets")).toBeInTheDocument();
    expect(within(d).getByRole("region", { name: "Why it waits" })).toHaveTextContent("Verified open · checked 10m");
    expect(within(d).getByRole("link", { name: "Open issue widgets#21 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/21");
    expect(within(d).getByRole("link", { name: "Open the thread that filed widgets#21" })).toHaveTextContent("Filing thread");
    const note = within(d).getByRole("region", { name: "Note from the filing thread" });
    expect(note.querySelector("strong")).toHaveTextContent("#81");
    expect(note).toHaveTextContent("Filed by Fix flaky sync · 30m");
    await user.click(within(d).getByRole("button", { name: "Launch a ticket for widgets#21" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n1", "launch");
    expect(announced()).toContain("Launched widgets#21.");
    await user.click(within(d).getByRole("button", { name: "Dismiss widgets#21" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n1", "dismiss");
  });

  it("shows View PR and inline Relaunch confirmation with explicit target for an open issue with a merged PR, and stops if it closes before submit", async () => {
    const { user, api, push } = await mountWithComposer(state(), openers);
    await user.click(screen.getByRole("button", { name: "open n2" }));
    const d = drawer();
    expect(within(d).getByText("review status")).toBeInTheDocument();
    const cov = within(d).getByRole("region", { name: /Previous coverage/ });
    expect(cov).toHaveTextContent("PR #88 merged from widgets#12 PR 1/1");
    const acts = [...within(d).getByRole("group", { name: "Actions" }).children].map((el) => el.textContent);
    expect(acts).toEqual(["View PR #88", "Relaunch…", "Dismiss", "Issue", "Filing thread"]);
    expect(within(d).queryByRole("button", { name: /^Launch/ })).toBeNull();

    // Opening Relaunch prepares inline confirmation bound to the report without touching the generic composer.
    await user.click(within(d).getByRole("button", { name: "Relaunch acme/widgets#22" }));
    const confirmRegion = within(d).getByRole("region", { name: "Confirm relaunch of acme/widgets#22" });
    expect(within(confirmRegion).getByRole("button", { name: "Confirm relaunch acme/widgets#22" })).toBeInTheDocument();
    expect(api.newIssue).not.toHaveBeenCalled();

    // If the board confirms the issue closed while confirmation is open, Confirm relaunch disappears immediately.
    const closedN2 = {
      ...covered,
      disposition: "closed" as const,
      reason: "closed" as const,
      why: "Closed on GitHub.",
      github: { ...covered.github, state: "closed" as const, closedAt: "2026-12-01T10:35:00Z" },
    };
    await push(boardState(state({ newIssues: [fresh, closedN2] })));
    expect(within(drawer()).queryByRole("button", { name: /^Confirm relaunch/ })).toBeNull();
    expect(within(drawer()).getByText(/Relaunch stopped: acme\/widgets#22 was confirmed closed on GitHub\./)).toBeInTheDocument();
    expect(api.newIssue).not.toHaveBeenCalled();

    // Restoring open state allows confirming relaunch through the report endpoint (carrying report ID + node).
    await push(boardState(state()));
    await user.click(within(drawer()).getByRole("button", { name: "Close" }));
    await user.click(within(drawer()).getByRole("button", { name: "Relaunch acme/widgets#22" }));
    await user.click(within(drawer()).getByRole("button", { name: "Confirm relaunch acme/widgets#22" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n2", "launch", { target: "acme/widgets#22", nodeId: null, relaunch: true });

    await user.click(within(drawer()).getByRole("button", { name: /Follow work for widgets#22/ }));
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Ticket 12");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("button", { name: "open n2" })).toHaveFocus();
  });

  it("invalidates a prepared Relaunch and disables actions when the report disappears from Triage", async () => {
    const { user, api, push } = await mountWithComposer(state(), openers);
    await user.click(screen.getByRole("button", { name: "open n2" }));
    await user.click(within(drawer()).getByRole("button", { name: "Relaunch acme/widgets#22" }));
    expect(within(drawer()).getByRole("button", { name: "Confirm relaunch acme/widgets#22" })).toBeInTheDocument();

    // Report leaves the board (e.g. another session launched it); inspector keeps last snapshot as gone.
    await push(boardState(state({ newIssues: [fresh] })));
    expect(within(drawer()).queryByRole("button", { name: /^Confirm relaunch/ })).toBeNull();
    expect(within(drawer()).getByText(/Relaunch stopped: acme\/widgets#22 is no longer in Triage\./)).toBeInTheDocument();
    const relaunch = within(drawer()).getByRole("button", { name: "Relaunch acme/widgets#22" });
    expect(relaunch).toHaveAttribute("aria-disabled", "true");
    await user.click(relaunch);
    expect(within(drawer()).queryByRole("button", { name: /^Confirm relaunch/ })).toBeNull();
    expect(api.newIssue).not.toHaveBeenCalled();
  });

  it("withholds Relaunch when an ended-coverage or unverified issue lacks a current open GitHub check", async () => {
    const stale = {
      ...covered,
      id: "n2s",
      github: { ...covered.github, stale: { since: "2026-12-01T10:25:00Z", last: "2026-12-01T10:28:00Z", reason: "failed" as const } },
    };
    const unknown = { ...covered, id: "n2u", github: newIssue("x").github };
    const { user } = await mountWithComposer(state({ newIssues: [stale, unknown] }), [
      [{ kind: "new", key: "n2s" }, "open stale"],
      [{ kind: "new", key: "n2u" }, "open unknown"],
    ]);
    await user.click(screen.getByRole("button", { name: "open stale" }));
    expect(within(drawer()).queryByRole("button", { name: /^Relaunch/ })).toBeNull();
    expect(within(drawer()).queryByRole("button", { name: /^Launch/ })).toBeNull();
    expect(within(drawer()).getByText("Relaunch requires a current open check on GitHub.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "open unknown" }));
    expect(within(drawer()).queryByRole("button", { name: /^Relaunch/ })).toBeNull();
    expect(within(drawer()).getByText("Relaunch requires a current open check on GitHub.")).toBeInTheDocument();
  });

  it("offers the card on work it asks about, View PR on closed-with-PR, and never Launch on routed or closed issues", async () => {
    const routed = newIssue("n5", "acme/widgets", 23, {
      title: "Port sync",
      disposition: "routed",
      reason: "card",
      why: "Card b7 in Needs you asks about it.",
      route: { kind: "card", label: "widgets#23", url: null, thread: "th-12", link: null, id: "b7" },
    });
    const closedNoPr = newIssue("n6", "acme/widgets", 24, {
      title: "Old export bug",
      disposition: "closed",
      reason: "closed",
      why: "Closed on GitHub.",
      github: { ...newIssue("x").github, state: "closed", checkedAt: "2026-12-01T10:00:00Z", closedAt: "2026-12-01T09:00:00Z" },
    });
    const closedWithPr = newIssue("n7", "acme/widgets", 25, {
      title: "Fixed export bug",
      disposition: "closed",
      reason: "closed",
      why: "Closed on GitHub.",
      github: { ...newIssue("x").github, state: "closed", checkedAt: "2026-12-01T10:00:00Z" },
      coveredBy: [
        {
          kind: "merged",
          ticket: "widgets#25",
          ticketThread: "",
          worker: "widgets#25 PR 1/1",
          thread: "w-25",
          link: null,
          status: "done",
          pr: { url: "https://github.com/acme/widgets/pull/1090", number: 1090, state: "merged" },
        },
      ],
    });
    const { user } = await mountWithComposer(state({ newIssues: [covered, routed, closedNoPr, closedWithPr] }), [
      [{ kind: "new", key: "n5" }, "open n5"],
      [{ kind: "new", key: "n6" }, "open n6"],
      [{ kind: "new", key: "n7" }, "open n7"],
    ]);
    const acts = () => [...within(drawer()).getByRole("group", { name: "Actions" }).children].map((el) => el.textContent);

    await user.click(screen.getByRole("button", { name: "open n5" }));
    expect(within(drawer()).getByText("needs you")).toBeInTheDocument();
    expect(within(drawer()).getByRole("region", { name: "Where its work is" })).toHaveTextContent("Card b7 in Needs you asks about it.");
    expect(acts()).toEqual(["Answer", "Dismiss", "Issue", "Filing thread"]);
    await user.click(within(drawer()).getByRole("button", { name: "Answer the card about widgets#23 in Needs you, card b7" }));
    expect(screen.queryByRole("dialog")).toBeNull();

    await user.click(screen.getByRole("button", { name: "open n6" }));
    expect(within(drawer()).getByText("closed")).toBeInTheDocument();
    expect(within(drawer()).getByRole("region", { name: "Closed" })).toHaveTextContent("Closed on GitHub.");
    expect(acts()).toEqual(["Dismiss", "Issue", "Filing thread"]);

    await user.click(screen.getByRole("button", { name: "open n7" }));
    expect(within(drawer()).getByText("closed")).toBeInTheDocument();
    expect(acts()).toEqual(["View PR #1090", "Dismiss", "Issue", "Filing thread"]);
  });

  it("restores a dismissed issue and offers no launch", async () => {
    const { user, api } = await mount(state(), { openers });
    await user.click(screen.getByRole("button", { name: "open n4" }));
    const d = drawer();
    expect(within(d).getByText("dismissed")).toBeInTheDocument();
    expect(within(d).queryByRole("button", { name: /^Launch/ })).toBeNull();
    expect(within(d).getByRole("region", { name: "Filed" })).toHaveTextContent("Dismissed · 10m");
    await user.click(within(d).getByRole("button", { name: "Restore ledger#3" }));
    await settle();
    expect(api.newIssue).toHaveBeenCalledWith("n4", "restore");
  });

  it("shows a failed action in the error strip", async () => {
    const { user, api } = await mount(state(), { openers });
    vi.mocked(api.newIssue).mockResolvedValueOnce({ ok: false, error: "no free slot" });
    await user.click(screen.getByRole("button", { name: "open n1" }));
    await user.click(within(drawer()).getByRole("button", { name: "Launch a ticket for widgets#21" }));
    await settle();
    expect(within(drawer()).getByRole("alert")).toHaveTextContent(/^Launch a ticket for widgets#21: no free slot/);
  });

  it("keeps the last details when the issue leaves Triage, and says so when it is already gone", async () => {
    const { user, emit } = await mount(state(), { openers });
    await user.click(screen.getByRole("button", { name: "open n9" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(announced()).toContain("This issue is no longer in Triage.");
    await user.click(screen.getByRole("button", { name: "open n2" }));
    await emit(boardState({ ...state({ newIssues: [] }), rev: 2 }));
    const d = drawer();
    expect(within(d).getByText("This issue is no longer in Triage. Its last known state is below.")).toBeInTheDocument();
    expect(within(d).getByRole("button", { name: "Dismiss widgets#22" })).toHaveAttribute("aria-disabled", "true");
  });

  it("shows triage severity, launch capacity and clickable overlapping active tickets", async () => {
    const severe = newIssue("n10", "acme/widgets", 49, {
      title: "Sync deletes pending invoices after disconnect",
      github: { ...newIssue("x").github, state: "open", checkedAt: "2026-12-01T10:29:00Z" },
    });
    const active = ticket(12, { status: "running", repo: "acme/widgets", title: "Split the sync engine write path" });
    const { user } = await mount(
      {
        tree: [active as JsonValue],
        newIssues: [severe],
        capacity: {
          slotsUsed: 2,
          slotsCap: 8,
          slotsFree: 6,
          activeWorkUsed: 1,
          activeWorkCap: 8,
          activeWorkFree: 7,
          activeRunningWorkers: 1,
          waitingPersonOpenTickets: 0,
          waitingPersonLaunchOffers: 0,
        },
      },
      { openers: [[{ kind: "new", key: "n10" }, "open severe"]] },
    );
    await user.click(screen.getByRole("button", { name: "open severe" }));
    const d = drawer();
    expect(within(d).getByRole("region", { name: "Why it waits" })).toHaveTextContent('Looks broken: the title says "deletes"');
    expect(within(d).getByText("Room for 6 more tickets")).toBeInTheDocument();
    const overlap = within(d).getByRole("region", { name: /Possible overlap in widgets/ });
    await user.click(within(overlap).getByRole("button", { name: /Inspect related running ticket widgets#12/ }));
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Split the sync engine write path");
  });

  it("folds extra workers on a large crew and unfolds them on demand", async () => {
    const nine = Array.from({ length: 9 }, (_, idx) =>
      worker(`w-${idx + 1}`, { status: "running", label: `widgets#12 PR ${idx + 1}/9 part ${idx + 1}` }),
    );
    const { user } = await mount({ tree: [ticket(12, { status: "running", workers: nine })] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open crew"]] });
    await user.click(screen.getByRole("button", { name: "open crew" }));
    const workers = within(drawer()).getByRole("region", { name: "Workers 9" });
    expect(workers.querySelectorAll(".insp-w")).toHaveLength(5);
    const more = within(workers).getByRole("button", { name: "Show 4 more workers" });
    await user.click(more);
    expect(workers.querySelectorAll(".insp-w")).toHaveLength(9);
  });

  it("shows live blocker stage and flow slot standing when inspecting a blocked issue", async () => {
    const blocker = ticket(12, {
      status: "running",
      title: "Split the sync engine",
      pr: pr(150, { readiness: { isDraft: false, checks: "pending", reviewDecision: null, mergeStateStatus: "UNKNOWN" } }),
    });
    const flow = flowView({
      enabled: true,
      free: 0, active: 4,
      maxTickets: 4,
      graph: {
        nodes: [
          node(12, "run-1", { title: "Split the sync engine", unlocks: ["acme/widgets#99"] }),
          node(99, "run-1", { ticket: null, title: "Migrate checkpoints", blockedBy: ["acme/widgets#12"], flowList: "blocked", tracked: true }),
        ],
        edges: [],
        warnings: [],
      },
    });
    const { user } = await mount({ flow: true, tree: [blocker] }, { flow, openers: [[{ kind: "issue", key: "acme/widgets#99" }, "open blocked"]] });
    await user.click(screen.getByRole("button", { name: "open blocked" }));
    const flowReg = within(drawer()).getByRole("region", { name: "Flow" });
    expect(flowReg).toHaveTextContent("Split the sync engine");
    expect(flowReg).toHaveTextContent("Review");
    expect(flowReg).toHaveTextContent("#150 CI");
    expect(flowReg).toHaveTextContent("Flow limit full: 4 of 4 in use");
  });

  it("navigates stage ribbon tabs by keyboard and shows stage history and duration", async () => {
    const t = ticket(12, {
      status: "running",
      workers: [worker("w-1", { label: "widgets#12 PR 1/2", pr: pr(150, { readiness: { isDraft: false, checks: "pending", reviewDecision: null, mergeStateStatus: "BLOCKED" } }) })],
    });
    const feed = [
      { handle: "f3", ticket: "th-12", label: "widgets#12 PR 1/2", head: "Waiting for CI on #150", kind: "note", activity: "waiting_for_ci", iso: "2026-12-01T10:15:00Z", at: "10:15" },
      { handle: "f2", ticket: "th-12", label: "widgets#12 PR 1/2", head: "Implemented writer split", kind: "note", activity: "implementation", iso: "2026-12-01T09:30:00Z", at: "09:30" },
      { handle: "f1", ticket: "th-12", label: "widgets#12", head: "**PR 1 worker launched**", kind: "note", activity: null, iso: "2026-12-01T09:00:00Z", at: "09:00" },
    ];
    const { user } = await mount({ tree: [t], feed: feed as JsonValue[] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    const d = drawer();
    const list = within(d).getByRole("tablist", { name: "Ticket stages" });
    const revTab = within(list).getByRole("tab", { name: /Review/ });
    const buildTab = within(list).getByRole("tab", { name: /Build/ });
    expect(revTab).toHaveAttribute("aria-selected", "true");
    revTab.focus();
    await user.keyboard("{ArrowLeft}");
    expect(buildTab).toHaveFocus();
    expect(buildTab).toHaveAttribute("aria-selected", "true");
    const panel = within(d).getByRole("tabpanel");
    expect(panel).toHaveTextContent("took 1h 15m");
    expect(revTab).toHaveAccessibleName("Review, in progress, 15m so far");
    expect(buildTab).toHaveAccessibleName("Build, passed, took 1h 15m");
    expect(panel).toHaveTextContent("Implemented writer split");
    await user.keyboard("{ArrowRight}");
    expect(revTab).toHaveFocus();
    expect(within(d).getByRole("tabpanel")).toHaveTextContent("Happening now");
  });

  it("shows PR part tag only when opened from a specific worker, and links every open PR in the header", async () => {
    const t = ticket(12, {
      status: "running",
      workers: [
        worker("w-1", { label: "widgets#12 PR 1/2", pr: pr(150) }),
        worker("w-2", { label: "widgets#12 PR 2/2", pr: pr(153) }),
      ],
    });
    const { user } = await mount(
      { tree: [t] },
      {
        openers: [
          [{ kind: "ticket", key: "th-12", worker: null }, "open ticket"],
          [{ kind: "ticket", key: "th-12", worker: "w-2" }, "open worker 2"],
        ],
      },
    );
    await user.click(screen.getByRole("button", { name: "open ticket" }));
    let d = drawer();
    expect(within(d.querySelector<HTMLElement>(".insp-head")!).queryByText("PR 2/2")).toBeNull();
    expect(within(d).getByRole("link", { name: "Open PR #150 for widgets#12 on GitHub" })).toBeInTheDocument();
    expect(within(d).getByRole("link", { name: "Open PR #153 for widgets#12 on GitHub" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "open worker 2" }));
    d = drawer();
    expect(within(d.querySelector<HTMLElement>(".insp-head")!).getByText("PR 2/2")).toBeInTheDocument();
  });

  it("marks a cleared condition with a green tick in place and holds it while pointer is inside", async () => {
    const mkTicket = (ci: "pending" | "passing") =>
      ticket(12, {
        status: "running",
        workers: [
          worker("w-1", { label: "widgets#12 PR 1/2", pr: pr(150, { readiness: { isDraft: false, checks: ci, reviewDecision: null, mergeStateStatus: "BLOCKED" } }) }),
          worker("w-2", { label: "widgets#12 PR 2/2", pr: pr(153, { readiness: { isDraft: true, checks: null, reviewDecision: null, mergeStateStatus: "DRAFT" } }) }),
        ],
      });
    const { user, emit } = await mount({ tree: [mkTicket("pending")] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    const deck = drawer().querySelector<HTMLElement>(".insp-then-deck")!;
    expect(deck).toHaveTextContent("#150 still in CI");
    expect(deck).toHaveTextContent("#153 is still a draft");
    fireEvent.pointerEnter(deck);
    await emit(boardState({ rev: 2, tree: [mkTicket("passing")] }));
    const cleared = deck.querySelector<HTMLElement>('[data-cond-state="cleared"]');
    expect(cleared).not.toBeNull();
    expect(cleared).toHaveAttribute("data-tone", "done");
    expect(cleared).toHaveTextContent("#150 CI passed");
    expect(deck).toHaveAttribute("data-held", "");
    fireEvent.pointerLeave(deck);
    await vi.waitFor(() => expect(deck.querySelector('[data-cond-state="cleared"]')).toBeNull(), { timeout: 2000 });
  });

  it.each([
    ["the checks fail", { readiness: { isDraft: false, checks: "failing", reviewDecision: null, mergeStateStatus: "BLOCKED" } }, "#150 needs its checks fixed"],
    ["the pull request closes", { state: "closed", readiness: { isDraft: false, checks: "pending", reviewDecision: null, mergeStateStatus: "BLOCKED" } }, null],
    ["GitHub stops answering", { readiness: null }, null],
  ])("never ticks a condition off when %s", async (_, next, text) => {
    const mk = (over: Record<string, unknown>) =>
      ticket(12, { status: "running", workers: [worker("w-1", { label: "widgets#12 PR 1/1", pr: pr(150, over) })] });
    const pending = { readiness: { isDraft: false, checks: "pending", reviewDecision: null, mergeStateStatus: "BLOCKED" } };
    const { user, emit } = await mount({ tree: [mk(pending)] }, { openers: [[{ kind: "ticket", key: "th-12", worker: null }, "open"]] });
    await user.click(screen.getByRole("button", { name: "open" }));
    expect(drawer().querySelector(".insp-then-deck")).toHaveTextContent("#150 still in CI");
    await emit(boardState({ rev: 2, tree: [mk(next)] }));
    const deck = drawer().querySelector(".insp-then-deck");
    expect(deck?.querySelector('[data-cond-state="cleared"]') ?? null).toBeNull();
    expect(deck?.textContent ?? "").not.toContain("CI passed");
    expect(deck?.textContent ?? "").not.toContain("still in CI");
    if (text) expect(deck).toHaveTextContent(text);
  });

  it("shows Finished heading with Settle beside Ready for you to settle, and keeps failing CI on the worker and in the conditions beside an unrelated blocker card", async () => {
    const doneTicket = ticket(201, {
      done: true,
      status: "done",
      workers: [],
      pr: pr(305, { state: "merged", verdict: "merged" }),
    });
    const failing = pr(410, {
      url: "https://github.com/acme/widgets/pull/410",
      verdict: "checksFailing",
      readiness: { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "failing" },
    });
    const failTicket = ticket(400, {
      status: "idle",
      pr: failing,
      workers: [worker("w-400", { status: "failed", label: "widgets#400 PR 1/1", pr: failing })],
    });
    const failCard = card({ id: "c-fail", kind: "blocker", ticket: "th-400", label: "widgets#400", text: "The bulk write was refused. Retry, or drop the ticket?" });
    const feed = [
      { handle: "f-done", ticket: "th-201", label: "widgets#201", head: "Merged #305 at 80487d8", kind: "note", activity: null, iso: "2026-12-01T10:15:00Z", at: "10:15" },
    ];
    const { user } = await mount(
      { tree: [doneTicket, failTicket], cards: [failCard], feed: feed as JsonValue[] },
      {
        openers: [
          [{ kind: "ticket", key: "th-201", worker: null }, "open done"],
          [{ kind: "ticket", key: "th-400", worker: null }, "open fail"],
        ],
      },
    );
    await user.click(screen.getByRole("button", { name: "open done" }));
    let d = drawer();
    expect(d.querySelector(".insp-now-k")).toHaveTextContent("Finished");
    expect(d.querySelector(".insp-then-deck")).toHaveTextContent("Ready for you to settle");
    expect(within(d.querySelector<HTMLElement>(".insp-then-deck")!).getByRole("button", { name: "Settle widgets#201" })).toBeInTheDocument();
    expect(d.querySelector(".insp-head .insp-acts")?.textContent).not.toContain("Settle");
    expect(d.querySelector(".insp-now-body")?.textContent).not.toContain("#305 merged");
    await user.click(within(d).getByRole("tab", { name: /^Build/ }));
    expect(within(d).getByRole("button", { name: "Settle widgets#201" })).toBeInTheDocument();
    await user.keyboard("{Escape}");

    await user.click(screen.getByRole("button", { name: "open fail" }));
    d = drawer();
    const wRow = d.querySelector<HTMLElement>(".insp-w")!;
    expect(wRow).toHaveTextContent("#410 CI failing");
    expect(d.querySelector(".insp-then-deck")).toHaveTextContent("#410 needs its checks fixed");
  });

  it("keeps the header status slot and right-aligned action group stable when a card resolves, and names a long handoff region", async () => {
    const t = ticket(12, {
      status: "running",
      last: { handle: "m-ho", kind: "handoff", head: "The start of a long handoff...", iso: "2026-12-01T10:15:00Z", at: "10:15" },
    });
    const c = card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge #81?" });
    const { user, emit, api } = await mount({ tree: [t], cards: [c] }, { openers: [[{ kind: "card", key: "c1" }, "open card"]] });
    vi.mocked(api.message).mockResolvedValue({ body: "The start of a long handoff, and the rest of it." });
    await user.click(screen.getByRole("button", { name: "open card" }));
    await settle();
    const d = drawer();
    expect(within(d).getByRole("region", { name: "Handoff" })).toHaveTextContent("and the rest of it.");
    const bar = d.querySelector<HTMLElement>(".insp-head-bar")!;
    const statusSlot = bar.querySelector<HTMLElement>(".insp-head-status")!;
    const actsGroup = bar.querySelector<HTMLElement>(".insp-head-acts")!;
    expect(statusSlot).toHaveTextContent("needs you");
    expect(bar.lastElementChild).toBe(actsGroup);
    await emit(boardState({ rev: 2, tree: [t], cards: [] }));
    expect(bar.querySelector<HTMLElement>(".insp-head-status")).toBe(statusSlot);
    expect(statusSlot).toHaveTextContent("running");
    expect(bar.lastElementChild).toBe(actsGroup);
  });

  const openAt = async (over: Partial<BoardState>, target: InspectTarget, opts: Record<string, unknown> = {}) => {
    const m = await mount(over, { ...opts, openers: [[target, "open it"]] });
    await m.user.click(screen.getByRole("button", { name: "open it" }));
    return m;
  };
  const onTicket: InspectTarget = { kind: "ticket", key: "th-12", worker: null };

  it("stays open while a ticket's first worker joins and its last one leaves", async () => {
    const mk = (workers: ReturnType<typeof worker>[]) => ticket(12, { status: "running", workers });
    const { emit } = await openAt({ tree: [mk([])] }, onTicket);
    await emit(boardState({ rev: 2, tree: [mk([worker("w-1", { label: "widgets#12 PR 1/1" })])] }));
    expect(within(drawer()).getByRole("region", { name: "Workers 1" })).toBeInTheDocument();
    await emit(boardState({ rev: 3, tree: [mk([])] }));
    expect(within(drawer()).queryByRole("region", { name: /^Workers/ })).toBeNull();
    expect(within(drawer()).getByRole("tablist", { name: "Ticket stages" })).toBeInTheDocument();
  });

  it("says a ticket is quiet and since when, instead of showing a bare age", async () => {
    await openAt({ tree: [ticket(12, { status: "idle", workers: [], pr: null, upAt: "2026-12-01T10:22:00Z" })] }, onTicket);
    expect(within(drawer()).getByRole("tabpanel")).toHaveTextContent("No report yet. Last active 8m ago.");
  });

  it("shows one paused pill on a paused ticket", async () => {
    await openAt({ tree: [ticket(12, { status: "idle", paused: true, workers: [], pr: null })] }, onTicket);
    expect(drawer().querySelectorAll('.insp-head-status .mark[data-mark="pause"]')).toHaveLength(1);
  });

  it("keeps folded settings and earlier reports out of the tab order", async () => {
    const flow = flowView({ enabled: true, graph: { nodes: [node(12, "run-1", { optIn: { on: true, inFlow: true } })], edges: [], warnings: [] } });
    const feed = ["10:20", "10:10"].map((at, k) => ({ handle: `f${k}`, ticket: "th-12", label: "widgets#12", head: `Report ${k}`, kind: "note", activity: "implementation", iso: `2026-12-01T${at}:00Z`, at }));
    const { user } = await openAt({ flow: true, tree: [ticket(12, { status: "running", workers: [], pr: null })], feed: feed as JsonValue[] }, onTicket, { flow });
    const folds = () => [...drawer().querySelectorAll<HTMLElement>(".insp-fold")].map((f) => f.hasAttribute("inert"));
    expect(folds()).toEqual([true, true]);
    await user.click(within(drawer()).getByRole("button", { name: "Edit flow, links, track and priority" }));
    await user.click(within(drawer()).getByRole("button", { name: /^\+1 earlier in Build/ }));
    expect(folds()).toEqual([false, false]);
  });

  it("closes the settings when another issue opens in the drawer", async () => {
    const flow = flowView({
      enabled: true,
      graph: { nodes: [node(12, "run-1", { ticket: null, title: "First", parent: "acme/widgets#13", tracked: true }), node(13, "run-1", { ticket: null, title: "Second", subIssues: ["acme/widgets#12"], tracked: true })], edges: [], warnings: [] },
    });
    const { user } = await openAt({ flow: true }, { kind: "issue", key: "acme/widgets#12" }, { flow });
    const edit = () => within(drawer()).getByRole("button", { name: "Edit flow, links, track and priority" });
    await user.click(edit());
    expect(edit()).toHaveAttribute("aria-expanded", "true");
    await user.click(within(drawer()).getByRole("button", { name: /^Inspect widgets#13/ }));
    expect(within(drawer()).getByRole("heading", { level: 2 })).toHaveTextContent("Second");
    expect(edit()).toHaveAttribute("aria-expanded", "false");
  });

  it("keeps a closed blocker and the link to more blockers beside the open one's card", async () => {
    const flow = flowView({
      enabled: true,
      graph: {
        nodes: [
          node(99, "run-1", { ticket: null, title: "Migrate", blockedBy: ["acme/widgets#12", "acme/widgets#13"], moreBlockers: true, flowList: "blocked", tracked: true }),
          node(12, "run-1", { ticket: null, title: "Open one" }),
          node(13, "run-1", { ticket: null, title: "Closed one", state: "closed" }),
        ],
        edges: [],
        warnings: [],
      },
    });
    await openAt({ flow: true }, { kind: "issue", key: "acme/widgets#99" }, { flow });
    const d = drawer();
    expect(within(d).getByRole("list", { name: "Blocking issues" })).toHaveTextContent("widgets#12");
    expect(within(d).getByRole("region", { name: "Flow" })).toHaveTextContent("At least 1 open blocker must finish first.");
    const row = d.querySelector<HTMLElement>('.insp-dep[data-dep="blockedBy"]')!;
    expect(row).toHaveTextContent("widgets#13");
    expect(row).not.toHaveTextContent("widgets#12");
    expect(row).toHaveTextContent("and more on GitHub");
  });

  it("says why a track groups an issue and that nothing is linked", async () => {
    const flow = flowView({ enabled: true, graph: { nodes: [node(12, "run-1", { ticket: null, track: "sync", trackBy: "milestone", tracked: true })], edges: [], warnings: [] } });
    await openAt({ flow: true }, { kind: "issue", key: "acme/widgets#12" }, { flow });
    expect(drawer().querySelector(".insp-settings-sum")).toHaveTextContent("Track: sync, grouped by its milestone · No dependencies");
  });

  it("dates a failed check and a report closed moments ago", async () => {
    const base = newIssue("n20", "acme/widgets", 20);
    const failed = { ...base, github: { ...base.github, state: "open" as const, checkedAt: "2026-12-01T09:30:00Z", stale: { reason: "failed" as const, since: "2026-12-01T10:10:00Z", last: "" } } };
    const { emit } = await openAt({ newIssues: [failed] }, { kind: "new", key: "n20" });
    const check = () => drawer().querySelector(".insp-rv-check");
    expect(check()).toHaveTextContent("Last GitHub check failed (failed) · last known open · stale since 20m · checked 1h");
    const closed = { ...base, disposition: "closed" as const, github: { ...base.github, state: "closed" as const, checkedAt: null, stale: null, closedAt: "2026-12-01T10:29:50Z" } };
    await emit(boardState({ rev: 2, newIssues: [closed] }));
    expect(check()).toHaveTextContent("Closed on GitHub · closed now");
  });
});
