import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import type { PaneSummary } from "../layout/registry";
import { boardState, card } from "../test/fixtures";
import { flowWith, mountPane, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { Initiatives, useInitiativesSummary } from "./Initiatives";
import { IssuesInProgress, useIssuesSummary } from "./IssuesInProgress";
import { NeedsYou, useNeedsYouSummary } from "./NeedsYou";
import { PrsInProgress, usePrsSummary } from "./PrsInProgress";

function Summary({ id, use }: { id: string; use: () => PaneSummary }) {
  const s = use();
  return <p data-testid={`sum-${id}`}>{`${s.count ?? "-"}${s.text ? ` ${s.text}` : ""}`}</p>;
}

const PANES = [
  ["needs", NeedsYou, useNeedsYouSummary],
  ["initiatives", Initiatives, useInitiativesSummary],
  ["issues", IssuesInProgress, useIssuesSummary],
  ["prs", PrsInProgress, usePrsSummary],
] as const;

function tree() {
  return [
    ticket(12, { status: "running", workers: [worker("w-12", { status: "running", pr: pr(605) })] }),
    ticket(13, { title: "Style the cards" }),
    ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30", title: "Gizmo crash", pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90" }) }),
  ];
}

function cards() {
  return [card({ id: "c1", ticket: "th-13", kind: "gate" }), card({ id: "c2", ticket: "th-30", kind: "blocker", repo: "acme/gizmo", label: "gizmo#30", text: "Tests fail" })];
}

async function mount(over: Partial<BoardState> = {}, flow?: FlowView) {
  const m = await mountPane(
    <FilterProvider storage={null}>
      <FilterBar />
      {PANES.map(([id, Body, use]) => (
        <section key={id} data-pane={id}>
          <Summary id={id} use={use} />
          <Body />
        </section>
      ))}
    </FilterProvider>,
    boardState({ tree: tree(), cards: cards(), ...over }),
    { flow },
  );
  const find = async (q: string) => {
    const box = screen.getByRole("searchbox", { name: "Search the board" });
    await m.user.clear(box);
    await m.user.type(box, q);
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
  };
  return { ...m, find };
}

const pane = (id: string) => document.querySelector<HTMLElement>(`[data-pane="${id}"]`)!;
const sum = (id: string) => screen.getByTestId(`sum-${id}`).textContent;

