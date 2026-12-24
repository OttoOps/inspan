import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LayoutClient } from "../api/layouts";
import { App } from "../shell/App";
import { fakeApi } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { stubShowModal } from "../test/dialog";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card, splitPlan, pickedBuckets } from "../test/fixtures";
import { pr, ticket } from "../test/tickets";

describe("Full message from the drawer", () => {
  let width = window.innerWidth;
  let unstub: () => void = () => {};
  beforeEach(() => {
    width = window.innerWidth;
    unstub = stubShowModal();
  });
  afterEach(() => {
    window.innerWidth = width;
    unstub();
  });

  it("answers through the tile's Undo window with Needs you on another phone section", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const answerCard = vi.fn(async () => ({ ok: true }));
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), answerCard });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    window.innerWidth = 390;
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(12, { status: "idle" })], cards: [card({ ticket: "th-12" })] })));
    await user.click(screen.getByRole("tab", { name: /^Dispatch/ }));
    await user.click(screen.getByRole("tab", { name: /^Issues in progress/ }));
    expect(screen.getByRole("tab", { name: /^Dispatch, Issues/ })).toHaveAttribute("aria-selected", "true");
    await user.click(await screen.findByRole("button", { name: "Inspect widgets#12: Ticket 12" }));
    const drawer = screen.getByRole("dialog", { name: "Ticket 12" });
    await user.click(within(drawer).getByRole("button", { name: "Full message for card c1 widgets#12" }));
    const msg = await screen.findByRole("dialog", { name: "widgets#12 Ticket 12" });
    await user.click(within(msg).getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    const undo = await screen.findByRole("button", { name: "Undo reply “merge” to c1" });
    await vi.waitFor(() => expect(undo).toHaveFocus());
    expect(screen.getByRole("tab", { name: /^Dispatch, Needs you/ })).toHaveAttribute("aria-selected", "true");
    expect(answerCard).not.toHaveBeenCalled();
  });

  it("closes only the full message on browser Back and keeps the drawer's own Back step", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
    await user.click(screen.getByText("Merge PR #81 at d4db97c? Checks are green."));
    const drawer = await screen.findByRole("dialog", { name: /Merge PR #81/ });
    const full = within(drawer).getByRole("button", { name: "Full message for card c1 widgets#12" });
    await user.click(full);
    await screen.findByRole("dialog", { name: "widgets#12" });
    await act(async () => window.history.back());
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "widgets#12" })).toBeNull());
    expect(drawer).toBeInTheDocument();
    await vi.waitFor(() => expect(full).toHaveFocus());
    await act(async () => window.history.back());
    await vi.waitFor(() => expect(document.querySelector(".insp")).toBeNull());
  });

  it("shows a relayed gate's plan once, not again in its details", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const plan = splitPlan();
    const planText = "\n\n**Split plan p7** for widgets#12: 2 PRs, in merge order\n\n1. **Store the plan**";
    const body = `**ACTION NEEDED:** reply "approve" to start PR 1 of 2${planText}\n\nCause: widgets main red: e2e`;
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), message: vi.fn(async () => ({ body, from: "th-12", planText })) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    const gate = card({ ticket: "th-12", text: "Approve the split?", options: ["approve", "hold"], plan });
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(12, { status: "waiting" })], cards: [gate] })));
    await user.click(await screen.findByRole("button", { name: "Inspect widgets#12: Ticket 12" }));
    const drawer = screen.getByRole("dialog", { name: "Ticket 12" });
    await user.click(within(drawer).getAllByRole("button", { name: "Full message for card c1 widgets#12" })[0]!);
    const msg = await screen.findByRole("dialog", { name: "widgets#12 Ticket 12" });
    const details = within(msg).getByRole("heading", { name: "The message" }).closest("section")!;
    await vi.waitFor(() => expect(details).toHaveTextContent("Cause: widgets main red: e2e"));
    expect(details).not.toHaveTextContent("Split plan p7");
    expect(within(msg).getByRole("region", { name: "Split plan" })).toBeInTheDocument();
  });

  it("hides only the appended plan, not a quoted copy before it", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const plan = splitPlan();
    const planText = "\n\n**Split plan p7** for widgets#12: 2 PRs, in merge order\n\n1. **Store the plan**";
    const body = `**ACTION NEEDED:** reply "approve" to start PR 1 of 2\n\nQuoted from before:${planText}\n\nMore context.${planText}\n\nCause: widgets main red: e2e`;
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), message: vi.fn(async () => ({ body, from: "th-12", planText })) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    const gate = card({ ticket: "th-12", text: "Approve the split?", options: ["approve", "hold"], plan });
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(12, { status: "waiting" })], cards: [gate] })));
    await user.click(await screen.findByRole("button", { name: "Inspect widgets#12: Ticket 12" }));
    const drawer = screen.getByRole("dialog", { name: "Ticket 12" });
    await user.click(within(drawer).getAllByRole("button", { name: "Full message for card c1 widgets#12" })[0]!);
    const msg = await screen.findByRole("dialog", { name: "widgets#12 Ticket 12" });
    const details = within(msg).getByRole("heading", { name: "The message" }).closest("section")!;
    await vi.waitFor(() => expect(details).toHaveTextContent("Cause: widgets main red: e2e"));
    expect(details.textContent?.match(/Split plan p7/g)).toHaveLength(1);
    expect(details.textContent).toMatch(/before:[\s\S]*Split plan p7[\s\S]*More context/);
  });

  it("keeps the gate's split plan after the thread moves on, from the drawer too", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const plan = splitPlan();
    const cardContext = vi.fn(async () => ({ thread: "th-12", handle: "m1", message: "Now rebasing onto main after a newer commit." }));
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), cardContext, message: vi.fn(async () => ({ body: "**ACTION NEEDED:** reply \"approve\" to start PR 1 of 2", from: "th-12" })) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    const gate = card({ ticket: "th-12", text: "Approve the split?", options: ["approve", "hold"], plan });
    await act(async () => sources.last().emit("state", boardState({ tree: [ticket(12, { status: "waiting", plan: { id: "p7", at: plan.at, prs: 2, launches: 0 } })], cards: [gate] })));
    const tile = screen.getAllByRole("article").find((a) => a.textContent?.includes("Approve the split?"));
    expect(tile).toBeDefined();
    expect(tile).not.toHaveTextContent("Store the plan");
    await user.click(await screen.findByRole("button", { name: "Inspect widgets#12: Ticket 12" }));
    const drawer = screen.getByRole("dialog", { name: "Ticket 12" });
    const sec = within(drawer).getByRole("region", { name: /Split plan/ });
    expect(within(sec).getAllByRole("listitem").map((li) => li.querySelector("strong")?.textContent).slice(0, 2)).toEqual(["Store the plan", "Show the plan"]);
    expect(api.plan).not.toHaveBeenCalled();
    await user.click(within(sec).getByRole("button", { name: "Full message for card c1 widgets#12" }));
    const msg = await screen.findByRole("dialog", { name: "widgets#12 Ticket 12" });
    const shown = within(msg).getByRole("region", { name: "Split plan" });
    const prs = within(shown).getByRole("list", { name: "PRs in merge order" });
    expect([...prs.children].map((li) => li.querySelector("strong")?.textContent)).toEqual(["Store the plan", "Show the plan"]);
    expect(shown).toHaveTextContent("Ticket lead (running)opus, effort xhigh on claude · selected by user setting");
    expect(shown).toHaveTextContent("pool fleet; mixed pool: one member picked at launch · selected by repo setting (.inspan.json)");
    expect(shown).toHaveTextContent("Merge methodrebaseinferred");
    await vi.waitFor(() => expect(msg).toHaveTextContent("Now rebasing onto main after a newer commit."));
    expect(within(shown).getByRole("list", { name: "PRs in merge order" }).children).toHaveLength(2);
  });

  it("retries loading a missing message body and renders the recovered message", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const message = vi
      .fn()
      .mockResolvedValueOnce({})
      .mockResolvedValueOnce({ body: "Recovered worker log.", from: "worker-1" });
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), message });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ cards: [card()] })));
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    const dialog = await screen.findByRole("dialog", { name: "widgets#12" });
    expect(await within(dialog).findByText("no message body")).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Retry" }));
    expect(await within(dialog).findByText("Recovered worker log.")).toBeInTheDocument();
    expect(message).toHaveBeenCalledTimes(2);
  });

  it("strips option bullets from rich messages with quotes and code blocks", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const body = [
      "The bulk write failed on attempt 3.",
      "",
      "> Queue saturated on shard atlas-02.",
      "",
      "```json",
      "{ \"batchSize\": 250 }",
      "```",
      "",
      "**ACTION NEEDED:** Retry with a smaller batch, or drop the ticket?",
      '- "retry": relaunches the worker',
      '- "drop": closes widgets#12',
    ].join("\n");
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), message: vi.fn(async () => ({ body, from: "worker-2" })) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    const blocker = card({ kind: "blocker", options: ["retry", "drop"], text: 'The bulk write failed. Retry, or drop the ticket?\n\n- "retry": relaunches the worker\n- "drop": closes widgets#12' });
    await act(async () => sources.last().emit("state", boardState({ cards: [blocker] })));
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    const dialog = await screen.findByRole("dialog", { name: "widgets#12" });
    await vi.waitFor(() => expect(dialog.querySelector("blockquote")).not.toBeNull());
    expect(dialog.querySelector("figure.md-code pre code")).toHaveTextContent('"batchSize": 250');
    const reader = dialog.querySelector(".fm-reader")!;
    expect(reader).not.toHaveTextContent('"retry":');
    expect(reader).not.toHaveTextContent('"drop":');
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(call).toHaveTextContent("relaunches the worker");
    expect(call).not.toHaveTextContent("relaunches the worker -");
  });

  it("shows Drop ticket cleanly and writes a reply in the card's own box", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), message: vi.fn(async () => ({}) as never) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    const blocker = card({ kind: "blocker", options: ["retry", "drop"], text: 'The reindex failed. Retry, or drop the ticket?\n\n- "retry": relaunches the worker\n- "drop": closes widgets#12' });
    await act(async () => sources.last().emit("state", boardState({ cards: [blocker] })));
    const open = screen.getByRole("button", { name: "Open full message" });
    await user.click(open);
    let dialog = await screen.findByRole("dialog", { name: "widgets#12" });
    await vi.waitFor(() => expect(within(dialog).getByText("no message body")).toBeInTheDocument());
    expect(within(dialog).getByRole("button", { name: "drop, reply to c1 widgets#12" })).toHaveTextContent("Drop ticket");
    expect(dialog).not.toHaveTextContent(' - "retry":');
    await user.click(within(dialog).getByRole("button", { name: "Reply in your own words to c1 widgets#12" }));
    expect(screen.queryByRole("dialog", { name: "widgets#12" })).toBeNull();
    const box = await screen.findByPlaceholderText(/reply|answer/i);
    await vi.waitFor(() => expect(box).toHaveFocus());
    await user.type(box, "Hold until noon");
    await user.click(open);
    dialog = await screen.findByRole("dialog", { name: "widgets#12" });
    expect(within(dialog).getByRole("button", { name: "Reply in your own words to c1 widgets#12" })).toHaveTextContent("Finish your reply");
  });

  it("stays compact when there is nothing more to read beyond the card", async () => {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const api = fakeApi({ state: vi.fn(() => new Promise<never>(() => {})), cardContext: vi.fn(async () => ({ thread: "thread-1", handle: null, message: "" })) });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ cards: [card({ handle: null })] })));
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    const dialog = await screen.findByRole("dialog", { name: "widgets#12" });
    expect(dialog).toHaveAttribute("data-compact");
    expect(within(dialog).getByText("Nothing more to read beyond the card.")).toBeInTheDocument();
  });

  async function openMessage(cards: ReturnType<typeof card>[], body: string | null, tree: ReturnType<typeof ticket>[] = [], said = "") {
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const handle = cards[0]!.handle;
    const api = fakeApi({
      state: vi.fn(() => new Promise<never>(() => {})),
      message: vi.fn(async () => (body === null ? ({} as never) : { body, from: "0b1f6c1e-5d0e-4f55-9a53-2f6f3f0f7c11" })),
      cardContext: vi.fn(async () => ({ thread: cards[0]!.ticket ?? "0b1f6c1e-5d0e-4f55-9a53-2f6f3f0f7c11", handle, message: said })),
    });
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts({ buckets: pickedBuckets() })), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: true });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", boardState({ tree, cards })));
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    const dialog = await screen.findByRole("dialog", { name: /^widgets#12/ });
    await vi.waitFor(() => expect(dialog.querySelector('[data-state="loading"]')).toBeNull());
    return dialog;
  }

  it("keeps every word after a merge question", async () => {
    const dialog = await openMessage([card()], "Ran the suite.\n\n**ACTION NEEDED:** Merge PR #81 at d4db97c? Run the migrations right after.");
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(call).toHaveTextContent(/Merge PR acme\/widgets#81\?\s*Head d4db97c/);
    expect(call).toHaveTextContent("Run the migrations right after.");
  });

  it("shows the body's own merge target when it is not the card's", async () => {
    for (const ask of ["Merge PR #99 at bbbbbbb?", "Merge acme/other#81 at bbbbbbb?", "Merge main at bbbbbbb?"]) {
      const dialog = await openMessage([card()], `Ran the suite.\n\n**ACTION NEEDED:** ${ask}`);
      expect(within(dialog).getByRole("region", { name: "Your call" })).toHaveTextContent(ask);
      cleanup();
    }
    for (const ask of ["Merge [[issue:acme/widgets#81]] at bbbbbbb?", "Merge [[pr:acme/widgets#81 at bbbbbbb?"]) {
      const dialog = await openMessage([card()], `Ran the suite.\n\n**ACTION NEEDED:** ${ask}`);
      const call = within(dialog).getByRole("region", { name: "Your call" });
      expect(call).toHaveTextContent(/acme\/widgets#81.* at bbbbbbb\?/);
      expect(call).not.toHaveTextContent(/Head bbbbbbb/);
      cleanup();
    }
    const same = await openMessage([card()], "Ran the suite.\n\n**ACTION NEEDED:** Merge [[pr:acme/widgets#81]] at bbbbbbb?");
    expect(within(same).getByRole("region", { name: "Your call" })).toHaveTextContent(/Merge PR acme\/widgets#81\?\s*Head bbbbbbb/);
  });

  it("keeps a claim of green checks unless GitHub agrees", async () => {
    const at = (checks: string) => [ticket(12, { pr: pr(81, { verdict: "ready", readiness: { checks, mergeStateStatus: "CLEAN" } }) })];
    const gate = card({ ticket: "th-12", text: "Merge PR #81 at d4db97c? Checks are green." });
    const failing = await openMessage([gate], null, at("failing"));
    expect(within(failing).getByRole("region", { name: "Your call" })).toHaveTextContent(/Checks failing.*Checks are green\./);
    cleanup();
    const passing = await openMessage([gate], null, at("passing"));
    expect(within(passing).getByRole("region", { name: "Your call" })).toHaveTextContent("Checks pass");
    expect(passing).not.toHaveTextContent("Checks are green.");
  });

  it("shows a merge request it cannot read as a bare question in full", async () => {
    const dialog = await openMessage([card()], "Ran the suite.\n\n**ACTION NEEDED:** merge #81 at head d4db97c (GitHub blocks it: a review is missing): reply \"merge\"");
    expect(within(dialog).getByRole("region", { name: "Your call" })).toHaveTextContent("GitHub blocks it: a review is missing");
  });

  it("keeps a quoted line that is not an answer", async () => {
    const blocker = card({ kind: "blocker", options: ["retry", "drop"], text: 'Write failed. Retry, or drop the ticket?\n- "atlas-02": down since 14:00. Do not retry before it is back.' });
    const dialog = await openMessage([blocker], null);
    expect(within(dialog).getByRole("region", { name: "Your call" })).toHaveTextContent('"atlas-02": down since 14:00. Do not retry before it is back.');
  });

  it("reads ref tokens in an oversized thread message as their ids", async () => {
    const dialog = await openMessage([card()], "Ran the suite.", [], `Rebasing [[pr:acme/widgets#81]] for [[ticket:widgets: Fix **export**]].\n${"- x\n".repeat(5000)}`);
    await vi.waitFor(() => expect(dialog.querySelector("pre.fm-quote")).not.toBeNull());
    expect(dialog.querySelector("pre.fm-quote")!.textContent).toMatch(/^Rebasing acme\/widgets#81 for widgets: Fix export\.\n- x/);
  });

  it("names no writer when only a thread id is known, and keeps a quote plain", async () => {
    const dialog = await openMessage([card()], "Ran the suite.", [], "Now rebasing onto the newest commit.\n\n> The base moved twice today.");
    expect(dialog).not.toHaveTextContent("0b1f6c1e");
    await vi.waitFor(() => expect(dialog.querySelector(".fm-quote blockquote")).not.toBeNull());
    expect(dialog.querySelector("blockquote .fm-quote")).toBeNull();
  });
});
