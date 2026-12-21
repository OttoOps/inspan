import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi, FlowRunPreview, RunStartReply } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { MapPreview } from "../api/generated/MapPreview";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { LayoutClient } from "../api/layouts";
import { FilterProvider } from "../filter/FilterProvider";
import { InspectProvider } from "../panes/inspect";
import { NeedsYou } from "../panes/NeedsYou";
import { fakeApi } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card, flowView } from "../test/fixtures";
import { askOf, mapBrowseUrl, RunProvider } from "./RunDialog";

const SITE = "jira.acme.example/jira";
const BASE = "https://jira.acme.example/jira/browse";
const SHA = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

function mapPreview(over: Partial<MapPreview> = {}): MapPreview {
  return {
    target: { kind: "jiraMap", site: SITE, key: "PROJ-1", url: `${BASE}/PROJ-1` },
    summary: "Checkout rewrite",
    children: 3,
    membership: SHA,
    membershipConfirmed: true,
    verdict: "complete",
    read: { verdict: "complete" },
    search: { verdict: "complete" },
    slots: 2,
    free: 2,
    start: [{ site: SITE, key: "PROJ-2", url: `${BASE}/PROJ-2`, title: "Cart API", status: "start", why: "Starts now" }],
    wait: [{ site: SITE, key: "PROJ-3", url: `${BASE}/PROJ-3`, title: "Checkout UI", status: "waiting", on: ["PROJ-2"], why: "Waits on PROJ-2" }],
    skipped: [{ site: SITE, key: "PROJ-4", url: `${BASE}/PROJ-4`, title: "Done step", status: "skipped", reason: "closed", why: "Done in Jira" }],
    problems: [],
    ...over,
  };
}

async function mountNeeds(cards: PlacedCard[], api: Partial<BoardApi> = {}, flow: FlowView = flowView({ enabled: true, maxTickets: 2, launch: "ask" }), state: Partial<BoardState> = {}) {
  const sources = fakeEventSources();
  const full = fakeApi({ flow: vi.fn(async () => flow), ...api });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api: full, layouts, eventSource: sources.factory, loopback: false });
  store.start();
  const user = userEvent.setup();
  render(
    <BoardStoreProvider store={store}>
      <FilterProvider>
        <InspectProvider>
          <RunProvider>
            <NeedsYou />
          </RunProvider>
        </InspectProvider>
      </FilterProvider>
    </BoardStoreProvider>,
  );
  await act(async () => {
    sources.last().emit("state", boardState({ flow: true, maxTicketsTotal: 6, cards, ...state }));
  });
  await waitFor(() => expect(store.getState().flow.data?.enabled).toBe(true));
  return { user, api: full, store, sources };
}

