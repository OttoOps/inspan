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
import { boardLayouts, boardState, card, newIssue } from "../test/fixtures";
import { choice, role as overrideRole, target } from "../test/launchOverrides";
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

  it("confirms a suggested project with its suggestion and launches nothing on dismissal", async () => {
    const user = userEvent.setup();
    const suggested = (line: string, n: number, token: string) => ({
      issue: line,
      ok: false,
      resolution: "clarify",
      question: `Jev suggests mobile for issue ${n}. Launch it there?`,
      options: [{ issue: `acme/mobile#${n}`, project: "p-mobile", title: "mobile" }],
      suggested: "jev",
      suggestion: token,
    });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [suggested("the mobile client one, issue 380", 380, "s-1"), suggested("the phone app, issue 7", 7, "s-2")] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/mobile#380", ok: true, label: "mobile#380", resolution: "ref" }] });
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(screen.getByRole("textbox", { name: "Issues to launch, one per line" }), "the mobile client one, issue 380\nthe phone app, issue 7");
    await user.click(go());
    expect(await within(drawer()).findByText("the mobile client one, issue 380: Jev suggests mobile for issue 380. Launch it there?")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Dismiss the phone app, issue 7" }));
    expect(launch).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "Launch acme/mobile#380 in mobile" }));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "acme/mobile#380", project: "p-mobile", suggestion: "s-1" }]);
    expect(launch).toHaveBeenCalledTimes(2);
    expect(await within(drawer()).findByText("Launched mobile#380 from the mobile client one, issue 380")).toBeInTheDocument();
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

  it("shows a local answer as answered from the board, with no thread, and settles it", async () => {
    const user = userEvent.setup();
    const asks: BoardState["asks"] = [
      { id: "a3", question: "What needs me?", status: "answered", thread: "", link: null, answer: "Nothing waits on you.", local: { intent: "needsMe", provider: "typesafe" } },
    ];
    const { api } = await setup({}, { asks });
    await user.click(top("ask"));
    const first = within(screen.getByRole("list", { name: "Answers" })).getAllByRole("listitem")[0]!;
    expect(first).toHaveTextContent("Nothing waits on you.");
    expect(first).toHaveTextContent("answered");
    expect(within(first).getByText("from the board")).toHaveAttribute("title", "Answered from the board's data, with no thread");
    expect(within(first).queryByRole("link", { name: /Open thread for the question/ })).toBeNull();
    await user.click(within(first).getByRole("button", { name: 'Settle the question "What needs me?"' }));
    expect(api.settleAsk).toHaveBeenCalledWith("a3", true);
  });

  it("draws a card raised in the same second as a local answer as a live chip", async () => {
    const user = userEvent.setup();
    const at = "2026-12-01T10:00:00Z";
    const asks: BoardState["asks"] = [
      { id: "a4", question: "What needs me?", status: "answered", thread: "", link: null, at, answeredAt: at, answer: "1. [[card:b7]] widgets#12", local: { intent: "needsMe", provider: "typesafe" } },
      { id: "a5", question: "What is open?", status: "answered", at, answeredAt: at, answer: "Thread says [[card:b7]]" },
    ];
    await setup({}, { asks, cards: [card({ id: "b7", at })] });
    await user.click(top("ask"));
    const items = within(screen.getByRole("list", { name: "Answers" })).getAllByRole("listitem");
    const local = items.find((li) => li.textContent?.includes("What needs me?"))!;
    const thread = items.find((li) => li.textContent?.includes("What is open?"))!;
    expect(within(local).getByRole("button", { name: "Go to card b7 for widgets#12" })).toBeInTheDocument();
    expect(within(thread).queryByRole("button", { name: /Go to card b7/ })).toBeNull();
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
    const first = within(drawer()).getByRole("button", { name: "Launch", pressed: true });
    first.focus();
    await user.tab({ shift: true });
    expect(within(drawer()).getByRole("button", { name: "This launch only" })).toHaveFocus();
    await user.tab();
    expect(first).toHaveFocus();
    within(drawer()).getByRole("heading", { name: "Launch tickets", level: 2 }).focus();
    await user.tab({ shift: true });
    expect(within(drawer()).getByRole("button", { name: "This launch only" })).toHaveFocus();
  });

  it("adds an offered report to the launch and takes it off again, and starts neither", async () => {
    const user = userEvent.setup();
    const { api } = await setup({}, { newIssues: [newIssue("n1", "acme/api", 9, { title: "Login loops" }), newIssue("n2", "acme/api", 10, { title: "Slow search" })] });
    await user.click(top("launch"));
    await user.click(within(drawer()).getByRole("button", { name: /^Add api#9, Login loops\b.*, to this launch$/ }));
    expect(issues()).toHaveValue("acme/api#9");
    const list = within(drawer()).getByRole("list", { name: "This launch" });
    expect(list).toHaveTextContent("Login loops");
    expect(list).toHaveTextContent("Starts now");
    expect(within(drawer()).getByRole("button", { name: /^Add api#10, Slow search\b.*, to this launch$/ })).toHaveFocus();
    await user.click(within(list).getByRole("button", { name: "Take acme/api#9 off this launch" }));
    expect(issues()).toHaveValue("");
    expect(within(drawer()).getByRole("button", { name: /^Add api#9, Login loops\b.*, to this launch$/ })).toBeInTheDocument();
    expect(api.launch).not.toHaveBeenCalled();
  });

  it("puts a starting question in the box without asking it", async () => {
    const user = userEvent.setup();
    const { api } = await setup();
    await user.click(top("ask"));
    await user.click(within(drawer()).getByRole("button", { name: /^What needs me\?/ }));
    expect(document.getElementById("question")).toHaveValue("What needs me?");
    expect(api.ask).not.toHaveBeenCalled();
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
    const worker = overrideRole(choice({ mode: "pool", pool: "claude" }));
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
      const ticket = { ...overrideRole(), [key]: value };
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
    await user.click(within(sec).getByRole("button", { name: "Change" }));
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
    await user.click(within(sec).getByRole("button", { name: "Change" }));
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


const SETTINGS_WRITES = ["putModel", "clearModel", "saveSettings", "putWorkflowSlot", "clearWorkflowSlot", "putRepoOverride", "clearRepoOverride", "putWorkflowTier", "clearWorkflowTier", "putRepoRole", "clearRepoRole", "putRepoModel", "clearRepoModel", "putProjectModel", "clearProjectModel"] as const;
const noSettingsWrites = (api: BoardApi) => {
  for (const k of SETTINGS_WRITES) expect(api[k], k).not.toHaveBeenCalled();
};
const onceBtn = () => within(drawer()).getByRole("button", { name: "This launch only" });
const editor = () => within(drawer()).getByRole("group", { name: "This launch only" });
const role = (name: "Ticket" | "Worker") => within(editor()).getByRole("button", { name: new RegExp(`^${name}`) });
const scope = () => document.getElementById("launch-once-scope");
const launched = (results: LaunchResults["results"]) => vi.fn<BoardApi["launch"]>(async () => ({ results }));
const ok4 = { issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref" };

describe("This launch only", () => {
  it("launches one ticket with a Ticket pool by keyboard, then forgets it", async () => {
    const user = userEvent.setup();
    const launch = launched([{ ...ok4, instanceId: "claude-2", model: "opus", modelSource: "launch", pool: "claude" }]);
    const { api } = await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    expect(onceBtn()).toHaveAttribute("aria-expanded", "false");
    expect(within(drawer()).queryByRole("group", { name: "This launch only" })).toBeNull();
    act(() => onceBtn().focus());
    await user.keyboard("{Enter}");
    expect(onceBtn()).toHaveAttribute("aria-expanded", "true");
    expect(role("Ticket")).toHaveAttribute("aria-pressed", "true");
    expect(within(editor()).getByRole("button", { name: "Inherit" })).toHaveAttribute("aria-pressed", "true");
    expect(within(editor()).getByText("Uses the usual ticket model for each issue: opus · high.")).toBeInTheDocument();
    await user.tab();
    expect(within(editor()).getByRole("button", { name: "Done" })).toHaveFocus();
    act(() => within(editor()).getByRole("button", { name: "Pool" }).focus());
    await user.keyboard(" ");
    expect(within(editor()).getByRole("button", { name: "Pool" })).toHaveAttribute("aria-pressed", "true");
    expect(within(editor()).getByLabelText("Ticket pool")).toHaveValue("claude");
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: pool claude, this launch only");
    expect(badge("Ticket")).toHaveAttribute("data-temp", "true");
    expect(desc(badge("Ticket"))).toBe(
      "Ticket launches This launch only Mode: pool claude claudeAgent · opus · high · weighted (2 members) Instead of: opus · high Saved settings stay as they are",
    );
    expect(badge("Worker")).toHaveAccessibleName("Worker model: pool claude");
    expect(badge("Worker")).not.toHaveAttribute("data-temp");
    expect(scope()).toHaveTextContent("This launch only: Ticket. Saved settings stay as they are.");
    expect(go()).toHaveAccessibleDescription("This launch only: Ticket. Saved settings stay as they are.");
    expect(within(editor()).getByText("Launches with Ticket: pool claude (this launch only) · Worker: pool claude (inherited)")).toBeInTheDocument();
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4"], { ticket: { mode: "pool", pool: "claude" } });
    expect(await within(drawer()).findByText("Launched widgets#4 (claude-2 · opus, this launch only)")).toBeInTheDocument();
    expect(issues()).toHaveValue("");
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus · high");
    expect(badge("Ticket")).not.toHaveAttribute("data-temp");
    expect(onceBtn()).toHaveAttribute("aria-expanded", "false");
    expect(scope()).toBeNull();
    noSettingsWrites(api);
  });

  it("launches with a Worker model, instance and effort for this launch only", async () => {
    const user = userEvent.setup();
    const launch = launched([ok4]);
    const { api } = await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    expect(badge("Worker")).toHaveAccessibleName("Worker model: opus · high, this launch only");
    await user.selectOptions(within(editor()).getByLabelText("Worker instance"), "codex-1");
    expect(within(editor()).getByLabelText("Worker model")).toHaveValue("gpt-5");
    await user.selectOptions(within(editor()).getByLabelText("Worker effort"), "medium");
    expect(badge("Worker")).toHaveAccessibleName("Worker model: gpt-5 · medium, this launch only");
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus · high");
    expect(role("Worker")).toHaveAccessibleName("Worker, changed for this launch");
    expect(role("Ticket")).toHaveAccessibleName("Ticket");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4"], { worker: { mode: "model", provider: "codex-1", model: "gpt-5", effort: "medium" } });
    noSettingsWrites(api);
  });

  it("sets both roles, resets each one on its own, and keeps the other", async () => {
    const user = userEvent.setup();
    const launch = launched([ok4]);
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Worker instance"), "codex-1");
    expect(scope()).toHaveTextContent("This launch only: Ticket and Worker.");
    expect(within(editor()).getByText("Launches with Ticket: Claude · opus · high (this launch only) · Worker: Codex · gpt-5 · default effort (this launch only)")).toBeInTheDocument();
    await user.click(role("Ticket"));
    await user.click(within(editor()).getByRole("button", { name: "Reset Ticket" }));
    expect(within(editor()).getByRole("button", { name: "Inherit" })).toHaveFocus();
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus · high");
    expect(badge("Ticket")).not.toHaveAttribute("data-temp");
    expect(within(editor()).getByRole("button", { name: "Reset Ticket" })).toBeDisabled();
    expect(badge("Worker")).toHaveAccessibleName("Worker model: gpt-5, this launch only");
    expect(scope()).toHaveTextContent("This launch only: Worker.");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4"], { worker: { mode: "model", provider: "codex-1", model: "gpt-5" } });
  });

  it("states a batch's scope and keeps the mixed summary of an inherited role", async () => {
    const user = userEvent.setup();
    const workerRepoOverrides = [{ projectId: "p-widgets", title: "widgets", repo: "acme/widgets", mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "AGENTS.md" }];
    const launch = launched([ok4, { issue: "acme/other#1", ok: true, label: "other#1", resolution: "ref" }]);
    await setup({ launch, models: vi.fn(async () => ({ ...MODELS, workerRepoOverrides })) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4{Enter}acme/other#1");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    expect(scope()).toHaveTextContent("This launch only, for all 2 issues: Ticket. Saved settings stay as they are.");
    expect(desc(badge("Ticket"))).toMatch(/^Ticket launches This launch only, for all 2 issues Mode: pool claude /);
    expect(badge("Worker")).toHaveAccessibleName("Worker model: mixed");
    expect(desc(badge("Worker"))).toMatch(/Mixed: these issues launch with different models/);
    expect(within(editor()).getByText("Launches with Ticket: pool claude (this launch only) · Worker: mixed (inherited)")).toBeInTheDocument();
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4", "acme/other#1"], { ticket: { mode: "pool", pool: "claude" } });
  });

  it("answers a clarifying question with the pair its line was launched with, after the editor is reset", async () => {
    const user = userEvent.setup();
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({
        results: [{ issue: "widgets issue 4", ok: false, resolution: "clarify", question: "Which project?", options: [{ issue: "acme/widgets#4", project: "p-widgets", title: "widgets" }] }],
      })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#4", ok: true, label: "widgets#4", resolution: "ref" }] });
    const { api } = await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "widgets issue 4");
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await user.click(go());
    expect(launch).toHaveBeenLastCalledWith(["widgets issue 4"], { worker: { mode: "pool", pool: "claude" } });
    expect(await within(drawer()).findByText("widgets issue 4: Which project?")).toBeInTheDocument();
    expect(badge("Worker")).not.toHaveAttribute("data-temp");
    await user.click(screen.getByRole("button", { name: "Launch acme/widgets#4 in widgets" }));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "acme/widgets#4", project: "p-widgets", modelOverrides: { worker: { mode: "pool", pool: "claude" } } }]);
    expect(await within(drawer()).findByText("Launched widgets#4 from widgets issue 4")).toBeInTheDocument();
    noSettingsWrites(api);
  });

  it("keeps a line's pair through delayed resolution and an answer in your own words", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 }] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#9", ok: true, label: "widgets#9", resolution: "shorthand", resolved: "acme/widgets#9" }] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>().mockResolvedValue({ results: [{ issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?" }] });
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    fireEvent.change(issues(), { target: { value: "fix the docs" } });
    fireEvent.click(onceBtn());
    fireEvent.click(within(editor()).getByRole("button", { name: "Specific model" }));
    fireEvent.change(within(editor()).getByLabelText("Ticket instance"), { target: { value: "codex-1" } });
    await act(async () => fireEvent.submit(document.getElementById("launch")!));
    const pair = { ticket: { mode: "model", provider: "codex-1", model: "gpt-5" } };
    expect(launch).toHaveBeenLastCalledWith(["fix the docs"], pair);
    expect(screen.getByText("Resolving fix the docs with the board model...")).toBeInTheDocument();
    expect(badge("Ticket")).not.toHaveAttribute("data-temp");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(within(drawer()).getByText("fix the docs: Which docs?")).toBeInTheDocument();
    fireEvent.change(screen.getByRole("textbox", { name: "Answer for fix the docs" }), { target: { value: "the widgets ones" } });
    await act(async () => fireEvent.click(within(drawer()).getByRole("button", { name: "Send the answer for fix the docs" })));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "fix the docs", answer: "the widgets ones", modelOverrides: pair }]);
  });

  it("drops every temporary choice when the drawer closes, and launches the next time with saved settings", async () => {
    const user = userEvent.setup();
    const launch = launched([ok4]);
    const { api } = await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await user.keyboard("{Escape}");
    expect(within(drawer()).queryByRole("group", { name: "This launch only" })).toBeNull();
    expect(onceBtn()).toHaveFocus();
    expect(badge("Ticket")).toHaveAttribute("data-temp", "true");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Launch tickets" })).toBeNull();
    await user.keyboard("l");
    expect(issues()).toHaveValue("acme/widgets#4");
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus · high");
    expect(badge("Ticket")).not.toHaveAttribute("data-temp");
    expect(onceBtn()).toHaveAttribute("aria-expanded", "false");
    expect(scope()).toBeNull();
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4"]);
    noSettingsWrites(api);
  });

  it("refuses to launch with an explicit choice that is no longer available, and never swaps in another", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const launch = launched([ok4]);
    const { store } = await setup({ launch, models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Worker instance"), "codex-1");
    await user.click(within(editor()).getByRole("button", { name: "Done" }));
    current = { ...MODELS, modelsRev: 2, providers: [MODELS.providers![0]!] };
    await act(async () => store.refreshModels());
    expect(badge("Worker")).toHaveAccessibleName("Worker model: unavailable, this launch only");
    expect(badge("Worker")).toHaveAttribute("data-status", "error");
    expect(desc(badge("Worker"))).toMatch(/Unavailable: instance Codex is not available/);
    await user.click(go());
    expect(launch).not.toHaveBeenCalled();
    expect(within(drawer()).getByText("Worker for this launch is unavailable: instance Codex is not available. Pick another or reset it before launching.")).toBeInTheDocument();
    expect(role("Worker")).toHaveAttribute("aria-pressed", "true");
    expect(within(editor()).getByLabelText("Worker instance")).toHaveValue("codex-1");
    expect(within(within(editor()).getByLabelText("Worker instance")).getByRole("option", { name: "Codex (unavailable)" })).toBeInTheDocument();
    expect(within(editor()).getByLabelText("Worker model")).toHaveValue("gpt-5");
    await user.click(within(editor()).getByRole("button", { name: "Reset Worker" }));
    expect(within(drawer()).queryByText(/Worker for this launch is unavailable/)).toBeNull();
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4"]);
  });

  const signedOut: ModelsData = {
    ...MODELS,
    modelsRev: 2,
    providers: [MODELS.providers![0]!, { ...MODELS.providers![1]!, launchProblem: "Provider is not authenticated." }],
  };

  it("marks an instance that cannot launch, says why, and starts on one that can", async () => {
    const user = userEvent.setup();
    const saved = { mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "user" };
    await setup({ models: vi.fn(async () => ({ ...signedOut, ticket: saved })) });
    await user.click(top("launch"));
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    const instance = within(editor()).getByLabelText("Ticket instance");
    expect(instance).toHaveValue("claude-1");
    expect(within(instance).getByRole("option", { name: "Codex (unavailable)" })).toBeDisabled();
    expect(within(instance).getByRole("option", { name: "Claude" })).toBeEnabled();
    expect(instance).toHaveAccessibleDescription("Codex cannot launch now: Provider is not authenticated.");
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: opus, this launch only");
  });

  it("checks the models again before it refuses a choice that cannot launch, and launches once it can", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const launch = launched([ok4]);
    const { store } = await setup({ launch, models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Ticket instance"), "codex-1");
    current = signedOut;
    await act(async () => store.refreshModels());
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: unavailable, this launch only");
    await user.click(go());
    const refused = "Ticket for this launch is unavailable: instance Codex cannot launch now: Provider is not authenticated. Pick another or reset it before launching.";
    expect(await within(drawer()).findByText(refused)).toBeInTheDocument();
    expect(launch).not.toHaveBeenCalled();
    expect(within(editor()).getByLabelText("Ticket instance")).toHaveValue("codex-1");
    current = { ...MODELS, modelsRev: 3 };
    await user.click(go());
    await waitFor(() => expect(launch).toHaveBeenCalledWith(["acme/widgets#4"], { ticket: { mode: "model", provider: "codex-1", model: "gpt-5" } }));
    expect(within(drawer()).queryByText(refused)).toBeNull();
  });

  it("waits for a refresh still running before it sends a choice, and refuses one it marks", async () => {
    const user = userEvent.setup();
    let answer: (d: ModelsData) => void = () => {};
    let models: () => Promise<ModelsData> = async () => MODELS;
    const launch = launched([ok4]);
    await setup({ launch, models: vi.fn(() => models()) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    models = () => new Promise((r) => (answer = r));
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Ticket instance"), "codex-1");
    await user.click(go());
    expect(go()).toHaveTextContent("Checking models...");
    expect(launch).not.toHaveBeenCalled();
    await act(async () => answer(signedOut));
    expect(within(drawer()).getByText(/^Ticket for this launch is unavailable: instance Codex cannot launch now/)).toBeInTheDocument();
    expect(launch).not.toHaveBeenCalled();
  });

  it("keeps refusing a choice when the check cannot read T3's lists", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const launch = launched([ok4]);
    const { store } = await setup({ launch, models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Worker instance"), "codex-1");
    current = signedOut;
    await act(async () => store.refreshModels());
    current = { ...MODELS, modelsRev: 3, providers: [], capabilitiesError: "T3 down" };
    const refused = /^Worker for this launch is unavailable: instance Codex cannot launch now: Provider is not authenticated\. Pick another/;
    await user.click(go());
    expect(await within(drawer()).findByText(refused)).toBeInTheDocument();
    await user.click(go());
    await waitFor(() => expect(go()).toHaveTextContent(/^Launch$/));
    expect(within(drawer()).getByText(refused)).toBeInTheDocument();
    expect(badge("Worker")).toHaveAccessibleName("Worker model: unavailable, this launch only");
    expect(launch).not.toHaveBeenCalled();
  });

  it("leaves an untouched start on an instance a late refresh marks, and says why", async () => {
    const user = userEvent.setup();
    const saved = { ...MODELS, ticket: { mode: "model", instanceId: "codex-1", model: "gpt-5", effort: "medium", source: "user" } };
    let answer: (d: ModelsData) => void = () => {};
    let models: () => Promise<ModelsData> = async () => saved;
    await setup({ models: vi.fn(() => models()) });
    await user.click(top("launch"));
    models = () => new Promise((r) => (answer = r));
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    const instance = within(editor()).getByLabelText("Ticket instance");
    expect(instance).toHaveValue("codex-1");
    await act(async () => answer({ ...signedOut, ticket: saved.ticket }));
    expect(instance).toHaveValue("codex-1");
    expect(within(instance).getByRole("option", { name: "Codex (unavailable)" })).toBeDisabled();
    expect(within(editor()).getByText("Unavailable: instance Codex cannot launch now: Provider is not authenticated. Pick another or reset Ticket.")).toBeInTheDocument();
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: unavailable, this launch only");
  });

  it("keeps the last readable instances in the picker while T3's lists cannot be read", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const { store } = await setup({ models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Worker instance"), "codex-1");
    current = { ...MODELS, modelsRev: 3, providers: [], capabilitiesError: "T3 down" };
    await act(async () => store.refreshModels());
    const instance = within(editor()).getByLabelText("Worker instance");
    expect(instance).toHaveValue("codex-1");
    expect(within(instance).getByRole("option", { name: "Codex" })).toBeEnabled();
    expect(within(instance).getByRole("option", { name: "Claude" })).toBeEnabled();
    expect(within(editor()).getByLabelText("Worker model")).toHaveValue("gpt-5");
    expect(badge("Worker")).not.toHaveAccessibleName(/unavailable/);
  });

  it("launches nothing when the issues or the choices change while the models are checked", async () => {
    const user = userEvent.setup();
    let models: () => Promise<ModelsData> = async () => MODELS;
    const launch = launched([ok4]);
    const { store } = await setup({ launch, models: vi.fn(() => models()) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Ticket instance"), "codex-1");
    for (const change of [() => user.type(issues(), "2"), () => user.click(within(editor()).getByRole("button", { name: "Pool" }))]) {
      models = async () => signedOut;
      await act(async () => store.refreshModels());
      let answer: (d: ModelsData) => void = () => {};
      models = () => new Promise((r) => (answer = r));
      await user.click(go());
      expect(go()).toHaveTextContent("Checking models...");
      await change();
      await act(async () => answer(signedOut));
      expect(within(drawer()).getByText("The launch changed while its models were checked, so nothing launched. Press Launch to send it.")).toBeInTheDocument();
      expect(document.getElementById("launch-once-err")).toBeNull();
      expect(launch).not.toHaveBeenCalled();
    }
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#42"], { ticket: { mode: "pool", pool: "claude" } });
  });

  it("checks the models again before it refuses a clarifying answer", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const launch = launched([{ issue: "widgets issue 4", ok: false, resolution: "clarify", question: "Which project?", options: [{ issue: "acme/widgets#4", project: "p-widgets", title: "widgets" }] }]);
    const { store } = await setup({ launch, models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.type(issues(), "widgets issue 4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Ticket instance"), "codex-1");
    await user.click(go());
    const pick = await screen.findByRole("button", { name: "Launch acme/widgets#4 in widgets" });
    current = signedOut;
    await act(async () => store.refreshModels());
    await user.click(pick);
    expect(await within(drawer()).findByText(/^Ticket for this launch is unavailable: instance Codex cannot launch now: Provider is not authenticated\. Send the line again/)).toBeInTheDocument();
    expect(launch).toHaveBeenCalledTimes(1);
    current = { ...MODELS, modelsRev: 3 };
    await user.click(pick);
    await waitFor(() => expect(launch).toHaveBeenCalledTimes(2));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "acme/widgets#4", project: "p-widgets", modelOverrides: { ticket: { mode: "model", provider: "codex-1", model: "gpt-5" } } }]);
  });

  it("refuses a clarifying answer whose pair is no longer available", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const launch = launched([{ issue: "widgets issue 4", ok: false, resolution: "clarify", question: "Which project?", options: [{ issue: "acme/widgets#4", project: "p-widgets", title: "widgets" }] }]);
    const { store } = await setup({ launch, models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.type(issues(), "widgets issue 4");
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await user.click(go());
    expect(await within(drawer()).findByText("widgets issue 4: Which project?")).toBeInTheDocument();
    current = { ...MODELS, modelsRev: 2, pools: [] };
    await act(async () => store.refreshModels());
    await user.click(screen.getByRole("button", { name: "Launch acme/widgets#4 in widgets" }));
    expect(launch).toHaveBeenCalledTimes(1);
    expect(within(drawer()).getByText("Worker for this launch is unavailable: pool claude is not configured. Send the line again from the box with another choice.")).toBeInTheDocument();
  });

  it("forgets a launch's choices when its box was edited while it was in flight", async () => {
    const user = userEvent.setup();
    let done: (v: Awaited<ReturnType<BoardApi["launch"]>>) => void = () => {};
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockImplementationOnce(() => new Promise((r) => (done = r)))
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#5", ok: true, label: "widgets#5", resolution: "ref" }] });
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await user.click(go());
    await user.clear(issues());
    await user.type(issues(), "acme/widgets#5");
    await act(async () => done({ results: [ok4] }));
    expect(issues()).toHaveValue("acme/widgets#5");
    expect(badge("Ticket")).not.toHaveAttribute("data-temp");
    await user.click(go());
    expect(launch).toHaveBeenLastCalledWith(["acme/widgets#5"]);
  });

  it("lets an effort a refresh removed go back to the model's default, keeping the instance and model", async () => {
    const user = userEvent.setup();
    let current: ModelsData = MODELS;
    const launch = launched([ok4]);
    const { store } = await setup({ launch, models: vi.fn(async () => current) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(role("Worker"));
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Worker instance"), "codex-1");
    await user.selectOptions(within(editor()).getByLabelText("Worker effort"), "medium");
    current = { ...MODELS, modelsRev: 2, providers: [MODELS.providers![0]!, { id: "codex-1", models: [{ id: "gpt-5", efforts: [] }] }] };
    await act(async () => store.refreshModels());
    expect(badge("Worker")).toHaveAccessibleName("Worker model: unavailable, this launch only");
    await user.selectOptions(within(editor()).getByLabelText("Worker effort"), "Default");
    expect(badge("Worker")).toHaveAccessibleName("Worker model: gpt-5, this launch only");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["acme/widgets#4"], { worker: { mode: "model", provider: "codex-1", model: "gpt-5" } });
  });

  it("says which issues have no known inherited model yet", async () => {
    const user = userEvent.setup();
    await setup({ launch: launched([ok4]) });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4\nfix the flaky login test");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    expect(within(editor()).getByText("fix the flaky login test: needs a project before its model is known.")).toBeInTheDocument();
  });

  it("keeps a choice made after reopening the drawer when an earlier launch answers late", async () => {
    const user = userEvent.setup();
    let done: (v: Awaited<ReturnType<BoardApi["launch"]>>) => void = () => {};
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockImplementationOnce(() => new Promise((r) => (done = r)))
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#5", ok: true, label: "widgets#5", resolution: "ref" }] });
    await setup({ launch });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await user.click(go());
    await user.click(screen.getByRole("button", { name: "Close Launch and Ask" }));
    await user.click(top("launch"));
    await user.clear(issues());
    await user.type(issues(), "acme/widgets#5");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await act(async () => done({ results: [ok4] }));
    expect(await within(drawer()).findByText(/^Launched widgets#4/)).toBeInTheDocument();
    expect(badge("Ticket")).toHaveAttribute("data-temp", "true");
    await user.click(go());
    expect(launch).toHaveBeenLastCalledWith(["acme/widgets#5"], { ticket: { mode: "pool", pool: "claude" } });
  });

  it("shows a refused explicit Ticket as a failure and keeps the choice to change", async () => {
    const user = userEvent.setup();
    const models = vi.fn(async () => MODELS);
    const launch = launched([{ issue: "acme/widgets#4", ok: false, error: "models.ticket for this launch: instance codex-1 cannot run gpt-5.", card: "b9", resolution: "ref" }]);
    await setup({ launch, models });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Specific model" }));
    await user.selectOptions(within(editor()).getByLabelText("Ticket instance"), "codex-1");
    const before = models.mock.calls.length;
    await user.click(go());
    const out = await screen.findByRole("list", { name: "Launch results" });
    expect(out).toHaveTextContent("acme/widgets#4: models.ticket for this launch: instance codex-1 cannot run gpt-5 (card b9)");
    expect(within(out).queryAllByRole("button")).toEqual([]);
    expect(issues()).toHaveValue("acme/widgets#4");
    expect(badge("Ticket")).toHaveAccessibleName("Ticket model: gpt-5, this launch only");
    await waitFor(() => expect(models.mock.calls.length).toBeGreaterThan(before));
  });

  it("reports an unconfirmed launch as sent, not as resolving", async () => {
    const user = userEvent.setup();
    const launchStatus = vi.fn<BoardApi["launchStatus"]>();
    const launch = launched([
      { issue: "acme/widgets#4", ok: false, pending: true, label: "widgets#4", clientRequestId: "req-1", error: "T3 did not confirm launching widgets#4 (timed out); inspan keeps it and resends the same launch request until T3 answers, so it launches at most once" },
    ]);
    await setup({ launch, launchStatus });
    await user.click(top("launch"));
    await user.type(issues(), "acme/widgets#4");
    await user.click(go());
    const out = await screen.findByRole("list", { name: "Launch results" });
    expect(out).toHaveTextContent("widgets#4: T3 did not confirm launching widgets#4 (timed out); inspan keeps it");
    expect(out).not.toHaveTextContent("Resolving");
    expect(launchStatus).not.toHaveBeenCalled();
    expect(issues()).toHaveValue("");
  });

  it("leaves Ask alone while a launch has temporary choices", async () => {
    const user = userEvent.setup();
    const ask = vi.fn(async () => ({ id: "a9" }));
    await setup({ ask });
    await user.click(top("launch"));
    await user.click(onceBtn());
    await user.click(within(editor()).getByRole("button", { name: "Pool" }));
    await user.click(within(drawer()).getByRole("button", { name: "Ask", pressed: false }));
    expect(drawer().querySelector('[data-model="ask"]')).toHaveTextContent("Ask: Claude · sonnet (board setting)");
    await user.type(screen.getByRole("textbox", { name: "Question about the board, or work to launch in a project" }), "Why?{Enter}");
    expect(ask).toHaveBeenCalledWith("Why?");
  });
});

describe("Overlapping launches", () => {
  const pair = { ticket: { mode: "pool", pool: "claude" } };
  const heads = () => [...document.querySelectorAll("#launch-out li.oh")].map((el) => el.textContent);
  const lines = () => [...document.querySelectorAll("#launch-out li")].map((el) => (el.classList.contains("oh") ? `# ${el.textContent}` : (el.getAttribute("data-line") ?? el.textContent)));
  const submit = (text: string) => {
    fireEvent.change(issues(), { target: { value: text } });
    return act(async () => fireEvent.submit(document.getElementById("launch")!));
  };
  const withPool = () => {
    fireEvent.click(onceBtn());
    fireEvent.click(within(editor()).getByRole("button", { name: "Pool" }));
  };

  it("keeps an earlier launch's resolving and unanswered lines, their pairs and their polls when a second launch starts", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({
        results: [
          { issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 },
          { issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?", options: [{ issue: "acme/widgets#9", project: "p-widgets", title: "widgets" }] },
          ok4,
        ],
      })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#5", ok: true, label: "widgets#5", resolution: "ref" }] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#9", ok: true, label: "widgets#9", resolution: "ref" }] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/docs#2", ok: true, label: "docs#2", resolution: "shorthand", resolved: "acme/docs#2" }] });
    let resolved = false;
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () =>
      resolved
        ? { results: [{ issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?" }] }
        : { results: [{ issue: "fix the docs", ok: false, pending: true, resolve: "l3", slot: 0 }] },
    );
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    fireEvent.change(issues(), { target: { value: "fix the docs\nwidgets issue 9\nacme/widgets#4" } });
    withPool();
    await act(async () => fireEvent.submit(document.getElementById("launch")!));
    expect(launch).toHaveBeenLastCalledWith(["fix the docs", "widgets issue 9", "acme/widgets#4"], pair);
    expect(lines()).toEqual(["# Launch results", "fix the docs", "widgets issue 9", "Launched widgets#4"]);

    await submit("acme/widgets#5");
    expect(launch).toHaveBeenLastCalledWith(["acme/widgets#5"]);
    expect(lines()).toEqual(["# Launch results", "Launched widgets#5", "# Earlier launches", "fix the docs", "widgets issue 9"]);
    expect(screen.getByText("Resolving fix the docs with the board model...")).toBeInTheDocument();

    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(launchStatus).toHaveBeenCalledWith("l3");
    resolved = true;
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(within(drawer()).getByText("fix the docs: Which docs?")).toBeInTheDocument();
    expect(heads()).toEqual(["Launch results", "Earlier launches"]);

    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Launch acme/widgets#9 in widgets" })));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "acme/widgets#9", project: "p-widgets", modelOverrides: pair }]);
    fireEvent.change(screen.getByRole("textbox", { name: "Answer for fix the docs" }), { target: { value: "the acme docs" } });
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Send the answer for fix the docs" })));
    expect(launch).toHaveBeenLastCalledWith([{ issue: "fix the docs", answer: "the acme docs", modelOverrides: pair }]);
    expect(lines()).toEqual(["# Launch results", "Launched widgets#5", "# Earlier launches", "Launched docs#2 from fix the docs", "Launched widgets#9 from widgets issue 9"]);

    const calls = launchStatus.mock.calls.length;
    await act(async () => vi.advanceTimersByTimeAsync(6000));
    expect(launchStatus).toHaveBeenCalledTimes(calls);
  });

  it("drops an earlier launch's settled lines, and shows one heading each", async () => {
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [ok4, { issue: "acme/widgets#5", ok: false, error: "already running", resolution: "ref" }, { issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?" }] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#6", ok: true, label: "widgets#6", resolution: "ref" }] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/widgets#7", ok: true, label: "widgets#7", resolution: "ref" }] });
    await setup({ launch });
    fireEvent.click(top("launch"));
    await submit("acme/widgets#4\nacme/widgets#5\nwidgets issue 9");
    await submit("acme/widgets#6");
    expect(lines()).toEqual(["# Launch results", "Launched widgets#6", "# Earlier launches", "widgets issue 9"]);
    await submit("acme/widgets#7");
    expect(lines()).toEqual(["# Launch results", "Launched widgets#7", "# Earlier launches", "widgets issue 9"]);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss widgets issue 9" }));
    expect(lines()).toEqual(["# Launch results", "Launched widgets#7"]);
  });

  it("stops polling a resolving line once it is dismissed, and leaves the other launch's poll running", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 }] })
      .mockResolvedValueOnce({ results: [{ issue: "the login bug", ok: false, pending: true, resolution: "model", resolve: "l4", slot: 0 }] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async (id) => ({ results: [{ issue: id === "l3" ? "fix the docs" : "the login bug", ok: false, pending: true, resolve: id, slot: 0 }] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await submit("the login bug");
    expect(lines()).toEqual(["# Launch results", "the login bug", "# Earlier launches", "fix the docs"]);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(launchStatus.mock.calls.map(([id]) => id).sort()).toEqual(["l3", "l4"]);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss fix the docs" }));
    expect(lines()).toEqual(["# Launch results", "the login bug"]);
    launchStatus.mockClear();
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(launchStatus.mock.calls.map(([id]) => id)).toEqual(["l4", "l4"]);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss the login bug" }));
    expect(document.getElementById("launch-out")).toBeNull();
    launchStatus.mockClear();
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(launchStatus).not.toHaveBeenCalled();
  });

  it("follows a resubmitted batch's reused resolver with one row and one poll", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = { issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 };
    let answer: (v: LaunchResults) => void = () => {};
    const launchStatus = vi
      .fn<BoardApi["launchStatus"]>()
      .mockImplementationOnce(() => new Promise((r) => (answer = r)))
      .mockResolvedValue({ results: [wait] });
    await setup({ launch: launched([wait]), launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(launchStatus).toHaveBeenCalledTimes(1);
    await submit("fix the docs");
    expect(lines()).toEqual(["# Launch results", "fix the docs"]);
    await act(async () => answer({ results: [wait] }));
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(launchStatus).toHaveBeenCalledTimes(2);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss fix the docs" }));
    await act(async () => vi.advanceTimersByTimeAsync(6000));
    expect(launchStatus).toHaveBeenCalledTimes(2);
  });

  it("merges a row whose resolver handle T3 renamed with the resent line, and stops the old handle's poll", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = (resolve: string) => ({ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve, slot: 0 });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [wait("inspan-launch-resolve-a1")] })
      .mockResolvedValueOnce({ results: [wait("l7")] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [wait("l7")] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await submit("fix the docs");
    expect(lines()).toEqual(["# Launch results", "fix the docs", "# Earlier launches", "fix the docs"]);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(lines()).toEqual(["# Launch results", "fix the docs"]);
    launchStatus.mockClear();
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(launchStatus.mock.calls.map(([id]) => id)).toEqual(["l7", "l7"]);
  });

  it("starts no second status request when a line is dismissed and resent while its request is in flight", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = { issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 };
    let answer: (v: LaunchResults) => void = () => {};
    const launchStatus = vi
      .fn<BoardApi["launchStatus"]>()
      .mockImplementationOnce(() => new Promise((r) => (answer = r)))
      .mockResolvedValue({ results: [wait] });
    await setup({ launch: launched([wait]), launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    fireEvent.click(screen.getByRole("button", { name: "Dismiss fix the docs" }));
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(launchStatus).toHaveBeenCalledTimes(1);
    await act(async () => answer({ results: [wait] }));
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(launchStatus).toHaveBeenCalledTimes(2);
    expect(lines()).toEqual(["# Launch results", "fix the docs"]);
  });

  it("keeps an earlier batch's line when a different batch sends the same line with the same pair", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = (issue: string, resolve: string, slot: number) => ({ issue, ok: false, pending: true, resolution: "model", resolve, slot });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [wait("fix the docs", "l3", 0), wait("the login bug", "l3", 1)] })
      .mockResolvedValueOnce({ results: [wait("fix the docs", "l4", 0)] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async (id) =>
      id === "l3" ? { results: [{ issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l3", slot: 0 }, wait("the login bug", "l3", 1)] } : { results: [wait("fix the docs", "l4", 0)] },
    );
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs\nthe login bug");
    await submit("fix the docs");
    expect(lines()).toEqual(["# Launch results", "fix the docs", "# Earlier launches", "fix the docs", "the login bug"]);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(within(drawer()).getByText("fix the docs: Which docs?")).toBeInTheDocument();
    expect(screen.getByText("Resolving fix the docs with the board model...")).toBeInTheDocument();
    expect(lines()).toEqual(["# Launch results", "fix the docs", "# Earlier launches", "fix the docs", "the login bug"]);
  });

  it("keeps a question's typed answer, and the answer already sent, when the same batch is resent", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const login = { issue: "the login bug", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 1 };
    const asked = { issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l3", slot: 0 };
    let sent: (v: LaunchResults) => void = () => {};
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 }, login] })
      .mockResolvedValueOnce({ results: [asked, login] })
      .mockImplementationOnce(() => new Promise((r) => (sent = r)))
      .mockResolvedValueOnce({ results: [asked, login] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [asked, login] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs\nthe login bug");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    const answer = () => screen.getByRole("textbox", { name: "Answer for fix the docs" });
    fireEvent.change(answer(), { target: { value: "the acme docs" } });
    await submit("fix the docs\nthe login bug");
    expect(within(drawer()).getAllByText("fix the docs: Which docs?")).toHaveLength(1);
    expect(answer()).toHaveValue("the acme docs");
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Send the answer for fix the docs" })));
    expect(launch).toHaveBeenCalledTimes(3);
    await submit("fix the docs\nthe login bug");
    await act(async () => sent({ results: [{ issue: "acme/docs#2", ok: true, label: "docs#2", resolution: "shorthand", resolved: "acme/docs#2" }] }));
    expect(within(drawer()).getByText("Launched docs#2 from fix the docs")).toBeInTheDocument();
    expect(within(drawer()).queryByText("fix the docs: Which docs?")).toBeNull();
  });

  it("shows one question when a resent batch answers a line the first launch is still polling", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = (issue: string, slot: number) => ({ issue, ok: false, pending: true, resolution: "model", resolve: "l3", slot });
    const asked = { issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l3", slot: 0 };
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [wait("fix the docs", 0), wait("the login bug", 1)] })
      .mockResolvedValueOnce({ results: [asked, wait("the login bug", 1)] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [asked, wait("the login bug", 1)] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs\nthe login bug");
    await submit("fix the docs\nthe login bug");
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(launchStatus).toHaveBeenCalled();
    expect(lines()).toEqual(["# Launch results", "fix the docs", "the login bug"]);
    expect(within(drawer()).getAllByText("fix the docs: Which docs?")).toHaveLength(1);
  });

  it("keeps a question and its typed answer when a resend's response comes back after the poll asked it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = { issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 };
    const asked = { issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l3", slot: 0 };
    let resent: (v: LaunchResults) => void = () => {};
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [wait] })
      .mockImplementationOnce(() => new Promise((r) => (resent = r)));
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [asked] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    const answer = () => screen.getByRole("textbox", { name: "Answer for fix the docs" });
    fireEvent.change(answer(), { target: { value: "the acme docs" } });
    await act(async () => resent({ results: [wait] }));
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(lines()).toEqual(["# Launch results", "fix the docs"]);
    expect(answer()).toHaveValue("the acme docs");
  });

  it("keeps a row for each copy of a line one launch sends twice", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = (slot: number) => ({ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot });
    const ask = (slot: number, question: string) => ({ issue: "fix the docs", ok: false, resolution: "clarify", question, resolve: "l3", slot });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [ask(0, "Which docs?"), ask(1, "Which repo?")] }));
    await setup({ launch: launched([wait(0), wait(1)]), launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs\nfix the docs");
    expect(lines()).toEqual(["# Launch results", "fix the docs", "fix the docs"]);
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(within(drawer()).getByText("fix the docs: Which docs?")).toBeInTheDocument();
    expect(within(drawer()).getByText("fix the docs: Which repo?")).toBeInTheDocument();
  });

  it("shows a resent line's own question when the service asked it without the board model", async () => {
    const wait = { issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 };
    const ask = (n: number) => ({ issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?", options: [{ issue: `acme/widgets#${n}`, project: "p-widgets", title: "widgets" }] });
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [ask(9), wait] })
      .mockResolvedValueOnce({ results: [ask(10), wait] });
    await setup({ launch, launchStatus: vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [wait] })) });
    fireEvent.click(top("launch"));
    await submit("widgets issue 9\nfix the docs");
    await submit("widgets issue 9\nfix the docs");
    expect(screen.getByRole("button", { name: "Launch acme/widgets#10 in widgets" })).toBeInTheDocument();
    expect(lines()).toEqual(["# Launch results", "widgets issue 9", "fix the docs", "# Earlier launches", "widgets issue 9"]);
  });

  it("keeps one question when T3 renames the handle as the poll asks it, and the batch is resent", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = (issue: string, resolve: string, slot: number) => ({ issue, ok: false, pending: true, resolution: "model", resolve, slot });
    const asked = { issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l7", slot: 0 };
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [wait("fix the docs", "inspan-launch-resolve-a1", 0), wait("the login bug", "inspan-launch-resolve-a1", 1)] })
      .mockResolvedValueOnce({ results: [asked, wait("the login bug", "l7", 1)] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [asked, wait("the login bug", "l7", 1)] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs\nthe login bug");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    const answer = () => screen.getByRole("textbox", { name: "Answer for fix the docs" });
    fireEvent.change(answer(), { target: { value: "the acme docs" } });
    await submit("fix the docs\nthe login bug");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    expect(lines()).toEqual(["# Launch results", "fix the docs", "the login bug"]);
    expect(answer()).toHaveValue("the acme docs");
  });

  it("dates each open line by when its launch was sent, not when the response came", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let answer: (v: LaunchResults) => void = () => {};
    const launch = vi.fn<BoardApi["launch"]>().mockImplementationOnce(() => new Promise((r) => (answer = r)));
    await setup({ launch });
    fireEvent.click(top("launch"));
    vi.setSystemTime(new Date(2026, 11, 17, 12, 0, 0));
    const sent = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", second: "2-digit" }).format(new Date());
    await submit("widgets issue 9");
    await act(async () => vi.advanceTimersByTimeAsync(10000));
    await act(async () => answer({ results: [{ issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?" }] }));
    expect(screen.getByRole("button", { name: "Send the answer for widgets issue 9" })).toHaveAccessibleDescription(`Sent ${sent}`);
  });

  it("keeps a question and its typed answer when a late poll under the request id moves its line onto it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = (resolve: string) => ({ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve, slot: 0 });
    const asked = { issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l7", slot: 0 };
    let resent: (v: LaunchResults) => void = () => {};
    let late: (v: LaunchResults) => void = () => {};
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [wait("inspan-launch-resolve-a1")] })
      .mockImplementationOnce(() => new Promise((r) => (resent = r)));
    const launchStatus = vi
      .fn<BoardApi["launchStatus"]>()
      .mockResolvedValueOnce({ results: [wait("l7")] })
      .mockImplementation((id) => (id === "l7" ? Promise.resolve({ results: [asked] }) : new Promise((r) => (late = r))));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    await act(async () => resent({ results: [wait("inspan-launch-resolve-a1")] }));
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    const answer = () => screen.getByRole("textbox", { name: "Answer for fix the docs" });
    fireEvent.change(answer(), { target: { value: "the acme docs" } });
    await act(async () => late({ results: [wait("l7")] }));
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(within(drawer()).getAllByText("fix the docs: Which docs?")).toHaveLength(1);
    expect(answer()).toHaveValue("the acme docs");
    expect(screen.queryByText("Resolving fix the docs with the board model...")).toBeNull();
  });

  it("does not ask an answered question again when a late poll under the request id returns it", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const asked = { issue: "fix the docs", ok: false, resolution: "clarify", question: "Which docs?", resolve: "l7", slot: 0 };
    let late: (v: LaunchResults) => void = () => {};
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "inspan-launch-resolve-a1", slot: 0 }] })
      .mockResolvedValueOnce({ results: [asked] })
      .mockResolvedValueOnce({ results: [{ issue: "acme/docs#2", ok: true, label: "docs#2", resolution: "shorthand", resolved: "acme/docs#2" }] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(() => new Promise((r) => (late = r)));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(2000));
    fireEvent.change(screen.getByRole("textbox", { name: "Answer for fix the docs" }), { target: { value: "the acme docs" } });
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Send the answer for fix the docs" })));
    await act(async () => late({ results: [asked] }));
    expect(within(drawer()).getByText("Launched docs#2 from fix the docs")).toBeInTheDocument();
    expect(within(drawer()).queryByText("fix the docs: Which docs?")).toBeNull();
    expect(screen.queryByText("Resolving fix the docs with the board model...")).toBeNull();
  });

  it("shows a launched line once when a late poll under the request id returns the same launch", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const done = { issue: "fix the docs", ok: true, resolution: "model", resolve: "l7", slot: 0, launches: [{ issue: "fix the docs", ok: true, label: "docs#2", resolved: "acme/docs#2" }] };
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [{ issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "inspan-launch-resolve-a1", slot: 0 }] })
      .mockResolvedValueOnce({ results: [done] });
    const launchStatus = vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [done] }));
    await setup({ launch, launchStatus });
    fireEvent.click(top("launch"));
    await submit("fix the docs");
    await submit("fix the docs");
    await act(async () => vi.advanceTimersByTimeAsync(4000));
    expect(launchStatus).toHaveBeenCalledWith("inspan-launch-resolve-a1");
    expect(within(drawer()).getAllByText("Launched docs#2 from fix the docs")).toHaveLength(1);
    expect(screen.queryByText("Resolving fix the docs with the board model...")).toBeNull();
  });

  it("keeps a resolving line's first sent time when the same batch is sent again", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const wait = { issue: "fix the docs", ok: false, pending: true, resolution: "model", resolve: "l3", slot: 0 };
    await setup({ launch: launched([wait]), launchStatus: vi.fn<BoardApi["launchStatus"]>(async () => ({ results: [wait] })) });
    fireEvent.click(top("launch"));
    vi.setSystemTime(new Date(2026, 11, 17, 12, 0, 0));
    const first = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", second: "2-digit" }).format(new Date());
    await submit("fix the docs");
    vi.setSystemTime(new Date(2026, 11, 17, 12, 0, 10));
    await submit("fix the docs");
    expect(lines()).toEqual(["# Launch results", "fix the docs"]);
    expect(screen.getByRole("button", { name: "Dismiss fix the docs" })).toHaveAccessibleDescription(`Sent ${first}`);
  });

  it("names the pair each open line keeps, so the same question from two launches can be told apart", async () => {
    const ask = { issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?", options: [{ issue: "acme/widgets#9", project: "p-widgets", title: "widgets" }] };
    const launch = launched([ask]);
    await setup({ launch });
    fireEvent.click(top("launch"));
    fireEvent.change(issues(), { target: { value: "widgets issue 9" } });
    withPool();
    await act(async () => fireEvent.submit(document.getElementById("launch")!));
    expect(launch).toHaveBeenLastCalledWith(["widgets issue 9"], pair);
    await submit("widgets issue 9");
    expect(launch).toHaveBeenLastCalledWith(["widgets issue 9"]);
    const [now, earlier] = within(drawer()).getAllByRole("button", { name: "Send the answer for widgets issue 9" });
    expect(now).toHaveAccessibleDescription(/^Sent \d{1,2}:\d{2}:\d{2}( [AP]M)?$/);
    expect(earlier).toHaveAccessibleDescription(/^Sent \d{1,2}:\d{2}:\d{2}( [AP]M)? · This launch only: Ticket: pool claude$/);
    const picks = within(drawer()).getAllByRole("button", { name: "Launch acme/widgets#9 in widgets" });
    expect(picks.map((b) => (document.getElementById(b.getAttribute("aria-describedby") ?? "")?.textContent ?? "").includes("pool claude"))).toEqual([false, true]);
    expect(lines()).toEqual(["# Launch results", "widgets issue 9", "# Earlier launches", "widgets issue 9"]);
  });

  it("keeps an earlier unanswered line when a launch fails outright", async () => {
    const launch = vi
      .fn<BoardApi["launch"]>()
      .mockResolvedValueOnce({ results: [{ issue: "widgets issue 9", ok: false, resolution: "clarify", question: "Which repo?" }] })
      .mockRejectedValueOnce(new Error("inspan is restarting"));
    await setup({ launch });
    fireEvent.click(top("launch"));
    await submit("widgets issue 9");
    await submit("acme/widgets#6");
    expect(lines()).toEqual(["# Launch results", "inspan is restarting", "# Earlier launches", "widgets issue 9"]);
  });
});

