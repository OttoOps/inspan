import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { LayoutClient } from "../api/layouts";
import { PaneNavContext } from "../layout/nav";
import { App } from "../shell/App";
import { fakeApi } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, boardState, card, newIssue } from "../test/fixtures";
import { mountPane, NOW, pr, ticket, worker } from "../test/tickets";
import { RefSay, RefText } from "./BoardRef";
import { refBoard, refTok } from "./boardRefs";
import { Finished } from "./Finished";
import { mdBlocks, mdPlain, optWhy } from "./markdown";
import { Markdown } from "./Markdown";
import { NeedsYou } from "./NeedsYou";
import { tokSplit, untok } from "./tokens";

const THREAD = "https://app.t3.codes/threads/p/th-12";
const WTHREAD = "https://app.t3.codes/threads/p/th-w1";
const SHA = "d4db97c0123456789abcdef0123456789abcdef0";
const EARLY = "2026-12-01T09:00:00Z";
const LATE = "2026-12-01T10:00:00Z";

function board(over: Partial<BoardState> = {}): BoardState {
  return boardState({
    tree: [
      ticket(12, {
        link: THREAD,
        workers: [worker("th-w1", { label: "#12 PR 1/1", link: WTHREAD, pr: pr(81, { head: SHA }) })],
        pr: pr(81, { head: SHA }),
      }),
    ],
    newIssues: [newIssue("n1", "acme/widgets", 30)],
    cards: [card({ id: "c1", ticket: "th-12", at: EARLY, options: ["merge", "hold"], text: "Merge #81?" })],
    ...over,
  });
}

const KINDS = {
  ticket: "[[ticket:widgets#12]]",
  worker: "[[worker:widgets#12 PR 1/1]]",
  issue: "[[issue:acme/widgets#30]]",
  pr: "[[pr:widgets#81]]",
  card: "[[card:c1]]",
  commit: "[[commit:d4db97c]]",
} as const;

type Kind = keyof typeof KINDS;