describe("RunDialog for Jira maps and GitHub epics", () => {
  it("builds RunAsk targets for lanes, GitHub epics, and Jira maps with optional membership, project and card", () => {
    expect(mapBrowseUrl(SITE, "PROJ-1")).toBe(`${BASE}/PROJ-1`);
    expect(mapBrowseUrl("http://jira.local:8080/jira/", "PROJ-1")).toBe("http://jira.local:8080/jira/browse/PROJ-1");
    expect(askOf({ kind: "lane", lane: "core" }, 2)).toEqual({ lane: "core", slots: 2 });
    expect(askOf({ kind: "epic", epic: "acme/widgets#10" }, 2)).toEqual({ epic: "acme/widgets#10", slots: 2 });
    expect(askOf({ kind: "map", site: SITE, key: "PROJ-1" }, 2)).toEqual({ epic: `${BASE}/PROJ-1`, slots: 2 });
    expect(askOf({ kind: "map", site: SITE, key: "PROJ-1" }, 2, { membership: SHA, project: "p-b", card: { id: "c1", at: "2026-12-17T00:00:00Z", token: "tok" } })).toEqual({
      epic: `${BASE}/PROJ-1`,
      slots: 2,
      membership: SHA,
      project: "p-b",
      card: "c1",
      at: "2026-12-17T00:00:00Z",
      token: "tok",
    });
  });

  it("opens a Jira map preview from its card, shows confirmed child count, slots, reasons and Jira links, and starts with its membership, project and card", async () => {
    const preview = mapPreview({
      children: 3,
      skipped: [
        { site: SITE, key: "PROJ-4", url: `${BASE}/PROJ-4`, title: "Done step", status: "skipped", reason: "closed", why: "Done in Jira" },
        { site: SITE, key: "PROJ-9", url: `${BASE}/PROJ-9`, status: "skipped", reason: "unconfirmed", why: "Does not name PROJ-1 as its parent" },
      ],
    });
    const runPreview = vi.fn(async (): Promise<FlowRunPreview> => preview);
    const runStart = vi.fn(async (): Promise<RunStartReply> => ({
      run: { id: "run-7", members: [], jira: [{ site: SITE, key: "PROJ-2" }, { site: SITE, key: "PROJ-3" }] },
      optIn: [],
      preview,
      pick: { picked: [] },
    }));
    const mapCard = card({
      id: "c1",
      at: "2026-12-17T10:00:00Z",
      token: "1.tok",
      label: "PROJ-1",
      text: "start a flow run over the 2 children of PROJ-1 (1 start now, 1 wait, 1 skipped), or split it into serial PRs",
      options: ["start run", "split serially"],
      run: { epic: `${BASE}/PROJ-1`, site: SITE, key: "PROJ-1", membership: SHA, project: "p-widgets-b" },
    });
    const { user } = await mountNeeds([mapCard], { runPreview, runStart });

    await user.click(screen.getByRole("button", { name: /Preview the run over/ }));
    const dlg = await screen.findByRole("dialog", { name: "Launch Jira map PROJ-1" });
    await waitFor(() =>
      expect(runPreview).toHaveBeenCalledWith({
        epic: `${BASE}/PROJ-1`,
        slots: 2,
        project: "p-widgets-b",
        card: "c1",
        at: "2026-12-17T10:00:00Z",
        token: "1.tok",
      }),
    );

    expect(dlg).toHaveTextContent("Checkout rewrite (3 children).");
    expect(dlg).toHaveTextContent("2 slots are free now.");
    expect(within(dlg).getByRole("link", { name: "Open PROJ-1 in Jira" })).toHaveAttribute("href", `${BASE}/PROJ-1`);
    expect(within(dlg).getByRole("link", { name: "Open PROJ-2 in Jira" })).toHaveAttribute("href", `${BASE}/PROJ-2`);
    expect(within(dlg).getByRole("link", { name: "Open PROJ-3 in Jira" })).toHaveAttribute("href", `${BASE}/PROJ-3`);
    expect(within(dlg).getByRole("link", { name: "Open PROJ-4 in Jira" })).toHaveAttribute("href", `${BASE}/PROJ-4`);
    expect(dlg.querySelector('[data-part="start"]')).toHaveTextContent("Cart API");
    expect(dlg.querySelector('[data-part="wait"]')).toHaveTextContent("Waits on PROJ-2");
    expect(dlg.querySelector('[data-part="skip"]')).toHaveTextContent("Done in Jira");
    expect(dlg.querySelector('[data-part="optin"]')).toBeNull();
    expect(within(dlg).getByRole("status")).toHaveTextContent("3 children: starts 1 now and 1 as it frees.");
    expect(within(dlg).getByRole("button", { name: "Start run" })).toHaveAccessibleDescription(
      `Start only if every PROJ child on ${SITE} belongs in T3 project p-widgets-b.`,
    );

    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    await waitFor(() =>
      expect(runStart).toHaveBeenCalledWith({
        epic: `${BASE}/PROJ-1`,
        slots: 2,
        membership: SHA,
        project: "p-widgets-b",
        card: "c1",
        at: "2026-12-17T10:00:00Z",
        token: "1.tok",
      }),
    );
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.body).toHaveTextContent("Started flow run run-7 for Jira map PROJ-1 with 2 children.");
  });

  it("explains what is missing on a partial Jira read, blocks stale unconfirmed membership, and retries cleanly", async () => {
    const staleUnsure = mapPreview({
      verdict: "stale",
      membershipConfirmed: false,
      read: { verdict: "complete" },
      search: { verdict: "complete" },
      missing: ["PROJ-5 had an incomplete or stale Jira read, so its membership in PROJ-1 could not be confirmed."],
    });
    const full = mapPreview({ membership: "sha256:fresh" });
    const runPreview = vi.fn<BoardApi["runPreview"]>().mockResolvedValueOnce(staleUnsure).mockResolvedValueOnce(full);
    const runStart = vi.fn(async (): Promise<RunStartReply> => ({
      run: { id: "run-8", members: [], jira: [{ site: SITE, key: "PROJ-2" }, { site: SITE, key: "PROJ-3" }] },
      preview: full,
    }));
    const mapCard = card({
      id: "c2",
      at: "2026-12-17T10:01:00Z",
      token: "2.tok",
      label: "PROJ-1",
      text: "Jira map PROJ-1 was read only in part; preview and retry the run once Jira answers in full, or split it into serial PRs",
      options: ["split serially"],
      run: { epic: `${BASE}/PROJ-1`, site: SITE, key: "PROJ-1" },
    });
    const { user } = await mountNeeds([mapCard], { runPreview, runStart });

    await user.click(screen.getByRole("button", { name: /Preview the run over/ }));
    const dlg = await screen.findByRole("dialog", { name: "Launch Jira map PROJ-1" });
    const alert = await within(dlg).findByRole("alert");
    expect(alert).toHaveTextContent("Partial Jira read");
    expect(alert).toHaveTextContent("PROJ-5 had an incomplete or stale Jira read, so its membership in PROJ-1 could not be confirmed.");
    expect(within(dlg).getByRole("button", { name: "Start run" })).toHaveAttribute("aria-disabled", "true");

    await user.click(within(alert).getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(runPreview).toHaveBeenCalledTimes(2));
    expect(within(dlg).queryByRole("alert")).toBeNull();
    expect(within(dlg).getByRole("button", { name: "Start run" })).not.toHaveAttribute("aria-disabled");

    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    await waitFor(() =>
      expect(runStart).toHaveBeenCalledWith({
        epic: `${BASE}/PROJ-1`,
        slots: 2,
        membership: "sha256:fresh",
        card: "c2",
        at: "2026-12-17T10:01:00Z",
        token: "2.tok",
      }),
    );
  });

  it("disables start when the originating offer card is declined elsewhere and keeps first-pass launch failures visible without a landing target", async () => {
    const preview = mapPreview();
    const runPreview = vi.fn(async (): Promise<FlowRunPreview> => preview);
    const runStart = vi.fn(async (): Promise<RunStartReply> => ({
      run: { id: "run-10", members: [], jira: [{ site: SITE, key: "PROJ-2" }, { site: SITE, key: "PROJ-3" }] },
      preview,
      pick: { picked: [{ label: "PROJ-2", run: "run-10", launched: { ok: false, error: "T3 refused the thread" } }] },
    }));
    const mapCard = card({
      id: "c5",
      at: "2026-12-17T10:05:00Z",
      token: "5.tok",
      label: "PROJ-1",
      text: "start a flow run over PROJ-1, or split it into serial PRs",
      options: ["start run", "split serially"],
      run: { epic: `${BASE}/PROJ-1`, site: SITE, key: "PROJ-1", membership: SHA },
    });
    const { user, sources } = await mountNeeds([mapCard], { runPreview, runStart });

    await user.click(screen.getByRole("button", { name: /Preview the run over/ }));
    const dlg = await screen.findByRole("dialog", { name: "Launch Jira map PROJ-1" });
    await waitFor(() => expect(within(dlg).getByRole("button", { name: "Start run" })).not.toHaveAttribute("aria-disabled"));

    // Decline in another tab removes the card from board state.
    await act(async () => {
      sources.last().emit("state", boardState({ flow: true, maxTicketsTotal: 6, cards: [] }));
    });
    expect(within(dlg).getByRole("button", { name: "Start run" })).toHaveAttribute("aria-disabled", "true");
    expect(within(dlg).getByRole("status")).toHaveTextContent("This run offer card is no longer open");
    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    expect(runStart).not.toHaveBeenCalled();

    // Bring card back and verify first-pass launch failures stay visible before closing.
    await act(async () => {
      sources.last().emit("state", boardState({ flow: true, maxTicketsTotal: 6, cards: [mapCard] }));
    });
    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    await waitFor(() => expect(runStart).toHaveBeenCalledTimes(1));
    expect(screen.getByRole("dialog", { name: "Launch Jira map PROJ-1" })).toBeInTheDocument();
    expect(dlg.querySelector('[data-part="outcome"]')).toHaveTextContent("PROJ-2 could not launch: T3 refused the thread.");
  });

  it("closes a finished map offer only on request and refreshes if work reopens", async () => {
    const gate = card({
      label: "PROJ-1",
      options: ["start run", "split serially"],
      run: { epic: `${BASE}/PROJ-1`, site: SITE, key: "PROJ-1", membership: SHA, project: "p-widgets" },
    });
    const spent = mapPreview({ start: [], wait: [], children: 1, membership: "sha256:fresh" });
    const runPreview = vi.fn<BoardApi["runPreview"]>().mockResolvedValueOnce(spent).mockResolvedValueOnce(mapPreview()).mockResolvedValue(spent);
    const closeEmptyOffer = vi.fn().mockRejectedValueOnce(new Error("Child reopened")).mockResolvedValue({ closed: true });
    const { user, api } = await mountNeeds([gate], { runPreview, closeEmptyOffer });
    const open = screen.getByRole("button", { name: /start run, reply to/i });
    await user.click(open);
    const close = await screen.findByRole("button", { name: "Close empty offer" });
    expect(closeEmptyOffer).not.toHaveBeenCalled();
    await user.click(close);
    expect(closeEmptyOffer).toHaveBeenCalledWith({ id: gate.id, at: gate.at, token: gate.token }, spent.membership);
    await screen.findByText(/Child reopened/);
    expect(screen.queryByRole("button", { name: "Close empty offer" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Close" }));
    await user.click(open);
    await user.click(await screen.findByRole("button", { name: "Close empty offer" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(closeEmptyOffer).toHaveBeenCalledTimes(2);
    expect(api.runStart).not.toHaveBeenCalled();
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("starts no children when the user closes the preview or declines the Jira map card", async () => {
    const runPreview = vi.fn(async () => mapPreview());
    const runStart = vi.fn(async () => ({}));
    const answerCard = vi.fn(async () => ({}));
    const mapCard = card({
      id: "c3",
      label: "PROJ-1",
      text: "start a flow run over PROJ-1, or split it into serial PRs",
      options: ["start run", "split serially"],
      run: { epic: `${BASE}/PROJ-1`, site: SITE, key: "PROJ-1", membership: SHA },
    });
    const { user } = await mountNeeds([mapCard], { runPreview, runStart, answerCard });

    await user.click(screen.getByRole("button", { name: /Preview the run over/ }));
    const dlg = await screen.findByRole("dialog", { name: "Launch Jira map PROJ-1" });
    await user.click(within(dlg).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(runStart).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: /split serially/i }));
    await waitFor(() => expect(runStart).not.toHaveBeenCalled());
  });

  it("keeps GitHub epic run previews and starts unchanged without membership", async () => {
    const ghPreview: FlowRunPreview = {
      target: { kind: "epic", epic: "acme/widgets#10" },
      slots: 2,
      free: 2,
      optIn: [{ id: "acme/widgets#11", repo: "acme/widgets", number: 11, label: "widgets#11", url: "https://github.com/acme/widgets/issues/11", title: "Sub 1" }],
      start: [{ id: "acme/widgets#11", repo: "acme/widgets", number: 11, label: "widgets#11", url: "https://github.com/acme/widgets/issues/11", title: "Sub 1", status: "start", why: "" }],
      wait: [{ id: "acme/widgets#12", repo: "acme/widgets", number: 12, label: "widgets#12", url: "https://github.com/acme/widgets/issues/12", title: "Sub 2", status: "waiting", why: "Waits on widgets#11" }],
      skipped: [],
    };
    const runPreview = vi.fn(async () => ghPreview);
    const runStart = vi.fn(async (): Promise<RunStartReply> => ({
      run: { id: "run-9", members: [{ repo: "acme/widgets", number: 11 }, { repo: "acme/widgets", number: 12 }] },
      optIn: [{ issue: "acme/widgets#11", status: "added" }],
      preview: ghPreview,
    }));
    const epicCard = card({
      id: "c4",
      at: "2026-12-17T10:04:00Z",
      token: "4.tok",
      label: "widgets#10",
      text: "start a flow run over the 2 open sub-issues of widgets#10, or split it into serial PRs",
      options: ["start run", "split serially"],
      run: { epic: "acme/widgets#10" },
    });
    const { user } = await mountNeeds([epicCard], { runPreview, runStart });

    await user.click(screen.getByRole("button", { name: /Preview the run over/ }));
    const dlg = await screen.findByRole("dialog", { name: "Launch epic acme/widgets#10" });
    await waitFor(() =>
      expect(runPreview).toHaveBeenCalledWith({
        epic: "acme/widgets#10",
        slots: 2,
        card: "c4",
        at: "2026-12-17T10:04:00Z",
        token: "4.tok",
      }),
    );
    expect(dlg.querySelector('[data-part="optin"]')).toHaveTextContent("Sub 1");
    expect(dlg.querySelector('[data-part="wait"]')).toHaveTextContent("Waits on widgets#11");

    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    await waitFor(() =>
      expect(runStart).toHaveBeenCalledWith({
        epic: "acme/widgets#10",
        slots: 2,
        card: "c4",
        at: "2026-12-17T10:04:00Z",
        token: "4.tok",
      }),
    );
    expect(document.body).toHaveTextContent("Started flow run run-9 for epic acme/widgets#10 with 2 issues.");
  });
});
