import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { BoardContext } from "../api/generated/BoardContext";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { PaneNavContext } from "../layout/nav";
import { boardState, card, flowView, newIssue } from "../test/fixtures";
import { blocked, issue } from "../test/flow";
import { minsAgo, mountPane, NOW, pr, ticket, worker } from "../test/tickets";
import { CTX_KEY, type CtxStorage } from "./contexts";
import { FilterBar } from "./FilterBar";
import { FilterProvider } from "./FilterProvider";
import { useNeedsYouCount } from "./useNeedsYouCount";

function memory(init: Record<string, string> = {}): CtxStorage & { data: Map<string, string> } {
  const data = new Map(Object.entries(init));
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
}

const ctx = (id: string, name: string, spec: BoardContext["spec"] = {}): BoardContext => ({ id, name, spec, createdAt: "", updatedAt: "" });

function Count() {
  return <p data-testid="count">{useNeedsYouCount()}</p>;
}

function state(over: Partial<BoardState> = {}) {
  return boardState({
    tree: [ticket(12, { workers: [worker("w-12", { status: "running", pr: pr(605) })] }), ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30" })],
    cards: [card({ id: "c1", ticket: "th-12", kind: "gate" }), card({ id: "c2", ticket: "th-30", kind: "blocker", repo: "acme/gizmo", label: "gizmo#30", text: "Tests fail" })],
    ...over,
  });
}

async function mount(over: Partial<BoardState> = {}, storage = memory(), flow?: FlowView) {
  const reveal = vi.fn();
  const m = await mountPane(
    <PaneNavContext.Provider value={reveal}>
      <FilterProvider storage={storage}>
        <FilterBar />
        <Count />
        <input aria-label="Elsewhere" />
      </FilterProvider>
    </PaneNavContext.Provider>,
    state(over),
    { flow },
  );
  return { ...m, reveal, storage };
}

const search = () => screen.getByRole("searchbox", { name: "Search the board" });
const count = () => screen.getByTestId("count").textContent;
const settle = () => act(async () => void (await vi.advanceTimersByTimeAsync(200)));

describe("FilterBar", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("shows the search box the old board had", async () => {
    await mount();
    expect(search()).toHaveAttribute("placeholder", "Search tickets, cards and activity (/)");
    expect(screen.getByRole("search", { name: "Filter the board" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Context: All$/ })).toBeInTheDocument();
  });

  it("picks a facet value and clears it", async () => {
    const { user } = await mount();
    await user.click(screen.getByRole("button", { name: "Card kind filter" }));
    const pop = screen.getByRole("group", { name: "Card kind filter" });
    await user.click(within(pop).getByRole("checkbox", { name: "blocker" }));
    const btn = screen.getByRole("button", { name: "Card kind filter, 1 selected" });
    expect(btn).toHaveTextContent("Card kind: blocker");
    expect(btn).toHaveAttribute("data-on");
    expect(count()).toBe("1");
    await user.click(within(pop).getByRole("button", { name: "Clear" }));
    expect(count()).toBe("2");
  });

  it("toggles the first value left with Enter in the find box and closes on Escape", async () => {
    const { user } = await mount();
    const btn = screen.getByRole("button", { name: "Status filter" });
    await user.click(btn);
    const find = screen.getByRole("textbox", { name: "Find a status" });
    expect(find).toHaveFocus();
    await user.type(find, "blocked:");
    const pop = screen.getByRole("group", { name: "Status filter" });
    expect(within(pop).getAllByRole("checkbox").map((c) => c.closest("label")?.textContent)).toEqual(["blocked: external"]);
    await user.type(find, "{Enter}");
    expect(screen.getByRole("button", { name: "Status filter, 1 selected" })).toHaveTextContent("Status: blocked: external");
    await user.clear(find);
    await user.type(find, "zz");
    expect(within(pop).getByText("No match")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(pop).not.toBeVisible();
    await act(async () => void (await vi.advanceTimersByTimeAsync(20)));
    expect(screen.getByRole("button", { name: "Status filter, 1 selected" })).toHaveFocus();
  });

  it("clears every filter with Clear filters", async () => {
    const { user } = await mount();
    expect(screen.queryByRole("button", { name: /^Clear filters/ })).toBeNull();
    await user.type(search(), "gizmo");
    await settle();
    expect(count()).toBe("1");
    expect(screen.getByRole("button", { name: /^Clear filters/ })).toHaveAccessibleName("Clear filters: Search on");
    await user.click(screen.getByRole("button", { name: "Card kind filter" }));
    await user.click(within(screen.getByRole("group", { name: "Card kind filter" })).getByRole("checkbox", { name: "blocker" }));
    const clear = screen.getByRole("button", { name: /^Clear filters/ });
    expect(clear).toHaveAccessibleName("Clear filters: Card kind and Search on");
    expect(clear).toHaveTextContent("Clear filters 2");
    await user.click(clear);
    expect(count()).toBe("2");
    expect(search()).toHaveValue("");
    expect(search()).toHaveFocus();
  });

  it("debounces the search by 150 ms", async () => {
    const { user } = await mount();
    await user.type(search(), "gizmo");
    expect(count()).toBe("2");
    await act(async () => void (await vi.advanceTimersByTimeAsync(149)));
    expect(count()).toBe("2");
    await act(async () => void (await vi.advanceTimersByTimeAsync(1)));
    expect(count()).toBe("1");
  });

  it("focuses the search with / only when single-key shortcuts may act", async () => {
    const { user } = await mount();
    await user.keyboard("/");
    expect(search()).toHaveFocus();
    expect(search()).toHaveValue("");
    const other = screen.getByRole("textbox", { name: "Elsewhere" });
    await user.click(other);
    await user.keyboard("/");
    expect(other).toHaveFocus();
    expect(other).toHaveValue("/");
  });

  it("clears the search with Escape in the field and with a global Escape", async () => {
    const { user } = await mount();
    await user.type(search(), "gizmo");
    await settle();
    await user.keyboard("{Escape}");
    expect(search()).toHaveValue("");
    expect(count()).toBe("2");
    await user.type(search(), "gizmo");
    await settle();
    search().blur();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(search()).toHaveValue("");
    await user.type(search(), "gizmo");
    await settle();
    search().blur();
    const taken = (e: KeyboardEvent) => e.preventDefault();
    document.addEventListener("keydown", taken);
    fireEvent.keyDown(document.body, { key: "Escape" });
    document.removeEventListener("keydown", taken);
    expect(search()).toHaveValue("gizmo");
    await user.type(screen.getByRole("textbox", { name: "Elsewhere" }), "x{Escape}");
    expect(search()).toHaveValue("gizmo");
  });

  it("shows new cards the filter hides and clears the filter to show them", async () => {
    const { user, emit, reveal } = await mount();
    await user.click(screen.getByRole("button", { name: "Card kind filter" }));
    await user.click(screen.getByRole("checkbox", { name: "report" }));
    expect(screen.queryByRole("button", { name: /hidden by the filter/ })).toBeNull();
    const base = state();
    await emit({ ...base, rev: 2, cards: [...base.cards, card({ id: "c3", kind: "blocker", ticket: null, token: "t3" })] });
    const hidden = screen.getByRole("button", { name: "1 new decision hidden by the filter. Clear the filter to show them" });
    expect(hidden).toHaveTextContent("1 hidden");
    expect(hidden).toHaveAttribute("data-urgent");
    await user.click(hidden);
    expect(count()).toBe("3");
    expect(reveal).toHaveBeenCalledWith("needs");
    expect(screen.queryByRole("button", { name: /hidden by the filter/ })).toBeNull();
  });

  it("says when nothing on the board matches and offers GitHub for a reference", async () => {
    const { user } = await mount({ tree: [ticket(12)], cards: [] });
    await user.type(search(), "zzzqqq");
    await settle();
    expect(screen.getByText("Nothing on the board matches “zzzqqq”.")).toBeInTheDocument();
    await user.clear(search());
    await user.type(search(), "#605");
    await settle();
    expect(screen.getByText("Nothing on the board matches acme/widgets#605.")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Open acme/widgets#605 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/605");
    await user.clear(search());
    await user.type(search(), "widgets");
    await settle();
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
  });

  it("finds a pull request from a thread inspan did not launch", async () => {
    const loose = { ...pr(605), thread: "solo", issueRef: "acme/plugin#604", issueTitle: "Board misses the PR" } as unknown as JsonValue;
    const { user } = await mount({ tree: [ticket(12)], cards: [], loosePrs: [loose] });
    await user.type(search(), "misses");
    await settle();
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
  });

  it("finds a standalone pull request by its title and number", async () => {
    const loose = { ...pr(638), source: "standalone", thread: null, issue: null, issueRef: null, title: "ci: split the gate by event" } as unknown as JsonValue;
    const { user } = await mount({ tree: [ticket(12)], cards: [], loosePrs: [loose] });
    await user.type(search(), "split the gate");
    await settle();
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
    await user.clear(search());
    await user.type(search(), "#638");
    await settle();
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
  });

  it("counts a new or dismissed issue as a match", async () => {
    const { user } = await mount({
      tree: [ticket(12)],
      cards: [],
      newIssues: [newIssue("n1", "acme/gizmo", 7, { title: "Quokka export" })],
      dismissedIssues: [newIssue("n2", "acme/gizmo", 8, { title: "Wombat cleanup", dismissed: true })],
    });
    await user.type(search(), "quokka");
    await settle();
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
    await user.clear(search());
    await user.type(search(), "wombat");
    await settle();
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
  });

  it("counts an Activity line or a settled item as a match", async () => {
    const line = { handle: "m1", label: "widgets#12", ticket: "th-12", ticketLabel: "widgets#12", head: "Wallaby rollout noted", kind: "note", iso: minsAgo(5), at: "03:00", repo: "acme/widgets" };
    const asks = [{ id: "a2", question: "How do I deploy the koala build?", answer: "Tag it.", link: null }];
    const { user } = await mount({ tree: [ticket(12)], cards: [], feed: [line] as unknown as JsonValue[], settled: { tickets: [], asks: asks as unknown as JsonValue[] } });
    for (const word of ["wallaby", "koala"]) {
      await user.clear(search());
      await user.type(search(), word);
      await settle();
      expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
    }
  });

  it("says nothing matches the filter when only a facet is set", async () => {
    const { user } = await mount({ tree: [], cards: [card()] });
    await user.click(screen.getByRole("button", { name: "Card kind filter" }));
    await user.click(within(screen.getByRole("group", { name: "Card kind filter" })).getByRole("checkbox", { name: "blocker" }));
    await settle();
    expect(screen.getByText("Nothing on the board matches the filter.")).toBeInTheDocument();
  });

  it("counts an issue in the flow queue as a match", async () => {
    const flow = flowView({ queue: [issue(41, { title: "Platypus import" })], blocked: [blocked(42, { title: "Echidna sync" })], skipped: [issue(43, { title: "Numbat docs" })] });
    const { user } = await mount({ tree: [ticket(12)], cards: [], flow: true }, memory(), flow);
    await settle();
    for (const word of ["platypus", "echidna", "numbat"]) {
      await user.clear(search());
      await user.type(search(), word);
      await settle();
      expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
    }
  });

  describe("contexts", () => {
    const open = async (user: Awaited<ReturnType<typeof mount>>["user"]) => {
      await user.click(screen.getByRole("button", { name: /^Context:/ }));
      return screen.getByRole("group", { name: "Contexts" });
    };

    it("saves the filter as a new context and switches to it", async () => {
      const { user, api, storage } = await mount();
      await user.type(search(), "gizmo");
      await settle();
      expect(screen.getByRole("button", { name: /^Context:/ })).toHaveTextContent("Context: Unsaved filter");
      const pop = await open(user);
      await user.click(within(pop).getByRole("button", { name: "Save filter as a new context" }));
      const name = within(pop).getByRole("textbox", { name: "Name for this filter" });
      expect(name).toHaveFocus();
      await user.type(name, "Gizmo{Enter}");
      expect(api.putContext).toHaveBeenCalledWith(expect.stringMatching(/^c/), { name: "Gizmo", spec: { projects: [], statuses: [], kinds: [], q: "gizmo" } });
      expect(screen.getByRole("button", { name: /^Context:/ })).toHaveTextContent("Context: Gizmo");
      expect(storage.data.get(CTX_KEY)).toMatch(/^c/);
      await settle();
      expect(pop).not.toBeVisible();
      expect(screen.getByRole("button", { name: /^Context:/ })).toHaveFocus();
    });

    it("shows a refused name in the form", async () => {
      const { user, api } = await mount();
      vi.mocked(api.putContext).mockRejectedValueOnce(new ApiError("http", "A context named Gizmo already exists.", 409));
      await user.type(search(), "gizmo");
      await settle();
      const pop = await open(user);
      await user.click(within(pop).getByRole("button", { name: "Save filter as a new context" }));
      await user.type(within(pop).getByRole("textbox", { name: "Name for this filter" }), "Gizmo{Enter}");
      expect(within(pop).getByRole("alert")).toHaveTextContent("A context named Gizmo already exists.");
      await user.clear(within(pop).getByRole("textbox"));
      await user.click(within(pop).getByRole("button", { name: "Save" }));
      expect(within(pop).getByRole("alert")).toHaveTextContent("Name the context first.");
    });

    it("comes back to the remembered context, marks it edited, saves to it and renames it", async () => {
      const { user, api } = await mount({ contexts: [ctx("c-a", "Alpha", { kinds: ["blocker"] }), ctx("c-b", "Beta")] }, memory({ [CTX_KEY]: "c-a" }));
      let name = "Alpha";
      vi.mocked(api.putContext).mockImplementation(async (id, body) => {
        name = body.name ?? name;
        return { context: ctx(id, name, body.spec ?? { kinds: ["blocker"], q: "tests" }), rev: 3 + (body.name ? 1 : 0) };
      });
      const btn = screen.getByRole("button", { name: /^Context:/ });
      expect(btn).toHaveTextContent("Context: Alpha");
      expect(btn).toHaveAttribute("title", "Card kind: blocker");
      expect(count()).toBe("1");
      await user.type(search(), "tests");
      await settle();
      expect(btn).toHaveTextContent("Context: Alpha (edited)");
      let pop = await open(user);
      expect(within(pop).getByRole("button", { name: "Alpha" })).toHaveAttribute("aria-pressed", "true");
      await user.click(within(pop).getByRole("button", { name: "Save filter to Alpha" }));
      await settle();
      expect(api.putContext).toHaveBeenLastCalledWith("c-a", { spec: { projects: [], statuses: [], kinds: ["blocker"], q: "tests" } });
      expect(btn).toHaveTextContent("Context: Alpha");
      pop = await open(user);
      await user.click(within(pop).getByRole("button", { name: "Rename Alpha" }));
      const field = within(pop).getByRole("textbox", { name: "New name for Alpha" });
      expect(field).toHaveValue("Alpha");
      await user.clear(field);
      await user.type(field, "Gamma{Enter}");
      await settle();
      expect(api.putContext).toHaveBeenLastCalledWith("c-a", { name: "Gamma" });
      expect(btn).toHaveTextContent("Context: Gamma");
    });

    it("deletes the active context on a second click and falls back to All", async () => {
      const { user, api } = await mount({ contexts: [ctx("c-a", "Alpha", { kinds: ["blocker"] })] }, memory({ [CTX_KEY]: "c-a" }));
      const pop = await open(user);
      await user.click(within(pop).getByRole("button", { name: "Delete Alpha" }));
      expect(api.deleteContext).not.toHaveBeenCalled();
      await user.click(within(pop).getByRole("button", { name: "Click again to delete Alpha" }));
      expect(api.deleteContext).toHaveBeenCalledWith("c-a");
      expect(screen.getByRole("button", { name: /^Context:/ })).toHaveTextContent("Context: All");
      expect(count()).toBe("2");
    });

    it("switches contexts from the menu and back to All", async () => {
      const { user } = await mount({ contexts: [ctx("c-a", "Alpha", { kinds: ["blocker"] }), ctx("c-b", "Beta", { q: "zzz" })] });
      let pop = await open(user);
      expect(within(pop).getAllByRole("button").slice(0, 3).map((b) => b.textContent)).toEqual(["All", "Alpha", "Beta"]);
      await user.click(within(pop).getByRole("button", { name: "Alpha" }));
      expect(count()).toBe("1");
      pop = await open(user);
      await user.click(within(pop).getByRole("button", { name: "All" }));
      expect(count()).toBe("2");
    });

    it("falls back to All when another browser deletes the context", async () => {
      const { emit } = await mount({ contexts: [ctx("c-a", "Alpha", { kinds: ["blocker"] })] }, memory({ [CTX_KEY]: "c-a" }));
      expect(count()).toBe("1");
      await emit(state({ rev: 2, contexts: [] }));
      expect(count()).toBe("2");
      expect(screen.getByRole("button", { name: /^Context:/ })).toHaveTextContent("Context: All");
      expect(screen.getByText("The active context is gone. Showing All.")).toBeInTheDocument();
    });
  });
});
