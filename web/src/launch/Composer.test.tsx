import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BoardApi, LaunchResults } from "../api/board";
import type { ModelsData } from "../settings/models";
import type { BoardState } from "../api/generated/BoardState";
import type { LayoutClient } from "../api/layouts";
import { App } from "../shell/App";
import { fakeApi } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { boardLayouts, boardState } from "../test/fixtures";
import { choice, role, target } from "../test/launchOverrides";
import { watchReserves } from "./ComposerProvider";
import { pr, ticket } from "../test/tickets";
import { fakeEventSources } from "../test/fakeEventSource";

const MODELS: ModelsData = {
  instanceLabels: { "claude-1": "Claude", "codex-1": "Codex" },
  providers: [
    { id: "claude-1", models: [{ id: "opus", efforts: ["high"] }] },
    { id: "codex-1", models: [{ id: "gpt-5", efforts: ["medium"] }] },
  ],
  pools: [{ name: "claude", driver: "claudeAgent", model: "opus", effort: "high", strategy: "weighted", members: [{ instanceId: "claude-1" }, { instanceId: "claude-2" }] }],
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
  worker: { mode: "pool", pool: "claude", model: "opus", effort: "high", source: "user" },
  ask: { mode: "model", instanceId: "claude-1", model: "sonnet", source: "board" },
  projects: [
    { id: "p-widgets", title: "widgets", remote: { host: "github.com", path: "acme/widgets" } },
    { id: "p-docs", title: "docs" },
  ],
  trackers: { jira: {} },
  repoOverrides: [],
};

const THREAD = "https://app.t3.codes/threads/p/t1";

async function setup(api: Partial<BoardApi> = {}, state: Partial<BoardState> = {}) {
  const sources = fakeEventSources();
  const full = fakeApi({ models: vi.fn(async () => MODELS), ...api });
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api: full, layouts, eventSource: sources.factory, loopback: false });
  store.start();
  render(
    <BoardStoreProvider store={store}>
      <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch", layout: null, labels: false }} storage={null} />
    </BoardStoreProvider>,
  );
  const emit = (over: Partial<BoardState> = {}) => act(async () => sources.last().emit("state", boardState({ ...state, ...over })));
  await emit();
  return { api: full, store, emit };
}