describe("panes under the board filter", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("reads plain totals with no filter", async () => {
    await mount();
    expect(sum("needs")).toBe("2 1 blocker · 1 decision");
    expect(sum("initiatives")).toBe("2 1 blocked · 1 needs you");
    expect(sum("issues")).toBe("3 1 blocked · 1 needs you");
    expect(sum("prs")).toBe("2");
  });

  it("says the search ran in a pane that had nothing to show", async () => {
    const { find } = await mount({ tree: [ticket(13, { title: "Style the cards" })], cards: [] });
    await find("zzzqqq");
    expect(within(pane("prs")).getByText("No pull requests match the filter.")).toBeInTheDocument();
    expect(within(pane("needs")).getByText("No cards match the filter.")).toBeInTheDocument();
    expect(within(pane("needs")).getByText("0 due globally")).toBeInTheDocument();
    expect(within(pane("needs")).getByRole("button", { name: "Clear filter" })).toBeInTheDocument();
  });

  it("points to Merged when only a merged pull request matches, with no active ones", async () => {
    const merged = pr(70, { state: "merged", verdict: "merged", url: "https://github.com/acme/widgets/pull/70" });
    const { find } = await mount({ tree: [ticket(14, { title: "Merged pane port", workers: [worker("w-14", { done: true, pr: merged })] })] });
    await find("#70");
    expect(within(pane("prs")).getByText("No active pull requests match the filter, but a merged one does.")).toBeInTheDocument();
  });

  it("says when only a merged pull request matches the search", async () => {
    const merged = pr(70, { state: "merged", verdict: "merged", url: "https://github.com/acme/widgets/pull/70" });
    const { find } = await mount({ tree: [...tree(), ticket(14, { title: "Merged pane port", workers: [worker("w-14", { done: true, pr: merged })] })] });
    await find("#70");
    expect(within(pane("prs")).getByText("No active pull requests match the filter, but a merged one does.")).toBeInTheDocument();
    expect(within(pane("prs")).queryByText("Recently merged")).toBeNull();
  });

  it.each([
    ["zzzqqq", 0],
    ["widgets#22", 1],
  ])("drops the Needs you show-all control held under the pointer when a search for %s leaves nothing to fold", async (q, n) => {
    const many = Array.from({ length: 6 }, (_, i) => card({ id: `c${i + 1}`, token: `t${i + 1}`, label: `widgets#${21 + i}`, ticket: `th-${21 + i}`, at: `2026-12-01T10:0${i}:00Z` }));
    const { find } = await mount({ cards: many });
    expect(within(pane("needs")).getByRole("button", { name: "Show all 6" })).toBeInTheDocument();
    fireEvent.pointerEnter(pane("needs").querySelector(".nc-list")!);
    await find(q);
    expect(pane("needs").querySelectorAll("article.nc")).toHaveLength(n);
    expect(within(pane("needs")).queryByRole("button", { name: /^Show (all|fewer)/ })).toBeNull();
  });

  it("gives every pane its own no-match text and a visible/total count when a search empties it", async () => {
    const { find } = await mount();
    await find("zzzqqq");
    expect(within(pane("needs")).getByText("No cards match the filter.")).toBeInTheDocument();
    expect(within(pane("initiatives")).getByText("No initiatives match the filter.")).toBeInTheDocument();
    expect(within(pane("issues")).getByText("No open tickets match the filter.")).toBeInTheDocument();
    expect(within(pane("prs")).getByText("No pull requests match the filter.")).toBeInTheDocument();
    expect(sum("needs")).toBe("0/2 None match");
    expect(sum("initiatives")).toBe("0/2 None match");
    expect(sum("issues")).toBe("0/3 None match");
    expect(sum("prs")).toBe("0/2 None active");
    expect(screen.getByText("Nothing on the board matches “zzzqqq”.")).toBeInTheDocument();
  });

  it("marks a card of the same cause that the filter hides", async () => {
    const cause = "acme/widgets main red: pools";
    const held = cards().map((c) => ({ ...c, kind: "blocker", cause }));
    const { find } = await mount({ cards: held, causes: [{ cause, cards: ["c1", "c2"] }] });
    expect(within(pane("needs")).queryByText("hidden by the filter")).toBeNull();
    await find("Tests fail");
    const tile = within(pane("needs")).getByRole("article");
    expect(tile).toHaveAttribute("data-card", "c2");
    expect(within(tile).getByRole("button", { name: "Go to card c1 for widgets#12" }).closest(".nc-cause-card")).toHaveTextContent("hidden by the filter");
  });

  it("narrows each pane to what matches", async () => {
    const { find } = await mount();
    await find("gizmo");
    expect(sum("needs")).toBe("1/2 1 blocker");
    expect(sum("initiatives")).toBe("1/2 1 blocked");
    expect(sum("issues")).toBe("1/3 1 blocked");
    expect(sum("prs")).toBe("1/2");
    expect(within(pane("needs")).getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c2"]);
    expect([...pane("initiatives").querySelectorAll<HTMLElement>("tr[data-init]")].map((r) => r.dataset.init)).toEqual(["repo:acme/gizmo"]);
    expect([...pane("issues").querySelectorAll<HTMLElement>(".ix-row")].map((r) => r.dataset.key)).toEqual(["th-30"]);
    expect([...pane("prs").querySelectorAll<HTMLElement>(".pr-row")].map((r) => r.dataset.key)).toEqual(["pr:https://github.com/acme/gizmo/pull/90"]);
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
  });

  it("finds a pull request by its number", async () => {
    const { find } = await mount();
    await find("605");
    expect([...pane("prs").querySelectorAll<HTMLElement>(".pr-row")].map((r) => r.dataset.key)).toEqual(["pr:https://github.com/acme/widgets/pull/605"]);
    expect([...pane("issues").querySelectorAll<HTMLElement>(".ix-row")].map((r) => r.dataset.key)).toEqual(["th-12"]);
  });

  it("keeps an initiative whose name matches even when none of its tickets do", async () => {
    const flow = flowWith([rollup("run-a", { name: "Pane port" })], [node(12, "run-a"), node(13, "run-a")]);
    const { find } = await mount({ flow: true }, flow);
    await find("pane port");
    expect([...pane("initiatives").querySelectorAll<HTMLElement>("tr[data-init]")].map((r) => r.dataset.init)).toEqual(["run-a"]);
    expect(within(pane("issues")).getByText("No open tickets match the filter.")).toBeInTheDocument();
  });

  it("keeps a child under its epic when the filter hides the epic watcher", async () => {
    const watch = ticket(100, { title: "Epic watcher", isEpicWatcher: true, gate: "epic_run" });
    const kid = ticket(101, { parentIssue: "acme/widgets#100", title: "Child work" });
    const { find } = await mount({ tree: [watch, kid], cards: [] });
    await find("child");
    const groups = [...pane("issues").querySelectorAll<HTMLElement>("[data-group]")].map((g) => g.dataset.group);
    expect(groups).toEqual(["epic:acme/widgets#100"]);
    expect([...pane("issues").querySelectorAll<HTMLElement>(".ix-row")].map((r) => r.dataset.key)).toEqual(["th-101"]);
  });

  it("filters by status and card kind", async () => {
    const { user } = await mount();
    await user.click(screen.getByRole("button", { name: "Card kind filter" }));
    await user.click(screen.getByRole("checkbox", { name: "gate" }));
    expect(sum("needs")).toBe("1/2 Waiting");
    expect(sum("issues")).toBe("3/3 1 needs you");
    await user.click(screen.getByRole("button", { name: "Status filter" }));
    await user.click(screen.getByRole("checkbox", { name: "blocked" }));
    expect(sum("issues")).toBe("1/3");
    expect(sum("needs")).toBe("0/2 None match");
  });

  it("numbers an initiative's asks from the full list when the filter hides one of them", async () => {
    const { user } = await mount({ cards: [card({ id: "c1", ticket: "th-13", kind: "gate" }), card({ id: "c3", ticket: "th-13", kind: "blocker", text: "Tests fail" })] });
    const asks = () => [...pane("initiatives").querySelectorAll(".ini-ask")].map((e) => e.textContent);
    expect(asks()).toEqual(["widgets#13 blocker 1", "widgets#13 decision 2"]);
    await user.click(screen.getByRole("button", { name: "Card kind filter" }));
    await user.click(screen.getByRole("checkbox", { name: "gate" }));
    expect(asks()).toEqual(["widgets#13 decision 2"]);
  });
});