function expectChip(root: HTMLElement, kind: Kind): void {
  const chip = root.querySelector<HTMLElement>(`[data-ref="${kind}"]`);
  expect(chip, `${kind} chip`).not.toBeNull();
  const el = chip as HTMLElement;
  if (kind === "ticket") {
    expect(within(el).getByRole("link", { name: /^Open thread widgets#12, needs you/ })).toHaveAttribute("href", THREAD);
    expect(within(el).getByRole("button", { name: "Go to card c1 for widgets#12" })).toBeInTheDocument();
    expect(within(el).getByRole("link", { name: "Issue acme/widgets#12 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/12");
  }
  if (kind === "worker") expect(within(el).getByRole("link", { name: /^Open worker thread #12 PR 1\/1, / })).toHaveAttribute("href", WTHREAD);
  if (kind === "issue") expect(within(el).getByRole("link", { name: "Issue acme/widgets#30 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/30");
  if (kind === "pr") expect(within(el).getByRole("link", { name: /^PR #81 / })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  if (kind === "card") {
    expect(within(el).getByRole("button", { name: "Go to card c1 widgets#12" })).toBeInTheDocument();
    expect(within(el).getByRole("button", { name: "merge, reply to c1 widgets#12" })).toBeInTheDocument();
    expect(within(el).getByRole("button", { name: "Reply in your own words to c1 widgets#12" })).toBeInTheDocument();
  }
  if (kind === "commit") expect(within(el).getByRole("link", { name: "Commit d4db97c, head of PR #81" })).toHaveAttribute("href", `https://github.com/acme/widgets/commit/${SHA}`);
}

describe("board reference tokens", () => {
  it("splits tokens the way / does, cut tokens only at the end", () => {
    expect(tokSplit("a [[pr:widgets#81]] b", false)).toEqual([
      { t: "text", s: "a " },
      { t: "tok", kind: "pr", id: "widgets#81" },
      { t: "text", s: " b" },
    ]);
    expect(tokSplit("see [[pr:wid...", true)).toEqual([{ t: "text", s: "see " }, { t: "tok", kind: "pr", id: "wid", cut: "..." }]);
    expect(tokSplit("see [[pr:wid... more", true)).toEqual([{ t: "text", s: "see [[pr:wid... more" }]);
    expect(untok("x [[card:b7]] y [[ticket:wid…")).toBe("x b7 y wid…");
    expect(untok("[[pr:  ]]")).toBe("[[pr:  ]]");
  });

  it("parses tokens in markdown, a code span holding only a token, and a cut token on a cut answer", () => {
    const [p] = mdBlocks("**[[pr:widgets#81]]** and `[[card:c1]]` then [[ticket:wid...", true);
    expect(p?.t === "p" ? p.lines[0] : null).toEqual([
      { t: "b", kids: [{ t: "tok", kind: "pr", id: "widgets#81" }] },
      { t: "text", s: " and " },
      { t: "tok", kind: "card", id: "c1" },
      { t: "text", s: " then " },
      { t: "tok", kind: "ticket", id: "wid", cut: "..." },
    ]);
    const [q] = mdBlocks("then [[ticket:wid…\nmore [[pr:x...", false);
    expect(q?.t === "p" ? q.lines.map(mdPlain) : null).toEqual(["then [[ticket:wid…", "more x..."]);
  });

  it("resolves a token only when it names exactly one board object", () => {
    const two = board({ tree: [ticket(12), ticket(12, { thread: "th-x", issue: "acme/gizmo#12", repo: "acme/gizmo", label: "gizmo#12" })] });
    const ix = refBoard(two);
    expect(refTok(ix, { t: "tok", kind: "ticket", id: "acme/widgets#12" }, LATE)?.kind).toBe("ticket");
    expect(refTok(ix, { t: "tok", kind: "ticket", id: "nope#1" }, LATE)).toBeNull();
    expect(refTok(refBoard(board()), { t: "tok", kind: "pr", id: "PR #81" }, LATE)?.kind).toBe("pr");
    expect(refTok(refBoard(board()), { t: "tok", kind: "pr", id: "gizmo#81" }, LATE)).toBeNull();
    expect(refTok(refBoard(board()), { t: "tok", kind: "card", id: "c1" }, EARLY)).toBeNull();
    expect(refTok(refBoard(board()), { t: "tok", kind: "card", id: "c1" }, null)).toBeNull();
    expect(refTok(refBoard(board()), { t: "tok", kind: "pr", id: "widgets#81", cut: "..." }, LATE)).toBeNull();
    expect(refTok(refBoard(board()), { t: "tok", kind: "issue", id: "widgets#12" }, LATE)?.kind).toBe("ticket");
  });
});

describe("board reference chips", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const host = (text: string, at: string | null = LATE) => (
    <div data-testid="host">
      <Markdown blocks={mdBlocks(text)} at={at} />
    </div>
  );

  for (const kind of Object.keys(KINDS) as Kind[]) {
    it(`draws a ${kind} token as the live chip / gives it`, async () => {
      await mountPane(host(`See ${KINDS[kind]}.`), board());
      const root = screen.getByTestId("host");
      expectChip(root, kind);
      expect(root).not.toHaveTextContent("[[");
    });
  }

  it("draws a cut token, and a token that matches nothing, as its plain id", async () => {
    await mountPane(
      <div data-testid="host">
        <RefText text="Lost [[pr:widgets#99]] and [[ticket:widgets#1..." at={LATE} />
      </div>,
      board(),
    );
    const root = screen.getByTestId("host");
    expect(root).toHaveTextContent("Lost widgets#99 and widgets#1...");
    expect(root.querySelector("[data-ref]")).toBeNull();
  });

  it("leaves a card token plain when the card is newer than the text", async () => {
    await mountPane(host("See [[card:c1]].", EARLY), board());
    expect(screen.getByTestId("host")).toHaveTextContent("See c1.");
    expect(screen.getByTestId("host").querySelector("[data-ref]")).toBeNull();
  });

  it("follows the board: a chip turns plain once its object leaves", async () => {
    const { emit } = await mountPane(host("See [[pr:widgets#81]]."), board());
    expect(screen.getByTestId("host").querySelector('[data-ref="pr"]')).not.toBeNull();
    await emit(board({ tree: [] }));
    expect(screen.getByTestId("host")).toHaveTextContent("See widgets#81.");
  });

  it("answers the card from a card chip through its Needs you card", async () => {
    const reveal = vi.fn();
    const { user, api } = await mountPane(
      <PaneNavContext.Provider value={reveal}>
        <div data-pane="needs">
          <NeedsYou />
        </div>
        {host("Decide [[card:c1]].")}
      </PaneNavContext.Provider>,
      board(),
    );
    const chip = screen.getByTestId("host").querySelector<HTMLElement>('[data-ref="card"]')!;
    await user.click(within(chip).getByRole("button", { name: "hold, reply to c1 widgets#12" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(50)));
    expect(reveal).toHaveBeenCalledWith("needs");
    expect(document.querySelector('[data-pane="needs"] [data-card="c1"]')).toHaveTextContent('Sending “hold” to widgets#12');
    await act(async () => void (await vi.advanceTimersByTimeAsync(6000)));
    expect(api.answerCard).toHaveBeenCalledTimes(1);
  });

  it("leaves the Full message dialog for the card a chip in it names", async () => {
    const reveal = vi.fn();
    const c2 = card({ id: "c2", ticket: "th-12", handle: "m2", at: LATE, token: "tok-2", options: [], text: "Status." });
    const { user } = await mountPane(
      <PaneNavContext.Provider value={reveal}>
        <div data-pane="needs">
          <NeedsYou />
        </div>
      </PaneNavContext.Provider>,
      board({ cards: [card({ id: "c1", ticket: "th-12", at: EARLY, options: ["merge", "hold"], text: "Merge #81?" }), c2] }),
      { api: { message: vi.fn(async () => ({ body: "Waits on [[card:c1]] and [[pr:widgets#81]]." })) } },
    );
    await user.click(screen.getByRole("button", { name: "More for c2 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Full message for c2 widgets#12" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByRole("link", { name: /^PR #81 / })).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Go to card c1 widgets#12" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(50)));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(document.querySelector('[data-card="c1"]')).toHaveFocus();
  });

  it("keeps board references in a Full message's answer consequences", async () => {
    const line = '**ACTION NEEDED:** reply "ship" to merge [[pr:widgets#81]], or "hold" to wait, here: https://github.com/acme/widgets/pull/81';
    const c2 = card({ id: "c2", ticket: "th-12", handle: "m2", at: LATE, token: "tok-2", options: ["ship", "hold"], text: line });
    const { user } = await mountPane(<NeedsYou />, board({ cards: [c2] }), { api: { message: vi.fn(async () => ({ body: line })) } });
    await user.click(screen.getByRole("button", { name: "More for c2 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Full message for c2 widgets#12" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
    const opts = within(screen.getByRole("dialog")).getByRole("group", { name: "Answers" });
    expect(within(opts).getByRole("link", { name: /^PR #81 / })).toBeInTheDocument();
    expect(opts).not.toHaveTextContent("[[");
  });

  it("keeps a token's target whole in a Full message's answer consequences", () => {
    const why = optWhy('**ACTION NEEDED:** reply "ship" to merge [[pr:acme/widgets__new#81]], or "hold" to wait', ["ship", "hold"]);
    expect(why).toEqual(["Merge [[pr:acme/widgets__new#81]]", "Wait"]);
    for (const cut of ["...", "…"]) {
      const tail = optWhy(`**ACTION NEEDED:** reply "hold" to wait, or "ship" to merge [[pr:acme/widgets__new${cut}`, ["ship", "hold"]);
      expect(tail).toEqual([`Merge [[pr:acme/widgets__new${cut}`, "Wait"]);
    }
  });

  it("reads a cut token in any cell of a table's last row", () => {
    const [t] = mdBlocks("| a | b |\n| - | - |\n| [[pr:wid... | x |");
    expect(t?.t === "table" ? t.rows[0]?.map(mdPlain) : null).toEqual(["wid...", "x"]);
  });

  it("says so in the shell's live region when a chip in a closing overlay misses its card", async () => {
    const said = vi.fn();
    const { user } = await mountPane(<RefSay say={said}>{host("Decide [[card:c1]].")}</RefSay>, board());
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(1000)));
    expect(said).toHaveBeenLastCalledWith("c1 is hidden by the filter.");
  });

  it("says so when a card chip's card is hidden from Needs you", async () => {
    const { user } = await mountPane(host("Decide [[card:c1]]."), board());
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await act(async () => void (await vi.advanceTimersByTimeAsync(1000)));
    expect(screen.getByRole("status")).toHaveTextContent("c1 is hidden by the filter.");
  });

  it("opens the inspector for a ticket chip with no card", async () => {
    const { user, inspected } = await mountPane(host("See [[ticket:widgets#12]]."), board({ cards: [] }));
    await user.click(screen.getByRole("button", { name: "Inspect widgets#12" }));
    expect(inspected).toEqual([{ kind: "ticket", key: "th-12", worker: null }]);
  });
});

describe("board reference tokens on /v2 surfaces", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const all = Object.values(KINDS).join(" ");

  it("renders every token kind in a Needs you card", async () => {
    const asks = card({ id: "c2", label: null, ticket: null, handle: null, at: LATE, options: [], kind: "report", text: `Status: ${all}` });
    await mountPane(<NeedsYou />, board({ cards: [card({ id: "c1", ticket: "th-12", at: EARLY, options: ["merge", "hold"], text: "Merge #81?" }), asks] }));
    const tile = document.querySelector<HTMLElement>('[data-card="c2"]')!;
    for (const kind of Object.keys(KINDS) as Kind[]) expectChip(tile, kind);
    expect(tile).not.toHaveTextContent("[[");
  });

  it("renders every token kind in a Settled answer", async () => {
    const settled = { tickets: [], asks: [{ id: "a4", question: "What shipped?", answer: all, at: LATE }] as unknown as JsonValue[] };
    const { user } = await mountPane(
      <div className="pane-body">
        <Finished />
      </div>,
      board({ settled }),
    );
    await user.click(screen.getByRole("tab", { name: /^Settled/ }));
    const row = screen.getByRole("list", { name: "Settled tickets and asks" });
    for (const kind of Object.keys(KINDS) as Kind[]) expectChip(row, kind);
  });

  it("renders every token kind in an Ask answer", async () => {
    vi.useRealTimers();
    const user = userEvent.setup();
    const sources = fakeEventSources();
    const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
    const store = createBoardStore({ api: fakeApi(), layouts, eventSource: sources.factory, loopback: false });
    store.start();
    render(
      <BoardStoreProvider store={store}>
        <App initialPrefs={{ theme: "dark", density: "comfortable", skin: "dispatch" }} storage={null} />
      </BoardStoreProvider>,
    );
    await act(async () => sources.last().emit("state", board({ asks: [{ id: "a1", question: "What changed?", status: "answered", answer: all, at: LATE }] })));
    await user.click(document.querySelector<HTMLButtonElement>('.top [data-composer="ask"]')!);
    const item = within(screen.getByRole("list", { name: "Answers" })).getAllByRole("listitem")[0]!;
    for (const kind of Object.keys(KINDS) as Kind[]) expectChip(item, kind);
    await user.click(within(item).getByRole("button", { name: "Go to card c1 widgets#12" }));
    expect(screen.queryByRole("dialog", { name: /Ask your agent/ })).not.toBeInTheDocument();
  });
});