const drawer = () => screen.getByRole("dialog", { name: /Launch tickets|Ask your agent/ });
const top = (which: "launch" | "ask") => document.querySelector<HTMLButtonElement>(`.top [data-composer="${which}"]`)!;
const go = () => document.getElementById("launch-btn")!;
const badge = (role: "Ticket" | "Worker") => within(drawer()).getByRole("button", { name: new RegExp(`^${role} model: `) });
const tipOf = (el: HTMLElement) => document.getElementById(el.getAttribute("aria-describedby")!)!;
const desc = (el: HTMLElement) => (tipOf(el).textContent ?? "").replace(/\s+/g, " ");
const issues = () => screen.getByRole("textbox", { name: "Issues to launch, one per line" });

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("Launch and Ask drawer", () => {
  it("opens from the top bar and the l and a keys, and closes back to its opener", async () => {
    const user = userEvent.setup();
    await setup();
    const launch = top("launch");
    await user.click(launch);
    expect(drawer()).toHaveAccessibleName("Launch tickets");
    expect(launch).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("textbox", { name: "Issues to launch, one per line" })).toHaveFocus();
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus · high");
    expect(badge("Worker")).toHaveAccessibleName("Worker model: pool claude");
    expect(within(drawer()).getByRole("button", { name: "Change the launch model in Settings" })).toHaveAttribute("aria-haspopup", "dialog");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Launch tickets" })).toBeNull();
    await waitFor(() => expect(launch).toHaveFocus());

    await user.keyboard("a");
    expect(drawer()).toHaveAccessibleName("Ask your agent");
    expect(screen.getByRole("textbox", { name: "Question about the board, or work to launch in a project" })).toHaveFocus();
    expect(drawer().querySelector('[data-model="ask"]')).toHaveTextContent("Ask: Claude · sonnet (board setting)");
    await user.click(within(drawer()).getByRole("button", { name: "Launch", pressed: false }));
    expect(drawer()).toHaveAccessibleName("Launch tickets");
    await user.click(screen.getByRole("button", { name: "Close Launch and Ask" }));
    await user.keyboard("l");
    expect(drawer()).toHaveAccessibleName("Launch tickets");
  });

  it("launches each line and lists what launched and what did not", async () => {
    const user = userEvent.setup();
    const launch = vi.fn(
      async (): Promise<LaunchResults> => ({
        results: [
          { issue: "acme/widgets#4", ok: true, label: "widgets#4", link: THREAD, instanceId: "claude-1", model: "opus", modelSource: "default", resolution: "ref" },
          { issue: "acme/widgets#5", ok: false, error: "already running.", card: "b7", resolution: "ref" },
          { issue: "launch the thing", ok: false, resolution: "unresolved", error: "no project named that" },
        ],
      }),
    );
    await setup({ launch });
    await user.click(top("launch"));
    const box = screen.getByRole("textbox", { name: "Issues to launch, one per line" });
    await user.type(box, "acme/widgets#4, acme/widgets#5{Enter}launch the thing");
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4", "acme/widgets#5", "launch the thing"]);
    const out = await screen.findByRole("list", { name: "Launch results" });
    expect(out).toHaveTextContent("Launched widgets#4 (Claude · opus, default)");
    expect(within(out).getByRole("link", { name: "Open thread for widgets#4" })).toHaveAttribute("href", THREAD);
    expect(out).toHaveTextContent("acme/widgets#5: already running (card b7)");
    expect(out).toHaveTextContent("Launch takes owner/repo#41");
    expect(box).toHaveValue("acme/widgets#4, acme/widgets#5\nlaunch the thing");
  });

  it("clears the draft when every line launched", async () => {
    const user = userEvent.setup();
    await setup({ launch: vi.fn(async () => ({ results: [{ issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref" }] })) });
    await user.click(top("launch"));
    const box = screen.getByRole("textbox", { name: "Issues to launch, one per line" });
    await user.type(box, "acme/widgets#4");
    await user.click(go());
    expect(await screen.findByText("Launched widgets#4")).toBeInTheDocument();
    expect(box).toHaveValue("");
  });

  it("asks for a T3 project for a ref it cannot place", async () => {
    const user = userEvent.setup();
    const launch = vi.fn(async () => ({ results: [{ issue: "OTHER-9", ok: true, label: "OTHER-9", resolution: "ref" }] }));
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(screen.getByRole("textbox", { name: "Issues to launch, one per line" }), "OTHER-9");
    expect(screen.getByText("Choose a T3 project")).toBeInTheDocument();
    await user.click(go());
    expect(launch).not.toHaveBeenCalled();
    expect(within(drawer()).getByText("Choose a project for OTHER-9 before launching.")).toBeInTheDocument();
    const pick = screen.getByRole("combobox", { name: "Project for OTHER-9" });
    expect(pick).toHaveAttribute("aria-invalid", "true");
    await user.selectOptions(pick, "p-docs");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith([{ issue: "OTHER-9", project: "p-docs" }]);
  });

  it.each(["c3-38035", "C3-38035", "jira.example.com/c3-38035"])("asks for a project for %s and launches it as Jira C3-38035", async (raw) => {
    const user = userEvent.setup();
    const launch = vi.fn(async () => ({ results: [{ issue: "C3-38035", ok: true, label: "C3-38035", resolution: "ref" }] }));
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), raw);
    const pick = screen.getByRole("combobox", { name: "Project for C3-38035" });
    await user.selectOptions(pick, "p-docs");
    await user.click(go());
    const sent = raw.includes("/") ? "jira.example.com/C3-38035" : "C3-38035";
    expect(launch).toHaveBeenCalledWith([{ issue: sent, project: "p-docs" }]);
  });

  it("shows a failed lowercase Jira key as typed", async () => {
    const user = userEvent.setup();
    const launch = vi.fn(async () => ({ results: [{ issue: "C3-38035", ok: false, error: "already running", resolution: "ref" }] }));
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), ",,,{Enter}c3-38035");
    await user.selectOptions(screen.getByRole("combobox", { name: "Project for C3-38035" }), "p-docs");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["", { issue: "C3-38035", project: "p-docs" }]);
    expect(await within(drawer()).findByText("c3-38035: already running")).toBeInTheDocument();
  });

  it("shows each spelling of a failed Jira key as typed", async () => {
    const user = userEvent.setup();
    const bad = { issue: "C3-38035", ok: false, error: "already running", resolution: "ref" };
    const launch = vi.fn(async () => ({ results: [bad, bad] }));
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "c3-38035 C3-38035");
    for (const raw of ["c3-38035", "C3-38035"]) await user.selectOptions(screen.getByRole("combobox", { name: `Project for ${raw}` }), "p-docs");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith([
      { issue: "C3-38035", project: "p-docs" },
      { issue: "C3-38035", project: "p-docs" },
    ]);
    expect(await within(drawer()).findByText("c3-38035: already running")).toBeInTheDocument();
    expect(within(drawer()).getByText("C3-38035: already running")).toBeInTheDocument();
  });

  it("answers a clarifying question with one of its projects", async () => {
    const user = userEvent.setup();
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({
        results: [{ issue: "widgets issue 4", ok: false, resolution: "clarify", question: "Which project?", options: [{ issue: "acme/widgets#4", project: "p-widgets", title: "widgets" }] }],
      })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref" }] });
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(screen.getByRole("textbox", { name: "Issues to launch, one per line" }), "widgets issue 4");
    await user.click(go());
    expect(await within(drawer()).findByText("widgets issue 4: Which project?")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Launch acme/widgets#4 in widgets" }));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "acme/widgets#4", project: "p-widgets" }]);
    expect(await within(drawer()).findByText("Launched widgets#4 from widgets issue 4")).toBeInTheDocument();
  });

  it("polls a line the board model is still resolving", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const launchStatus = vi
      .fn<BoardApi["launchStatus"]>()
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: false, pending: true, resolve: "l3", slot: 0 }] })
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: true, label: "docs#2", resolution: "model" }] });
    await setup({ launch: vi.fn(async () => ({ results: [{ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 }] })), launchStatus });
    fireEvent.click(top("launch"));
    fireEvent.change(screen.getByRole("textbox", { name: "Issues to launch, one per line" }), { target: { value: "fix the docs" } });
    await act(async () => fireEvent.submit(document.getElementById("launch")!));
    expect(screen.getByText("Resolving fix the docs with the board model...")).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(launchStatus).toHaveBeenCalledWith("l3");
    expect(screen.getByText("Resolving fix the docs with the board model...")).toBeInTheDocument();
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(screen.getByText("Launched docs#2")).toBeInTheDocument();
  });

  it("asks a question and lists the answers with their state", async () => {
    const user = userEvent.setup();
    const ask = vi.fn(async () => ({ id: "a9" }));
    const asks: BoardState["asks"] = [
      { id: "a1", question: "What is stuck?", status: "answered", answer: "**Nothing** is stuck.", link: THREAD, dispatched: { label: "widgets#9", link: THREAD, project: "widgets" } },
      { id: "a2", question: "Cut a release", status: "running" },
    ];
    const { api } = await setup({ ask }, { asks });
    await user.click(top("ask"));
    const q = screen.getByRole("textbox", { name: "Question about the board, or work to launch in a project" });
    await user.type(q, "Why is CI red?{Enter}");
    expect(ask).toHaveBeenCalledWith("Why is CI red?");
    expect(q).toHaveValue("");
    const answers = screen.getByRole("list", { name: "Answers" });
    const first = within(answers).getAllByRole("listitem")[0]!;
    expect(first).toHaveTextContent("What is stuck?");
    expect(first.querySelector("strong")).toHaveTextContent("Nothing");
    expect(first).toHaveTextContent("Launched widgets#9 in widgets");
    expect(within(answers).getAllByRole("listitem")[1]).toHaveTextContent("No answer yet.");
    await user.click(within(first).getByRole("button", { name: 'Settle the question "What is stuck?"' }));
    expect(api.settleAsk).toHaveBeenCalledWith("a1", true);
    expect(within(answers).queryByRole("button", { name: 'Settle the question "Cut a release"' })).toBeNull();
  });

  it("draws board reference tokens in an answer and leaves the drawer for the ticket's row", async () => {
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => window.setTimeout(() => cb(performance.now()), 16));
    const user = userEvent.setup();
    const asks: BoardState["asks"] = [{ id: "a1", question: "What is open?", status: "answered", at: "2026-12-01T10:00:00Z", answer: "[[ticket:widgets#12]] has [[pr:widgets#81]]; [[nope:x]] stays." }];
    await setup({}, { asks, tree: [ticket(12, { status: "running", link: null, pr: pr(81) })] });
    await user.click(top("ask"));
    const first = within(screen.getByRole("list", { name: "Answers" })).getAllByRole("listitem")[0]!;
    expect(first).toHaveTextContent("widgets#12 has #81; x stays.");
    expect(within(first).getByRole("link", { name: /^Open PR #81, / })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    await user.click(within(first).getByRole("button", { name: "Show widgets#12 in Issues in progress" }));
    expect(screen.queryByRole("dialog", { name: /Launch tickets|Ask your agent/ })).toBeNull();
    await waitFor(() => expect(document.querySelector('.ix-row[data-thread="th-12"] .ix-t')).toHaveFocus());
  });

  it("shows why an ask failed", async () => {
    const user = userEvent.setup();
    await setup({ ask: vi.fn(async () => Promise.reject(new Error("T3 is down"))) });
    await user.click(top("ask"));
    await user.type(screen.getByRole("textbox", { name: "Question about the board, or work to launch in a project" }), "hello{Enter}");
    expect(await within(drawer()).findByText("Ask failed: T3 is down")).toHaveAttribute("id", "ask-err");
  });

  it("marks Ask when an answer lands while the drawer is shut", async () => {
    const user = userEvent.setup();
    const { emit } = await setup({}, { asks: [{ id: "a1", question: "Q", status: "running" }] });
    await emit({ asks: [{ id: "a1", question: "Q", status: "answered", answer: "Done." }] });
    const btn = screen.getByRole("button", { name: "Ask, an answer is ready" });
    await user.click(btn);
    expect(top("ask")).toHaveAttribute("aria-expanded", "true");
    expect(top("ask")).not.toHaveAttribute("data-unread");
  });

  it("disables the microphone with the reason it cannot record", async () => {
    const user = userEvent.setup();
    await setup();
    await user.click(top("ask"));
    const mic = screen.getByRole("button", { name: "Dictate your question, unavailable: this browser cannot record from a microphone here" });
    expect(mic).toHaveAttribute("aria-disabled", "true");
    await user.click(mic);
    expect(within(drawer()).getByRole("group", { name: "Dictation" })).toHaveTextContent("Dictation is unavailable: this browser cannot record from a microphone here.");
    await user.click(within(drawer()).getByRole("button", { name: "Close" }));
    expect(within(drawer()).queryByRole("group", { name: "Dictation" })).toBeNull();
    expect(screen.getByRole("textbox", { name: "Question about the board, or work to launch in a project" })).toHaveFocus();
  });

  it("forgets a project pick when its ref is removed", async () => {
    const user = userEvent.setup();
    await setup();
    await user.click(top("launch"));
    const box = screen.getByRole("textbox", { name: "Issues to launch, one per line" });
    await user.type(box, "OTHER-9");
    await user.selectOptions(screen.getByRole("combobox", { name: "Project for OTHER-9" }), "p-docs");
    await user.clear(box);
    await user.type(box, "OTHER-9");
    expect(screen.getByRole("combobox", { name: "Project for OTHER-9" })).toHaveValue("");
  });

  it("turns a settled ask into a Settled row while the answers are in use", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: (ms) => vi.advanceTimersByTime(ms) });
    const asks: BoardState["asks"] = [
      { id: "a1", question: "Q1", status: "answered", answer: "One." },
      { id: "a2", question: "Q2", status: "answered", answer: "Two." },
      { id: "a3", question: "Q3", status: "answered", answer: "Three." },
    ];
    const { emit } = await setup({}, { asks });
    await user.click(top("ask"));
    const answers = screen.getByRole("list", { name: "Answers" });
    await emit({ asks: [asks[0]!, asks[1]!] });
    expect(within(answers).getAllByRole("listitem").map((li) => li.textContent)).not.toContainEqual(expect.stringContaining("Settled"));
    expect(within(answers).queryByText("Q3")).toBeNull();
    await user.click(within(answers).getByRole("button", { name: 'Settle the question "Q1"' }));
    await emit({ asks: [asks[1]!] });
    const rows = within(answers).getAllByRole("listitem");
    expect(rows.map((li) => li.textContent)).toEqual(["Settled", expect.stringContaining("Q2")]);
    expect(rows[0]).toHaveFocus();
    expect(within(answers).queryByRole("button", { name: 'Settle the question "Q1"' })).toBeNull();
    within(answers).getByRole("button", { name: 'Settle the question "Q2"' }).focus();
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(within(answers).getAllByRole("listitem")).toHaveLength(1);
    expect(within(answers).queryByText("Settled")).toBeNull();
  });

  it("says why a Settle failed and keeps the answer", async () => {
    const user = userEvent.setup();
    await setup({ settleAsk: vi.fn(async () => Promise.reject(new Error("already settled"))) }, { asks: [{ id: "a1", question: "Q", status: "answered", answer: "Done." }] });
    await user.click(top("ask"));
    await user.click(within(drawer()).getByRole("button", { name: 'Settle the question "Q"' }));
    expect(await within(drawer()).findByText('Could not settle "Q": already settled')).toBeInTheDocument();
    expect(within(drawer()).getByRole("button", { name: 'Settle the question "Q"' })).not.toHaveAttribute("aria-disabled");
  });

  it("wraps Tab within the visible form", async () => {
    const user = userEvent.setup();
    await setup();
    await user.click(top("launch"));
    const close = screen.getByRole("button", { name: "Close Launch and Ask" });
    close.focus();
    await user.tab({ shift: true });
    expect(within(drawer()).getByRole("button", { name: /Change the launch model/ })).toHaveFocus();
    await user.tab();
    expect(close).toHaveFocus();
    within(drawer()).getByRole("heading", { name: "Launch tickets", level: 2 }).focus();
    await user.tab({ shift: true });
    expect(within(drawer()).getByRole("button", { name: /Change the launch model/ })).toHaveFocus();
  });

  it("offers Show all when a short answer still overflows its box", async () => {
    const user = userEvent.setup();
    const tall = vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("aa") ? 108 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("aa") ? 98 : 0;
    });
    await setup({}, { asks: [{ id: "a1", question: "Q", status: "answered", answer: "Short." }] });
    await user.click(top("ask"));
    expect(within(drawer()).getByRole("button", { name: 'Show all of the answer to "Q"' })).toHaveAttribute("aria-expanded", "false");
    expect(tall).toHaveBeenCalled();
  });

  it("rereads the models every minute while a model has a reserve", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const models = vi.fn(async () => ({ ...MODELS, ticket: { ...MODELS.ticket, status: "ready", usageLeft: 40, reserve: 10 } }));
    await setup({ models });
    const before = models.mock.calls.length;
    await act(async () => vi.advanceTimersByTimeAsync(60000));
    expect(models.mock.calls.length).toBe(before + 1);
  });

  it("polls when only a Worker profile uses a reserved instance, then stops when the project is removed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const worker = role(choice({ mode: "pool", pool: "claude" }));
    const view = { ...MODELS, launchOverrides: { targets: [target("project", "p-docs", { worker })], problems: [] } };
    worker.profiles = [{ name: "docs", source: "user", choice: choice({ mode: "model", instanceId: "codex-1", reserve: 10, usageLeft: 40 }) }];
    const models = vi.fn(async () => view);
    await setup({ models });
    const before = models.mock.calls.length;
    models.mockResolvedValue({ ...view, launchOverrides: { targets: [], problems: [] } });
    await act(async () => vi.advanceTimersByTimeAsync(60000));
    expect(models.mock.calls.length).toBe(before + 1);
    await act(async () => vi.advanceTimersByTimeAsync(60000));
    expect(models.mock.calls.length).toBe(before + 1);
  });

  it.each(["effective", "inherited", "checkedIn"] as const)("watches a repository's %s Ticket reserve, excluding pools and zero reserves", (key) => {
    const reserved = choice({ mode: "model", reserve: 10 });
    const watching = (value: typeof reserved) => {
      const ticket = { ...role(), [key]: value };
      return watchReserves({ ...MODELS, launchOverrides: { targets: [target("repo", "acme/docs", { ticket })], problems: [] } });
    };
    expect(watching(reserved)).toBe(true);
    expect(watching({ ...reserved, mode: "pool" })).toBe(false);
    expect(watching({ ...reserved, reserve: 0 })).toBe(false);
  });

  it("shows Ticket and Worker badges whose tooltip matches Settings on focus, hover and tap", async () => {
    const user = userEvent.setup();
    await setup();
    await user.click(top("launch"));
    const worker = badge("Worker");
    expect(worker).toHaveTextContent("Worker·pool claude");
    expect(desc(worker)).toBe("Worker launches Mode: pool claude claudeAgent · opus · high · weighted (2 members) Source: user config");
    expect(desc(badge("Ticket"))).toBe("Ticket launches Mode: specific model Claude · opus · high Source: default");
    expect(tipOf(worker)).toHaveAttribute("role", "tooltip");
    expect(tipOf(worker)).not.toBeVisible();

    await user.hover(worker);
    expect(tipOf(worker)).toBeVisible();
    await user.unhover(worker);
    expect(tipOf(worker)).not.toBeVisible();

    act(() => worker.focus());
    expect(tipOf(worker)).toBeVisible();
    await user.keyboard("{Escape}");
    expect(tipOf(worker)).not.toBeVisible();
    expect(drawer()).toBeInTheDocument();
    act(() => worker.blur());

    const tap = () => {
      fireEvent.pointerDown(worker, { pointerType: "touch" });
      fireEvent.mouseOver(worker);
      fireEvent.focus(worker);
      fireEvent.click(worker, { detail: 1 });
    };
    tap();
    expect(tipOf(worker)).toBeVisible();
    fireEvent.mouseOut(worker);
    tap();
    expect(tipOf(worker)).not.toBeVisible();
    tap();
    expect(tipOf(worker)).toBeVisible();
    tap();
    expect(tipOf(worker)).not.toBeVisible();
  });

  it("marks the badge a typed issue's repo override changes", async () => {
    const user = userEvent.setup();
    const workerRepoOverrides = [{ projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "AGENTS.md" }];
    await setup({ models: vi.fn(async () => ({ ...MODELS, workerRepoOverrides })) });
    await user.click(top("launch"));
    expect(badge("Worker")).toHaveAccessibleName("Worker model: pool claude");
    expect(badge("Worker")).not.toHaveAttribute("data-override");
    await user.type(issues(), "acme/widgets#4");
    expect(badge("Worker")).toHaveAccessibleName("Worker model: gpt-5 · medium");
    expect(badge("Worker")).toHaveAttribute("data-override", "true");
    expect(desc(badge("Worker"))).toMatch(/Repo override: widgets \(acme\/widgets\) overrides user config .*Source: AGENTS\.md/);
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus · high");
    expect(badge("Ticket")).not.toHaveAttribute("data-override");
    await user.type(issues(), "{Enter}acme/other#1");
    expect(badge("Worker")).toHaveAccessibleName("Worker model: mixed");
    expect(desc(badge("Worker"))).toMatch(/widgets \(acme\/widgets\): Codex · gpt-5 · medium · AGENTS\.md acme\/other#1: pool claude · claudeAgent · opus · high · weighted \(2 members\) · user config/);
  });

  it("marks a slot error on its badge and keeps the message in the tooltip", async () => {
    const user = userEvent.setup();
    await setup({ models: vi.fn(async () => ({ ...MODELS, ticket: { source: "user", error: "no such pool: gone" } })) });
    await user.click(top("launch"));
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: error");
    expect(badge("Ticket")).toHaveAttribute("data-status", "error");
    expect(desc(badge("Ticket"))).toBe("Ticket launches Error: no such pool: gone Source: user config");
    expect(badge("Ticket")).toHaveTextContent(/^Ticket·error$/);
    expect(badge("Worker")).not.toHaveAttribute("data-status");
  });

  it("repaints both badges when Settings saves a model, with no reload", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const putModel = vi.fn(async () => {
      current = { ...MODELS, modelsRev: 2, worker: { mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "user" } };
      return JSON.parse(JSON.stringify(current));
    });
    await setup({ models: vi.fn(async () => current), putModel });
    await user.click(top("launch"));
    await user.click(within(drawer()).getByRole("button", { name: "Change the launch model in Settings" }));
    const sec = await screen.findByRole("region", { name: "Worker launches" });
    await user.click(within(sec).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(sec).getByLabelText("Instance"), "codex-1");
    await user.click(within(sec).getByRole("button", { name: "Save worker model" }));
    expect(putModel).toHaveBeenCalledWith("worker", { mode: "model", provider: "codex-1", model: "gpt-5" });
    await waitFor(() => expect(document.querySelector('[data-role="worker"]')).toHaveAccessibleName("Worker model: gpt-5 · medium"));
    expect(document.querySelector('[data-role="ticket"]')).toHaveAccessibleName("Ticket model: opus · high");
  });

  it("closes a hover-opened tooltip on Escape without closing the drawer, and shows one tooltip at a time", async () => {
    const user = userEvent.setup();
    await setup();
    await user.click(top("launch"));
    expect(issues()).toHaveFocus();
    await user.hover(badge("Worker"));
    expect(tipOf(badge("Worker"))).toBeVisible();
    await user.keyboard("{Escape}");
    expect(tipOf(badge("Worker"))).not.toBeVisible();
    expect(drawer()).toBeInTheDocument();
    expect(issues()).toHaveFocus();
    await user.unhover(badge("Worker"));

    act(() => badge("Ticket").focus());
    expect(tipOf(badge("Ticket"))).toBeVisible();
    await user.hover(badge("Worker"));
    expect(tipOf(badge("Worker"))).toBeVisible();
    expect(tipOf(badge("Ticket"))).not.toBeVisible();
    await user.unhover(badge("Worker"));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Launch tickets" })).toBeNull();
  });

  it("keeps a saved model on the badge when the refresh after the save fails", async () => {
    const user = userEvent.setup();
    let saved = false;
    const putModel = vi.fn(async () => {
      saved = true;
      return JSON.parse(JSON.stringify({ ...MODELS, modelsRev: 2, worker: { mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "user" } }));
    });
    const models = vi.fn(async () => {
      if (saved) throw new Error("down");
      return { ...MODELS, modelsRev: 1 };
    });
    await setup({ models, putModel });
    await user.click(top("launch"));
    await user.click(within(drawer()).getByRole("button", { name: "Change the launch model in Settings" }));
    const sec = await screen.findByRole("region", { name: "Worker launches" });
    await user.click(within(sec).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(sec).getByLabelText("Instance"), "codex-1");
    await user.click(within(sec).getByRole("button", { name: "Save worker model" }));
    await waitFor(() => expect(models.mock.calls.length).toBeGreaterThan(1));
    await waitFor(() => expect(document.querySelector('[data-role="worker"]')).toHaveAccessibleName("Worker model: gpt-5 · medium"));
  });

  it("drops a Launch tooltip when the drawer switches to Ask, so Escape closes the drawer", async () => {
    const user = userEvent.setup();
    await setup();
    await user.click(top("launch"));
    await user.hover(badge("Worker"));
    expect(tipOf(badge("Worker"))).toBeVisible();
    act(() => within(drawer()).getByRole("button", { name: "Ask", pressed: false }).focus());
    await user.keyboard("{Enter}");
    expect(drawer()).toHaveAccessibleName("Ask your agent");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: /Launch tickets|Ask your agent/ })).toBeNull();
  });
});