describe("Jira maps, plain Jira tickets and GitHub epics in Launch", () => {
  const SITE = "jira.acme.example/jira";
  const URL = "https://jira.acme.example/jira/browse/PROJ-1";

  it("asks for a project when Jira routing is ambiguous across duplicate project titles", async () => {
    const user = userEvent.setup();
    const launch = vi.fn(async () => ({
      results: [{ issue: "PROJ-1", ok: true, label: "PROJ-1", link: THREAD, resolution: "ref" }],
    }));
    const models = vi.fn(async () => ({
      ...MODELS,
      projects: [
        { id: "p-a", title: "Widgets", remote: { host: "github.com", path: "acme/widgets" } },
        { id: "p-b", title: "widgets", remote: { host: "github.com", path: "other/widgets" } },
      ],
      trackers: { jira: { PROJ: "Widgets" }, jiraSites: { PROJ: SITE } },
    }));
    await setup({ launch, models });
    await user.click(top("launch"));
    await user.type(issues(), "PrOj-1");
    expect(screen.getByText("Choose a T3 project")).toBeInTheDocument();
    await user.click(go());
    expect(launch).not.toHaveBeenCalled();
    expect(within(drawer()).getByText("Choose a project for PROJ-1 before launching.")).toBeInTheDocument();
    const pick = screen.getByRole("combobox", { name: "Project for PROJ-1" });
    await user.selectOptions(pick, "p-b");
    await user.click(go());
    expect(launch).toHaveBeenCalledWith([{ issue: "PROJ-1", project: "p-b" }]);
  });

  it("launches a Jira map from mixed-case key or browse URL, a plain Jira ticket, an unreadable Jira ticket with reason, and a GitHub epic", async () => {
    const user = userEvent.setup();
    const launch = vi.fn(async (): Promise<LaunchResults> => ({
      results: [
        { issue: "PROJ-1", ok: true, label: "PROJ-1", link: THREAD, resolution: "ref", epicRun: { card: "c1", preview: { target: { kind: "jiraMap", site: SITE, key: "PROJ-1", url: URL } } } },
        { issue: URL, ok: true, label: "PROJ-1", link: THREAD, resolution: "ref", epicRun: { card: "c2", preview: { target: { kind: "jiraMap", site: SITE, key: "PROJ-1", url: URL } } } },
        { issue: "PROJ-50", ok: true, label: "PROJ-50", link: THREAD, resolution: "ref" },
        { issue: "PROJ-99", ok: true, label: "PROJ-99", link: THREAD, resolution: "ref", epicRun: { unread: "jira.acme.example/jira has no PROJ-99" } },
        { issue: "acme/widgets#10", ok: true, label: "widgets#10", link: THREAD, resolution: "ref", epicRun: { card: "c3", preview: { target: { kind: "epic", epic: "acme/widgets#10" } } } },
      ],
    }));
    const models = vi.fn(async () => ({
      ...MODELS,
      trackers: { jira: { PROJ: "p-widgets" }, jiraSites: { PROJ: SITE } },
    }));
    await setup({ launch, models });
    await user.click(top("launch"));
    await user.type(issues(), `PrOj-1{Enter}${URL}{Enter}PROJ-50{Enter}PROJ-99{Enter}acme/widgets#10`);
    await user.click(go());
    expect(launch).toHaveBeenCalledWith(["PROJ-1", URL, "PROJ-50", "PROJ-99", "acme/widgets#10"]);
    const out = await screen.findByRole("list", { name: "Launch results" });
    expect(out).toHaveTextContent("Launched PROJ-1");
    expect(out).toHaveTextContent("Launched PROJ-50");
    expect(out).toHaveTextContent("Launched PROJ-99");
    expect(out).toHaveTextContent("Launched as a plain ticket; could not read Jira map (jira.acme.example/jira has no PROJ-99).");
    expect(out).toHaveTextContent("Launched widgets#10");
  });
});
