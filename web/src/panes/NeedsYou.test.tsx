import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cardKey, type BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { BoardState } from "../api/generated/BoardState";
import type { CardEscalation } from "../api/generated/CardEscalation";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { ContextBody } from "../api/generated/ContextBody";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { LayoutClient } from "../api/layouts";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { choiceMeanings, decisionNote, decisionSource, parseAsk, reviewChoices } from "./needs";
import { pr, ticket, worker } from "../test/tickets";
import { boardLayouts, boardState, card, exceptionCard, flowView, usageStats } from "../test/fixtures";
import { fakeEventSources } from "../test/fakeEventSource";
import { FullProvider } from "./FullMessage";
import { InspectProvider, type InspectTarget } from "./inspect";
import { GUARD_MS, IDLE_MS } from "./liveEdge";
import { NeedsYou, useNeedsYouSummary } from "./NeedsYou";
import { FOLD_KEY, forgetAskFolds } from "./askFold";
import { OPT_EVENT } from "./RefChip";
import { setShortcutsOn } from "../shell/shortcuts";
import { DoneToasts } from "../shell/DoneToasts";
import { VoiceProvider } from "../voice/Voice";
import { Dictation, MOVED, type ContextLike, type DictEnv } from "../voice/dictation";
import { composerFakes, settingsFakes } from "../test/apiFakes";

function Summary() {
  const s = useNeedsYouSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text} ${s.urgency ?? ""}`}</p>;
}

function Host() {
  const [shown, setShown] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setShown((v) => !v)}>
        Switch tab
      </button>
      {shown ? <NeedsYou /> : null}
    </>
  );
}

function fakeDictation(heard: string, opts: { holdCleanup?: boolean } = {}) {
  let finishCleanup: () => void = () => {};
  const cleaned = opts.holdCleanup ? new Promise<void>((r) => (finishCleanup = r)) : Promise.resolve();
  const port = { onmessage: null as ((e: { data: unknown }) => void) | null, postMessage: vi.fn() };
  const ctx = {
    state: "running",
    destination: {},
    audioWorklet: { addModule: vi.fn(async () => {}) },
    createMediaStreamSource: vi.fn(() => ({ connect: vi.fn(), disconnect: vi.fn() })),
    resume: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
  };
  const env: DictEnv = {
    voice: {
      status: vi.fn(async () => ({ available: true })),
      ticket: vi.fn(async () => ({ ticket: "t1" })),
      transcribe: vi.fn(async () => ({ text: heard })),
      postProcess: vi.fn(async () => {
        await cleaned;
        return { text: heard };
      }),
    },
    words: () => [],
    capReason: () => "",
    getUserMedia: vi.fn(async () => ({ getTracks: () => [{ onended: null, stop: vi.fn() }] })),
    audioContext: () => ctx as unknown as ContextLike,
    workletNode: () => ({ port, connect: vi.fn(), disconnect: vi.fn() }),
    socket: () => {
      throw new Error("no socket in this test");
    },
    wsUrl: (t) => `ws://board/api/voice/stream?ticket=${t}`,
    storage: null,
    announce: () => {},
    activeElement: () => document.activeElement,
    now: () => Date.now(),
  };
  const d = new Dictation(env);
  const speak = () => port.onmessage?.({ data: { type: "chunk", pcm: new Float32Array(16).fill(0.25) } });
  const flushed = () => port.onmessage?.({ data: { type: "flushed" } });
  return { d, env, speak, flushed, finishCleanup: () => finishCleanup() };
}

async function mount(state: BoardState, opts: { flow?: FlowView; loopback?: boolean; api?: Partial<BoardApi>; dictation?: Dictation; onInspect?: (t: InspectTarget) => void } = {}) {
  const sources = fakeEventSources();
  const api: BoardApi = {
    state: vi.fn(() => new Promise<never>(() => {})),
    flow: vi.fn(async () => opts.flow ?? flowView({ enabled: false })),
    usageStats: vi.fn(async () => usageStats()),
    models: vi.fn(async () => ({ instanceLabels: {} })),
    runAction: vi.fn(async () => ({})),
    startTriage: vi.fn(async () => null),
    applyTriage: vi.fn(async () => ({ ok: true })),
    dismissTriage: vi.fn(async () => ({ dismissed: true })),
    syncLinks: vi.fn(async () => ({ ok: true })),
    editEdge: vi.fn(async () => ({ ok: true })),
    editIssue: vi.fn(async () => ({ ok: true })),
    optIn: vi.fn(async () => ({ ok: true })),
    bulkFlow: vi.fn(async () => ({ ok: true, action: "addToFlow", results: [], flow: null })),
    runPreview: vi.fn(async () => ({ slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] })),
    runStart: vi.fn(async () => ({})),
    closeEmptyOffer: vi.fn(async () => ({ closed: true })),
    answerCard: vi.fn(async () => ({ ok: true })),
    discussCard: vi.fn(async () => ({ ok: true, asked: true })),
    dismissCard: vi.fn(async () => ({ ok: true })),
    snoozeCard: vi.fn(async () => ({ ok: true })),
    wakeCard: vi.fn(async () => ({ woke: true })),
    message: vi.fn(async () => ({ body: "Full body of the ask.\nSecond line.", from: "worker-1" })),
    cardContext: vi.fn(async () => ({ thread: "worker-1", message: "The thread said this last." })),
    plan: vi.fn(async () => { throw new Error("no split plan"); }),
    openLink: vi.fn(async () => ({ opened: true })),
    pauseLink: vi.fn(async () => ({ ok: true })),
    closeTicket: vi.fn(async () => ({ ok: true })),
    settleTicket: vi.fn(async () => ({ ok: true })),
    settleAsk: vi.fn(async () => ({ ok: true })),
    settleDone: vi.fn(async () => ({ ok: true })),
    pendingLaunch: vi.fn(async () => ({})),
    newIssue: vi.fn(async () => ({})),
    putContext: vi.fn(async (id: string, body: ContextBody) => ({ context: { id, name: body.name ?? id, spec: body.spec ?? {}, createdAt: "", updatedAt: "" }, rev: 2 })),
    deleteContext: vi.fn(async (id: string) => ({ deleted: id, rev: 2 })),
    ...composerFakes(),
    ...settingsFakes(),
    ...opts.api,
  };
  const layouts: LayoutClient = { list: vi.fn(async () => boardLayouts()), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api, layouts, eventSource: sources.factory, loopback: opts.loopback ?? true });
  store.start();
  const user = userEvent.setup({ delay: null, advanceTimers: (ms) => vi.advanceTimersByTime(ms) });
  const panes = (
    <FullProvider>
      {opts.dictation ? (
        <VoiceProvider storage={null} dictation={opts.dictation}>
          <Summary />
          <Host />
          <DoneToasts />
        </VoiceProvider>
      ) : (
        <>
          <Summary />
          <Host />
          <DoneToasts />
        </>
      )}
    </FullProvider>
  );
  render(<BoardStoreProvider store={store}>{opts.onInspect ? <InspectProvider onInspect={opts.onInspect}>{panes}</InspectProvider> : panes}</BoardStoreProvider>);
  await act(async () => {
    sources.last().emit("state", state);
    await vi.advanceTimersByTimeAsync(0);
  });
  const emit = (next: BoardState) =>
    act(async () => {
      sources.last().emit("state", next);
      await vi.advanceTimersByTimeAsync(0);
    });
  return { api, store, sources, user, emit };
}

async function pick(user: ReturnType<typeof userEvent.setup>, name: string, item: string | RegExp) {
  await user.click(screen.getByRole("button", { name: `More for ${name}` }));
  await user.click(screen.getByRole("menuitem", { name: item }));
}

const tick = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

async function away(user: ReturnType<typeof userEvent.setup>) {
  const off = screen.getByRole("button", { name: "Switch tab" });
  await user.pointer({ target: document.querySelector<HTMLElement>(".nc-hold")! });
  await user.pointer({ target: off });
  act(() => off.focus());
  await tick(IDLE_MS);
  await tick(GUARD_MS);
}

describe("decision notes", () => {
  it("links only the named issue or the exact site supplied for this action", () => {
    const target = "issue acme/widgets#12";
    const url = "https://github.com/acme/widgets/issues/12";
    const site = "https://publisher.example.test/request/12";
    const source = (href: string, text = `Review each finding, here: ${href}`, name = target) => {
      const ask = parseAsk(card({ text }));
      return ask.link && decisionSource(text, ask.link, name);
    };
    expect(source(url)).toEqual({ href: url, label: target, issue: true });
    expect(source(url + "#issuecomment-42")?.href).toBe(url + "#issuecomment-42");
    expect(source(site)).toEqual({ href: site, label: "publisher.example.test", issue: false });
    expect(source(site, "An example: " + site)).toBeNull();
    expect(source(site, `Check \`here: ${site}\``)).toBeNull();
    expect(source(url, undefined, "issue acme/tools#12")).toBeNull();
    expect(source(url, undefined, "issue acme/widgets#123")).toBeNull();
    for (const href of [url + "...", url + "…", url + "/edit", url + "0", url.replace("acme", "else"), site.replace("publisher.", "name@publisher.")]) {
      expect(source(href), href).toBeNull();
    }
  });

  it("uses a complete review question and exact outcomes only on the same issue and action", () => {
    const text = 'Decide each open review finding: reply "fix it" or "ship as is", here: https://github.com/acme/widgets/issues/12';
    const q = "Prevent duplicate writes before opening the PR";
    const glanceText = [
      `**ACTION NEEDED:** ${text}`, `**Decide:** ${q} for [[issue:acme/widgets#12]]?`,
      '- "fix it": guard the retry and rerun tests', '- "ship as is": allow duplicate writes', "", "### At a glance", "3 rounds",
    ].join("\n");
    const target = "issue acme/widgets#12";
    const c = card({ text, glanceText, options: ["fix it", "ship as is"] });
    expect(reviewChoices(c, target)).toMatchObject({ question: q + "?", issue: "acme/widgets#12", meanings: ["guard the retry and rerun tests", "allow duplicate writes"] });
    for (const line of ['"fix it" or "ship as is"', 'fix it, or ship as is', 'fix it, or ship as is. Reply "fix it" or "ship as is"']) {
      const t = "decide each open review finding: " + line;
      expect(reviewChoices({ ...c, text: t, glanceText: glanceText.replace(text, t).replaceAll("\n", "\r\n") })?.question).toBe(q + "?");
    }
    expect(reviewChoices(c, "issue other/widgets#12")).toBeNull();
    expect(reviewChoices(c, null)).toBeNull();
    const other = text.replace("issues/12", "issues/21");
    for (const data of [
      { ask: "A separate question?" }, { kind: "blocker" }, { prUrl: "https://github.com/acme/widgets/pull/22" },
      { text: other, glanceText: glanceText.replace(text, other) }, { text: text + " only after tests" }, { options: ["ship as is", "fix it"] },
      { glanceText: glanceText.replace("widgets#12", "widgets#21") }, { glanceText: glanceText.replace("writes\n\n", "writes\n  - only on staging\n\n") },
      { glanceText: glanceText.replace('ship as is":', 'fix it":') }, { glanceText: glanceText.split("duplicate writes\n")[0] + "dupl..." },
      { glanceText: glanceText + '\n- "fix it": skip checks' }, { glanceText: glanceText.replace("allow duplicate writes", "allow [[issue:else/tools#7]]") },
    ]) expect(reviewChoices({ ...c, ...data })).toBeNull();
  });

  it("keeps exact consequences with the corresponding answer, even if the question is repeated", () => {
    const prompt = "Use the system theme?";
    const choices = ['- "yes": follow it', '- "no": keep the saved theme'];
    const c = card({ text: [prompt, "", ...choices].join("\n"), options: ["yes", "no"] });
    const note = [prompt, ...choices].join(" ");
    expect(choiceMeanings(c, note, null)).toEqual({
      meanings: ["follow it", "keep the saved theme"], labels: ["follow it", "keep the saved theme"], note: prompt,
    });
    expect(choiceMeanings(c, "Only when ready", null)?.note).toBe("Only when ready");
    expect(choiceMeanings({ ...c, options: ["no", "yes"] }, note, null)).toBeNull();
    expect(choiceMeanings({ ...c, options: ["yes", "yes"] }, note, null)).toBeNull();
    for (const text of [c.text + "\nConfirm first.", c.text + "...", c.text + " [[issue:ab]]", c.text + "\n" + choices[1]]) {
      expect(choiceMeanings({ ...c, text }, note, null)).toBeNull();
    }
  });

  it("only shortens a landing branch for the exact PR number and merge answer", () => {
    const c = card({ text: 'Ready?\n- "merge": lands PR #81 on main\n- "hold": leaves it open', options: ["merge", "hold"] });
    const target = "PR acme/widgets#81";
    expect(choiceMeanings(c, "Ready?", target)?.labels).toEqual(["#81 → main", "leaves it open"]);
    expect(choiceMeanings(c, "Ready?", target)?.meanings).toEqual(["lands PR #81 on main", "leaves it open"]);
    for (const t of [null, "issue acme/widgets#81", "PR acme/widgets#181"]) {
      expect(choiceMeanings(c, "Ready?", t)?.labels[0]).toBe("lands PR #81 on main");
    }
  });

  it("keeps the head and drops only instructions repeated by an exact target and verb", () => {
    const text = 'Merge PR #81 at head d4db97c: reply "merge"';
    const c = card({ kind: "gate", text, options: ["merge", "hold"] });
    const ask = parseAsk(c);
    const target = "PR acme/widgets#81";
    expect(decisionNote(c, ask, target, text)).toBe("Head d4db97c");
    const qualified = text.replace("#81", "acme/widgets#81");
    expect(decisionNote(c, ask, target, qualified)).toBe("Head d4db97c");
    expect(decisionNote(c, ask, "PR other/widgets#81", qualified)).toBe(qualified);
    expect(decisionNote(c, ask, target, "Merge PR #81 at d4db97c? Wait for CI.")).toBe("Head d4db97c · Wait for CI.");
    expect(decisionNote(c, ask, "PR acme/widgets#181", text)).toBe(text);
    expect(decisionNote({ ...c, options: ["wait"] }, ask, target, text)).toBe(text);
    expect(decisionNote(c, ask, target, text + " after CI")).toBe(text + " after CI");
  });

  it("replaces a repeated choice with evidence while keeping all conditions", () => {
    const text = "Write refused. Retry, or drop the ticket?";
    const c = card({ kind: "blocker", text, options: ["retry", "drop"] });
    const ask = parseAsk(c);
    const target = "issue acme/widgets#12";
    expect(decisionNote(c, ask, target, "Retry, or drop the ticket?")).toBe("Write refused.");
    expect(decisionNote(c, ask, target, "Retry only once, or drop the ticket?")).toBe("Retry only once, or drop the ticket?");
    expect(decisionNote(c, ask, target, 'Decide after CI: reply "retry" or "drop"')).toBe("Decide after CI");
    expect(decisionNote(c, ask, target, 'Decide after CI: reply "retry" or "cancel"')).toContain("cancel");
  });
});

describe("Needs you pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: Date.parse("2026-12-01T10:30:00Z") });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it.each(["approve", "deny"] as const)("requires review before an owner can %s one exception", async (decision) => {
    const item = exceptionCard("loose");
    const { api, user } = await mount(boardState({ cards: [item] }));
    expect(screen.queryByRole("button", { name: "Approve once" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    const modal = within(screen.getByRole("dialog"));
    expect(modal.getByText("Run the smoke test early")).toBeVisible();
    expect(modal.getByText("staging at build 284")).toBeVisible();
    expect(modal.getByText("The deployment window closes soon.")).toBeVisible();
    expect(api.decideException).not.toHaveBeenCalled();
    const button = modal.getByRole("button", { name: decision === "approve" ? "Approve once" : "Deny" });
    await user.click(button);
    expect(button).toBeDisabled();
    expect(api.decideException).toHaveBeenCalledExactlyOnceWith(item, decision);
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it.each([
    ["*prod*", "prod", true],
    ["__init__", "init", true],
    ["[the job](https://acme.example/job)", "the job (https://acme.example/job)", true],
    ["staging at build 284", "staging at build 284", false],
  ])("shows an owner the exact scope %s they approve", async (target, shown, written) => {
    const item = exceptionCard("loose");
    item.exception!.scope = { kind: "process", action: `Restart ${target}`, target, reason: "The window closes soon." };
    const { user } = await mount(boardState({ cards: [item] }));
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    const modal = within(screen.getByRole("dialog"));
    expect(modal.getByText(`Restart ${shown}`)).toBeVisible();
    expect(modal.getByText("Target").nextElementSibling).toHaveTextContent(shown);
    if (written) {
      expect(modal.getByText("Action as written").nextElementSibling?.textContent).toBe(`Restart ${target}`);
      expect(modal.getByText("Target as written").nextElementSibling?.textContent).toBe(target);
    } else expect(modal.queryByText(/as written$/)).toBeNull();
  });

  const githubPush = () => exceptionCard("loose", {
    exception: {
      thread: "worker", project: "widgets", request: "push-1", expiresAt: "2026-12-01T11:30:00Z",
      scope: { kind: "githubPush", repo: "acme/widgets", branch: "ci/check-inputs", login: "owner", before: "new", head: "a".repeat(40), reason: "Workflow changes need your approval." },
      review: { base: "b".repeat(40), commits: 2, files: 1, workflows: true },
    },
  });

  it("distinguishes a new branch from an existing tip and shows its review base", async () => {
    const { user } = await mount(boardState({ cards: [githubPush()] }));
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    const modal = within(screen.getByRole("dialog"));
    expect(modal.getByText("Create a branch as @owner?")).toBeVisible();
    expect(modal.getByText("Must be absent")).toBeVisible();
    expect(modal.getByText("Base").nextElementSibling).toHaveTextContent("b".repeat(40));
    expect(modal.getByText("Push").nextElementSibling).toHaveTextContent("a".repeat(40));
    expect(modal.getByText("2 commits, 1 file in the final diff")).toBeVisible();
    expect(modal.getByText(/Git locks only the branch tip/)).toHaveTextContent("See Activity for the result.");
  });

  it.each(["expired", "missing review"] as const)("keeps denial available on a push with %s", async (why) => {
    const item = githubPush();
    if (why === "expired") item.exception!.expiresAt = "2026-12-01T10:30:00Z";
    else delete item.exception!.review;
    const { user, api } = await mount(boardState({ cards: [item] }));
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    const modal = within(screen.getByRole("dialog"));
    expect(modal.getByRole("button", { name: "Push once as @owner" })).toBeDisabled();
    expect(modal.getByRole("status")).toHaveTextContent(why === "expired" ? "expired" : "review is missing");
    await user.click(modal.getByRole("button", { name: "Deny" }));
    expect(api.decideException).toHaveBeenCalledExactlyOnceWith(item, "deny");
  });

  it.each([
    ["unchanged", "Inspan made no update."],
    ["rejected", "Push rejected. Check repository rules."],
    ["stopped", "Push stopped before sending. Check repository rules."],
  ] as const)("explains a push that finished as %s without offering a retry", async (status, message) => {
    const item = githubPush();
    const decide = vi.fn<BoardApi["decideException"]>(async () => ({ request: "push-1", status, detail: "Check repository rules." }));
    const { user } = await mount(boardState({ cards: [item] }), { api: { decideException: decide } });
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    const modal = within(screen.getByRole("dialog"));
    const push = modal.getByRole("button", { name: "Push once as @owner" });
    await user.click(push);
    await tick(0);
    expect(modal.getByRole("status")).toHaveTextContent(message);
    expect(push).toBeDisabled();
    expect(decide).toHaveBeenCalledExactlyOnceWith(item, "push");
  });

  it.each(["lost response", "unconfirmed", "wrong request", "wrong decision"] as const)("does not offer a second push after %s", async (why) => {
    const item = githubPush();
    const decide = vi.fn<BoardApi["decideException"]>(async () => {
      if (why === "lost response") throw new ApiError("network", "Connection lost");
      if (why === "wrong request") return { request: "old", status: "pushed" };
      return { request: "push-1", status: why === "unconfirmed" ? "unconfirmed" : "approved" };
    });
    const { user } = await mount(boardState({ cards: [item] }), { api: { decideException: decide } });
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    const modal = within(screen.getByRole("dialog"));
    const push = modal.getByRole("button", { name: "Push once as @owner" });
    await user.click(push);
    await tick(0);
    expect(modal.getByRole("status")).toHaveTextContent("GitHub push unconfirmed. Check the remote branch");
    expect(push).toBeDisabled();
    expect(modal.getByRole("button", { name: "Deny" })).toBeDisabled();
    expect(decide).toHaveBeenCalledExactlyOnceWith(item, "push");
  });

  it("keeps a refused exception open and never answers a replacement with the same short id", async () => {
    const item = exceptionCard("loose");
    const { api, user, emit } = await mount(boardState({ cards: [item] }), {
      api: { decideException: vi.fn(async () => { throw new ApiError("http", "Pair your browser first", 403); }) },
    });
    await user.click(screen.getByRole("button", { name: "Review exception" }));
    await user.click(screen.getByRole("button", { name: "Approve once" }));
    await tick(0);
    expect(within(screen.getByRole("dialog")).getByRole("alert")).toHaveTextContent("Pair your browser first");
    await emit(boardState({ cards: [exceptionCard("loose", { token: "new" })] }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(api.decideException).toHaveBeenCalledTimes(1);
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("shows a single-line all-clear strip when nothing waits", async () => {
    await mount(boardState());
    expect(screen.getByText("No decisions due.")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 All clear clear");
  });

  it("names a GitLab merge request on its merge tile", async () => {
    const url = "https://gitlab.acme.example/group/gizmo/-/merge_requests/48";
    const text = `**ACTION NEEDED:** merge #48 at head d4db97c: reply "merge", or review it first, here: ${url}`;
    await mount(boardState({ cards: [card({ label: "gizmo#7", repo: "group/gizmo", text })] }));
    const c = screen.getByRole("article", { name: /^gizmo#7, Merge MR !48 on GitLab at head d4db97c\b/ });
    expect(within(c).getByText("MR gitlab.acme.example/group/gizmo!48")).toHaveClass("nc-pr");
    expect(c).not.toHaveTextContent(/PR #|GitHub/);
  });

  it("names a merge tile's change from its here link, not an earlier link", async () => {
    const url = "https://gitlab.acme.example/group/gizmo/-/merge_requests/48";
    const text = `**ACTION NEEDED:** merge #48 at head d4db97c (ported from https://github.com/acme/widgets/pull/12): reply "merge", or review it first, here: ${url}`;
    await mount(boardState({ cards: [card({ label: "gizmo#7", repo: "group/gizmo", text })] }));
    expect(within(screen.getByRole("article", { name: /^gizmo#7, / })).getByText("MR gitlab.acme.example/group/gizmo!48")).toHaveClass("nc-pr");
  });

  it("renders a tile with its number, repo, kind, ask, age and answers", async () => {
    await mount(boardState({ cards: [card()] }));
    const c = screen.getByRole("article", { name: "widgets#12, Merge PR #81 at d4db97c? Checks are green." });
    expect(within(c).getByText("#12")).toHaveClass("nc-num");
    expect(within(c).getByText("widgets")).toHaveClass("nc-repo");
    expect(within(c).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
    expect(within(c).getByText("Merge PR #81 at d4db97c? Checks are green.")).toBeInTheDocument();
    expect(within(c).getByText("30m")).toHaveAttribute("title", "2026-12-01 03:00");
    expect(within(c).getByRole("button", { name: "merge, reply to c1 widgets#12" })).toBeInTheDocument();
    expect(within(c).getByRole("button", { name: "hold, reply to c1 widgets#12" })).toBeInTheDocument();
    expect(within(c).queryByText("Merge gate")).not.toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("1 Waiting gate");
  });

  it("offers an open-issue card's answers though its ticket has closed", async () => {
    const text = 'acme/widgets#12 is still open (https://github.com/acme/widgets/issues/12): close it and reply "closed it", or reply what remains';
    const open = { issue: "acme/widgets#12", ticket: "thread-1" };
    await mount(boardState({ cards: [card({ kind: "report", ticket: null, text, options: ["closed it", "launch again"], openIssue: open })] }));
    const c = screen.getByRole("article", { name: /^widgets#12, / });
    expect(within(c).getByRole("button", { name: "closed it, reply to c1 widgets#12" })).toBeInTheDocument();
    expect(within(c).getByRole("button", { name: "launch again, reply to c1 widgets#12" })).toBeInTheDocument();
    expect(within(c).getByRole("button", { name: "Reply in your own words to c1 widgets#12" })).toBeInTheDocument();
  });

  it("leads a tile with the ticket's title and drops the merge prompt its kind and button say", async () => {
    const tree = [{ thread: "thread-1", label: "widgets#12", title: "widgets#12: Publish the setup skill" }];
    await mount(
      boardState({
        tree,
        cards: [card({ options: ["merge"], text: 'reply "merge" to merge #12 PR 5/6 #63 (skills install guide in the README), or review it first, here: https://github.com/acme/widgets/pull/63' })],
      }),
    );
    const c = screen.getByRole("article", { name: "widgets#12, Publish the setup skill" });
    expect(within(c).getByText("PR acme/widgets#63")).toHaveClass("nc-pr");
    expect(within(c).getByText("Publish the setup skill")).toHaveClass("nc-title");
    expect(within(c).getByText("Skills install guide in the README.")).toHaveClass("nc-q");
  });

  it("names the merge by the PR its review link points at, not an earlier PR in the prompt", async () => {
    await mount(
      boardState({
        cards: [card({ options: ["merge"], text: 'Reply "merge" to merge #81 once [PR #60](https://github.com/acme/widgets/pull/60) has landed, here: https://github.com/acme/widgets/pull/81' })],
      }),
    );
    const c = screen.getByRole("article");
    expect(within(c).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
    expect(c.querySelectorAll(".nc-pr")).toHaveLength(1);
    expect(within(c).getByRole("link", { name: "PR #60" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/60");
  });

  it("links the menu to the same PR the kind names, and ignores links inside other replies", async () => {
    const { user } = await mount(
      boardState({
        cards: [
          card({ id: "c1", options: ["merge"], text: 'Reply "merge" to merge #81 once [PR #60](https://github.com/acme/widgets/pull/60) has landed, here: [PR #81](https://github.com/acme/widgets/pull/81)' }),
          card({ id: "c2", token: "t2", options: ["merge", "hold here: https://github.com/acme/widgets/pull/60"], text: 'Reply "merge" to merge PR #81, or "hold here: https://github.com/acme/widgets/pull/60" to wait, here: https://github.com/acme/widgets/pull/81' }),
        ],
      }),
    );
    expect(within(document.querySelector<HTMLElement>('article[data-card="c1"]')!).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
    expect(document.querySelector('article[data-card="c2"] .nc-target')).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/widgets#60? See Full message.");
    for (const id of ["c1", "c2"]) {
      const c = document.querySelector<HTMLElement>(`article[data-card="${id}"]`)!;
      await user.click(within(c).getByRole("button", { name: `More for ${id} widgets#12` }));
      expect(screen.getByRole("menuitem", { name: `Review PR #81 for ${id} widgets#12` })).toBeInTheDocument();
      await user.keyboard("{Escape}");
    }
  });

  it("takes the review link from the prose, not a code example or an angle-bracket link", async () => {
    const { user } = await mount(
      boardState({
        cards: [card({ options: ["merge"], text: 'Reply "merge" to merge PR #81; a reply looks like `here: [PR #60](https://github.com/acme/widgets/pull/60)`, here: [PR #81](<https://github.com/acme/widgets/pull/81>)' })],
      }),
    );
    const c = screen.getByRole("article");
    expect(within(c).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
    await user.click(within(c).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Review PR #81 for c1 widgets#12" })).toBeInTheDocument();
  });

  it("reviews the PR its data names when the card text lost the link", async () => {
    const { user } = await mount(
      boardState({
        cards: [card({ kind: "report", text: "acme/widgets#81 conflicts with its base branch at 1111111: rebase it on its base branch, here: https://github.com/acme/wid…", prUrl: "https://github.com/acme/widgets/pull/81" })],
      }),
    );
    const c = screen.getByRole("article");
    await user.click(within(c).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Review PR #81 for c1 widgets#12" })).toBeInTheDocument();
  });

  it("reviews the gate's own here link over the PR its worker opened", async () => {
    const { user } = await mount(
      boardState({
        cards: [card({ options: ["open the PR"], text: '**ACTION NEEDED:** reply "open the PR" to open it, here: https://github.com/acme/widgets/issues/51', prUrl: "https://github.com/acme/widgets/pull/81" })],
      }),
    );
    const c = screen.getByRole("article");
    expect(within(c).getByRole("link", { name: "Open PR acme/widgets#81" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    await user.click(within(c).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Open issue #51 for c1 widgets#12" })).toBeInTheDocument();
  });

  it("ignores here: inside code and keeps a backticked link right after here:", async () => {
    const { user } = await mount(
      boardState({
        cards: [
          card({ id: "c1", options: ["merge"], text: 'Reply "merge" to merge PR #81; paste here: `look here: [PR #60](https://github.com/acme/widgets/pull/60)`, review here: [PR #81](https://github.com/acme/widgets/pull/81)' }),
          card({ id: "c2", token: "t2", options: ["merge"], text: 'Reply "merge" to merge PR #81, see https://github.com/acme/widgets/pull/60, review here: `https://github.com/acme/widgets/pull/81`' }),
        ],
      }),
    );
    for (const id of ["c1", "c2"]) {
      const c = document.querySelector<HTMLElement>(`article[data-card="${id}"]`)!;
      expect(within(c).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
      await user.click(within(c).getByRole("button", { name: `More for ${id} widgets#12` }));
      expect(screen.getByRole("menuitem", { name: `Review PR #81 for ${id} widgets#12` })).toBeInTheDocument();
      await user.keyboard("{Escape}");
    }
  });

  it("reads a here link inside bold prose", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "c1", options: ["merge"], text: 'Reply "merge" after [PR #60](https://github.com/acme/widgets/pull/60) lands, **review here: [PR #81](https://github.com/acme/widgets/pull/81)**' }),
          card({ id: "c2", token: "t2", options: ["merge"], text: 'Reply "merge" after [PR #60](https://github.com/acme/widgets/pull/60) lands, **review here:** [PR #81](https://github.com/acme/widgets/pull/81)' }),
        ],
      }),
    );
    for (const a of screen.getAllByRole("article")) expect(within(a).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
  });

  it("keeps a merge prompt whose number is neither the ticket nor the PR", async () => {
    await mount(
      boardState({
        cards: [card({ options: ["merge"], text: 'Reply "merge" to merge #44 after the release, here: https://github.com/acme/widgets/pull/81' })],
      }),
    );
    const c = screen.getByRole("article");
    expect(within(c).getByText("PR acme/widgets#81")).toHaveClass("nc-pr");
    expect(c.textContent).toContain("#44");
  });

  it("keeps a question's ask without the reply the button already says", async () => {
    const tree = [{ thread: "thread-1", label: "widgets#2", title: "widgets#2: Release builds" }];
    await mount(
      boardState({
        tree,
        cards: [card({ label: "widgets#2", options: ["windows ready"], text: 'get a signing identity per the checklist, then reply "windows ready" and I launch the signing PR, here: https://github.com/acme/widgets/issues/51' })],
      }),
    );
    const c = screen.getByRole("article", { name: "widgets#2, Release builds" });
    expect(within(c).queryByText("Question")).not.toBeInTheDocument();
    expect(c.querySelector(".nc-tags")).toBeNull();
    expect(within(c).getByText("Get a signing identity per the checklist, and I launch the signing PR.")).toBeInTheDocument();
  });

  it("shows the PR a choice gate is about as a pill, linked when its URL is known", async () => {
    const text = '**ACTION NEEDED:** settle HeyDeer\'s High finding on PR #152: reply "fix it" or "ship as is"';
    const onInspect = vi.fn();
    const { user } = await mount(
      boardState({
        cards: [
          card({ id: "c1", options: ["fix it", "ship as is"], text }),
          card({ id: "c2", token: "t2", options: ["fix it", "ship as is"], text: '**ACTION NEEDED:** settle the open finding: reply "fix it" or "ship as is"', prUrl: "https://github.com/acme/widgets/pull/152" }),
        ],
      }),
      { onInspect },
    );
    const [plainTile, linked] = screen.getAllByRole("article");
    expect(within(plainTile!).getByText("PR acme/widgets#152")).toHaveClass("nc-pr");
    expect(within(plainTile!).queryByRole("link", { name: "Open PR acme/widgets#152" })).toBeNull();
    for (const a of [plainTile!, linked!]) {
      expect(within(a).queryByText("Question")).not.toBeInTheDocument();
      expect(a.querySelector(".nc-kind")).toBeNull();
    }
    const pill = within(linked!).getByRole("link", { name: "Open PR acme/widgets#152" });
    expect(pill).toHaveClass("nc-pr");
    expect(pill).toHaveAttribute("href", "https://github.com/acme/widgets/pull/152");
    expect(pill).toHaveAttribute("target", "_blank");
    await user.click(pill);
    expect(onInspect).not.toHaveBeenCalled();
    await user.click(within(linked!).getByText("PR acme/widgets#152").closest("p")!);
    expect(onInspect).toHaveBeenCalledWith({ kind: "card", key: "c2" }, linked);
  });

  it("links a GitLab merge tile's pill to its merge request", async () => {
    const url = "https://gitlab.acme.example/group/gizmo/-/merge_requests/48";
    await mount(boardState({ cards: [card({ label: "gizmo#7", repo: "group/gizmo", text: `**ACTION NEEDED:** merge #48 at head d4db97c: reply "merge", here: ${url}` })] }));
    expect(screen.getByRole("link", { name: "Open MR gitlab.acme.example/group/gizmo!48" })).toHaveAttribute("href", url);
  });

  it("points the pill at the PR the ask names, not an older one in the evidence", async () => {
    const url = "https://github.com/acme/widgets/pull/12";
    const text = `Old run, here: https://github.com/acme/widgets/pull/11. Review ${url} now, or wait?`;
    await mount(boardState({ cards: [card({ options: [], text, prUrl: "https://github.com/acme/widgets/pull/11" })] }));
    expect(screen.getByRole("link", { name: "Open PR acme/widgets#12" })).toHaveAttribute("href", url);
  });

  it("keeps the whole ask URL for the pill when the card text has CRLF line endings", async () => {
    const url = "https://github.com/acme/widgets/pull/12";
    const text = `Previous https://github.com/acme/widgets/pull/1\r\nACTION NEEDED: review ${url}`;
    await mount(boardState({ cards: [card({ options: [], text, prUrl: url })] }));
    expect(screen.getByRole("link", { name: "Open PR acme/widgets#12" })).toHaveAttribute("href", url);
  });

  it("shows no pill when the card names two PRs and has no PR of its own", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "c1", options: ["first", "second"], text: '**ACTION NEEDED:** pick which lands first, PR #60 or PR #61: reply "first" or "second"' }),
          card({ id: "c2", token: "t2", options: ["60", "61"], text: 'pick which of PR #60 and PR #61 to merge first: reply "60" or "61"' }),
          card({ id: "c3", token: "t3", kind: "report", options: [], text: "Both https://github.com/acme/widgets/pull/152 and https://github.com/acme/gizmo/pull/152 fail the same check." }),
          card({ id: "c4", token: "t4", options: ["github", "gitlab"], text: 'pick PR #48 or MR !48 to land first: reply "github" or "gitlab"' }),
          card({ id: "c5", token: "t5", options: ["a", "b"], text: 'land [[pr:widgets#48]] or [[pr:gizmo#48]] first: reply "a" or "b"' }),
          card({ id: "c6", token: "t6", kind: "report", options: [], text: "Both https://github.com/acme/widgets/pull/48 and https://git.acme.example/acme/widgets/pull/48 fail." }),
          card({ id: "c7", token: "t7", kind: "report", options: [], text: "[[pr:gizmo#48]] reverts https://github.com/acme/widgets/pull/48." }),
        ],
      }),
    );
    for (const a of screen.getAllByRole("article")) expect(a.querySelector(".nc-pr")).toBeNull();
  });

  it("keeps the owner and repository on another repository's pull request", async () => {
    await mount(
      boardState({
        cards: [card({ id: "c1", repo: "acme/catalog", label: "catalog#48", ticket: "th-48", text: "Merge https://github.com/acme/storefront/pull/807 at abc1234?" })],
      }),
    );
    const c = document.querySelector<HTMLElement>('article[data-card="c1"]')!;
    expect(within(c).getByRole("link", { name: "Open PR acme/storefront#807" })).toHaveAttribute("href", "https://github.com/acme/storefront/pull/807");
    expect(c).toHaveTextContent("Merge PR acme/storefront#807 at abc1234?");
    expect(c).not.toHaveTextContent(/PR #807/);
  });

  it("names the PR a qualified token or MR names, never a different change the card carries", async () => {
    const tree = [ticket(13, { repo: "acme/gizmo", issue: "acme/gizmo#13", label: "gizmo#13", pr: pr(48, { url: "https://github.com/acme/gizmo/pull/48" }) })];
    const widgets48 = "https://github.com/acme/widgets/pull/48";
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "c1", options: ["a"], text: 'settle [[pr:gizmo#48]] (PR #48): reply "a"', prUrl: widgets48 }),
          card({ id: "c2", token: "t2", options: ["a"], text: 'settle [[pr: gizmo#48 ]]: reply "a"' }),
          card({ id: "c3", token: "t3", options: ["a"], text: 'settle MR !48: reply "a"', prUrl: widgets48 }),
        ],
      }),
    );
    for (const id of ["c1", "c2"]) {
      const c = document.querySelector<HTMLElement>(`article[data-card="${id}"]`)!;
      expect(within(c).getByRole("link", { name: "Open PR acme/gizmo#48" })).toHaveAttribute("href", "https://github.com/acme/gizmo/pull/48");
    }
    const mr = document.querySelector<HTMLElement>('article[data-card="c3"]')!;
    expect(mr.querySelector(".nc-target")).toHaveTextContent("Which one: MR !48 or PR acme/widgets#48? See Full message.");
    expect(within(mr).queryByRole("link", { name: /^Open (PR|MR)/ })).toBeNull();
  });

  it("links a bare PR number through the board's PR in the card's repo", async () => {
    const tree = [ticket(12, { thread: "thread-1", workers: [worker("w-12", { pr: pr(152) })] })];
    await mount(boardState({ tree, cards: [card({ options: ["fix it", "ship as is"], text: '**ACTION NEEDED:** settle the High finding on PR #152: reply "fix it" or "ship as is"' })] }));
    expect(screen.getByRole("link", { name: "Open PR acme/widgets#152" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/152");
  });

  it("links a GitLab MR through the board when another repo or host shares its name and number", async () => {
    const gl = "https://gitlab.acme.example";
    const tree = [
      ticket(13, { repo: "other/widgets", issue: "other/widgets#13", label: "widgets#13", pr: pr(48, { url: `${gl}/other/widgets/-/merge_requests/48` }) }),
      ticket(14, { repo: "group/widgets", issue: "group/widgets#14", label: "widgets#14", pr: pr(48, { url: "https://gitlab.other.example/group/widgets/-/merge_requests/48" }) }),
      ticket(15, { repo: "group/widgets", issue: "group/widgets#15", label: "widgets#15", pr: pr(48, { url: `${gl}/group/widgets/-/merge_requests/48` }) }),
    ];
    await mount(boardState({ tree, cards: [card({ repo: "gitlab.acme.example/group/widgets", options: ["ok"], text: 'settle MR !48: reply "ok"' })] }));
    expect(screen.getByRole("link", { name: "Open MR gitlab.acme.example/group/widgets!48" })).toHaveAttribute("href", `${gl}/group/widgets/-/merge_requests/48`);
  });

  it("keeps a card's own complete link in More over the PR it carries", async () => {
    const { user } = await mount(
      boardState({ cards: [card({ kind: "blocker", options: [], text: "CI failed on the build job, see https://ci.acme.example/runs/9 and retry", prUrl: "https://github.com/acme/widgets/pull/81" })] }),
    );
    await user.click(within(screen.getByRole("article")).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Open link for c1 widgets#12" })).toHaveAttribute("href", "https://ci.acme.example/runs/9");
  });

  it("never links a pill to a PR the card's refs do not all match", async () => {
    const gl = "https://gitlab.acme.example";
    const tree = [
      ticket(13, { repo: "other/widgets", issue: "other/widgets#13", label: "widgets#13", pr: pr(152, { url: "https://github.com/other/widgets/pull/152" }) }),
      ticket(14, { repo: "acme/gizmo", issue: "acme/gizmo#14", label: "gizmo#14", pr: pr(49, { url: "https://github.com/acme/gizmo/pull/49" }) }),
      ticket(15, { repo: "group/gizmo", issue: "group/gizmo#15", label: "gizmo#15", pr: pr(48, { url: `${gl}/group/gizmo/-/merge_requests/48` }) }),
    ];
    const { user } = await mount(
      boardState({
        tree,
        cards: [
          card({ id: "c1", options: ["ok"], text: 'reply "ok", here: https://github.com/Acme/Widgets/pull/15...', prUrl: "https://github.com/acme/widgets/pull/152" }),
          card({ id: "c2", token: "t2", options: ["ok"], text: 'reply "ok", here: https://github.com/acme/widgets/pull/15...' }),
          card({ id: "c3", token: "t3", kind: "report", options: [], text: `Both ${gl}/team/widgets/-/merge_requests/48 and ${gl}/acme/team/widgets/-/merge_requests/48 fail.` }),
          card({ id: "c4", token: "t4", options: ["ok"], text: 'settle [[pr:team/widgets#48]]: reply "ok"', prUrl: `${gl}/acme/team/widgets/-/merge_requests/48` }),
          card({ id: "c5", token: "t5", options: ["ok"], text: 'settle PR #152: reply "ok"' }),
          card({ id: "c6", token: "t6", options: ["ok"], text: 'settle [[pr:#49]] ([[pr:gizmo#49]]): reply "ok"' }),
          card({ id: "c7", token: "t7", repo: "gitlab.acme.example/group/gizmo", options: ["ok"], text: 'settle MR !48: reply "ok"' }),
        ],
      }),
    );
    await user.click(screen.getByRole("button", { name: "Show all 7" }));
    const tile = (id: string) => document.querySelector<HTMLElement>(`article[data-card="${id}"]`)!;
    expect(within(tile("c1")).getByRole("link", { name: "Open PR acme/widgets#152" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/152");
    expect(tile("c2").querySelector(".nc-pr")).toBeNull();
    expect(tile("c3").querySelector(".nc-pr")).toBeNull();
    expect(within(tile("c4")).queryByRole("link")).toBeNull();
    expect(within(tile("c5")).getByText("PR acme/widgets#152")).toHaveClass("nc-pr");
    expect(within(tile("c5")).queryByRole("link", { name: "Open PR acme/widgets#152" })).toBeNull();
    expect(within(tile("c6")).getByRole("link", { name: "Open PR acme/gizmo#49" })).toHaveAttribute("href", "https://github.com/acme/gizmo/pull/49");
    expect(within(tile("c7")).getByRole("link", { name: "Open MR gitlab.acme.example/group/gizmo!48" })).toHaveAttribute("href", `${gl}/group/gizmo/-/merge_requests/48`);
  });

  it("opens the PR a card carries from More when the text's own PR link is cut short", async () => {
    const { user } = await mount(
      boardState({ cards: [card({ options: ["ok"], text: 'see https://ci.acme.example/runs/9, then reply "ok", here: https://github.com/acme/widgets/pull/15...', prUrl: "https://github.com/acme/widgets/pull/152" })] }),
    );
    await user.click(within(screen.getByRole("article")).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Review PR #152 for c1 widgets#12" })).toBeInTheDocument();
  });

  it("offers no link from More when the text's only PR link is cut short", async () => {
    const { user } = await mount(boardState({ cards: [card({ options: ["ok"], text: 'reply "ok", here: https://github.com/acme/widgets/pull/15...' })] }));
    await user.click(within(screen.getByRole("article")).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Full message for c1 widgets#12" })).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: /Review PR/ })).toBeNull();
  });

  it("names answers with the same words apart and sends the one that was picked", async () => {
    const options = ["[Deploy](https://a.example)", "[Deploy](https://b.example)"];
    const { user } = await mount(boardState({ cards: [card({ options, text: "Which one?" })] }));
    await user.click(screen.getByRole("button", { name: "Deploy (https://b.example), reply to c1 widgets#12" }));
    expect(screen.getByRole("article")).toHaveTextContent("Sending “Deploy (https://b.example)” to widgets#12");
    expect(screen.getByRole("button", { name: "Undo reply “Deploy (https://b.example)” to c1" })).toBeInTheDocument();
  });

  it("keeps a gate's own PR when it says merge next to an issue number", async () => {
    await mount(
      boardState({
        cards: [card({ options: ["wait", "merge after"], text: 'reply "wait", or "merge after" once issue #51 is resolved', prUrl: "https://github.com/acme/widgets/pull/152" })],
      }),
    );
    expect(screen.getByRole("link", { name: "Open PR acme/widgets#152" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/152");
    expect(screen.queryByText("PR #51")).not.toBeInTheDocument();
  });

  it("names a merge gate's PR from its data when the card text cut its here link short", async () => {
    const { user } = await mount(
      boardState({
        cards: [card({ options: ["merge"], text: 'reply "merge" to merge #152 at head d4db97c, here: https://github.com/acme/widgets/pull/15...', prUrl: "https://github.com/acme/widgets/pull/152" })],
      }),
    );
    const c = screen.getByRole("article");
    expect(within(c).getByRole("link", { name: "Open PR acme/widgets#152" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/152");
    await user.click(within(c).getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getByRole("menuitem", { name: "Review PR #152 for c1 widgets#12" })).toBeInTheDocument();
  });

  it("names the follow-up PR a gate's token points at over its worker's first PR, linked from the board", async () => {
    const text = '**ACTION NEEDED:** settle the open finding on [[pr:widgets#152]]: reply "fix it" or "ship as is"';
    const tree = [ticket(12, { thread: "thread-1", workers: [worker("w-12", { pr: pr(152) })] })];
    await mount(boardState({ tree, cards: [card({ options: ["fix it", "ship as is"], text, prUrl: "https://github.com/acme/widgets/pull/81" })] }));
    const c = screen.getByRole("article");
    expect(within(c).getByRole("link", { name: "Open PR acme/widgets#152" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/152");
    expect(within(c).queryByText("PR #81")).not.toBeInTheDocument();
  });

  it("shows no reply on a report with no ticket and labels its kind Report", async () => {
    await mount(boardState({ cards: [card({ kind: "report", label: null, ticket: null, options: [], text: "Nightly run finished." })] }));
    const c = screen.getByRole("article", { name: "No ticket, Nightly run finished." });
    expect(within(c).getByText("Report")).toBeInTheDocument();
    expect(within(c).queryByRole("button", { name: /reply/i })).not.toBeInTheDocument();
    await userEvent.setup({ delay: null, advanceTimers: (ms) => vi.advanceTimersByTime(ms) }).click(within(c).getByRole("button", { name: "More for c1" }));
    expect(screen.queryByRole("menuitem", { name: /Reply in your own words/ })).not.toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Dismiss c1" })).toBeInTheDocument();
  });

  it("marks a blocker's kind in words and keeps two asks on one ticket apart", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "c1", options: ["merge"], text: "Merge #63 at d4db97c?" }),
          card({ id: "c2", options: ["merge"], text: "Merge #64 at d4db97c?", token: "t2" }),
          card({ id: "c3", kind: "blocker", text: "Sign in again", token: "t3" }),
        ],
      }),
    );
    const [first, ...rest] = screen.getAllByRole("article");
    expect(within(first!).getByText("Blocker")).toHaveClass("is-fail");
    expect(rest.map((a) => a.querySelector(".nc-kind"))).toEqual([null, null]);
    expect(rest.map((a) => a.querySelector(".nc-pr")?.textContent)).toEqual(["PR acme/widgets#63", "PR acme/widgets#64"]);
  });

  it("walks the more menu with arrow keys and returns focus on Escape", async () => {
    const { user } = await mount(boardState({ cards: [card({ link: "https://app.t3.codes/threads/p/t" })] }));
    const more = screen.getByRole("button", { name: "More for c1 widgets#12" });
    expect(more).toHaveAttribute("aria-haspopup", "menu");
    await user.click(more);
    expect(more).toHaveAttribute("aria-expanded", "true");
    const items = screen.getAllByRole("menuitem");
    expect(items.map((i) => i.textContent)).toEqual(["Full message", "Open the thread", "Reply in your own words", "Discuss this card", "Snooze 1 hour", "Snooze 4 hours", "Snooze until tomorrow 09:00", "Snooze until…", "Dismiss"]);
    expect(items[0]).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(items[1]).toHaveFocus();
    await user.keyboard("{ArrowUp}{ArrowUp}");
    expect(items[8]).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(more).toHaveFocus();
  });

  it("portals the more menu to the body, outside the card and the pane", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    const menu = screen.getByRole("menu", { name: "More for c1 widgets#12" });
    expect(menu.parentElement).toBe(document.body);
    expect(screen.getByRole("article").contains(menu)).toBe(false);
  });

  it("keeps the more menu by its button on a scroll and closes it once the button leaves the pane", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    const more = screen.getByRole("button", { name: "More for c1 widgets#12" });
    await user.click(more);
    fireEvent.scroll(screen.getByRole("article"));
    expect(screen.getByRole("menu")).toBeInTheDocument();
    const body = screen.getByRole("article").closest<HTMLElement>(".nc-pane")!;
    body.classList.add("pane-body");
    vi.spyOn(body, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 0, y: 100, width: 400, height: 200 }));
    vi.spyOn(more, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 300, y: 40, width: 32, height: 32 }));
    fireEvent.scroll(body);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("keeps the more menu on a window resize and closes it onto More once the resize hides the button", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    const more = screen.getByRole("button", { name: "More for c1 widgets#12" });
    await user.click(more);
    expect(screen.getAllByRole("menuitem")[0]).toHaveFocus();
    fireEvent(window, new Event("resize"));
    expect(screen.getByRole("menu")).toBeInTheDocument();
    const body = screen.getByRole("article").closest<HTMLElement>(".nc-pane")!;
    body.classList.add("pane-body");
    vi.spyOn(body, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 0, y: 100, width: 400, height: 200 }));
    vi.spyOn(more, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 300, y: 40, width: 32, height: 32 }));
    fireEvent(window, new Event("resize"));
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(more).toHaveAttribute("aria-expanded", "false");
    expect(more).toHaveFocus();
  });

  it("opens the reply box from the reply icon beside Full message", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    const c = screen.getByRole("article");
    const reply = within(c).getByRole("button", { name: "Reply in your own words to c1 widgets#12" });
    expect(reply.closest(".nc-quick")).toBe(within(c).getByRole("button", { name: "Open full message" }).closest(".nc-quick"));
    await user.click(reply);
    expect(within(c).getByRole("textbox", { name: "Reply to c1 widgets#12" })).toHaveFocus();
  });

  it("shows no reply icon on a card with no ticket", async () => {
    await mount(boardState({ cards: [card({ ticket: null })] }));
    expect(screen.queryByRole("button", { name: /^Reply in your own words/ })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open full message" })).toBeInTheDocument();
  });

  describe("open-thread icon", () => {
    const THREAD = "https://app.t3.codes/threads/p/t";
    const desktop = { ...boardState().service, openLinks: "desktop" as const };
    const tipOf = (el: HTMLElement) => el.closest(".icon-btn-wrap")!.querySelector(".icon-btn-tip");

    it("sits beside Full message and opens the card's thread with no menu", async () => {
      const { api, user } = await mount(boardState({ service: desktop, cards: [card({ link: THREAD })] }));
      const c = screen.getByRole("article");
      const open = within(c).getByRole("link", { name: "Open thread widgets#12 for c1" });
      expect(open).toHaveAttribute("href", THREAD);
      expect(open).toHaveClass("icon-btn", "nc-btn", "nc-quiet", "nc-thr");
      expect(open.closest(".nc-quick")).toBe(within(c).getByRole("button", { name: "Open full message" }).closest(".nc-quick"));
      expect(open.querySelector(".icon-btn-text")).toHaveTextContent(/^Open the thread$/);
      expect(tipOf(open)).toHaveTextContent(/^Open the thread$/);
      await user.click(open);
      expect(api.openLink).toHaveBeenCalledWith(THREAD);
      expect(screen.queryByRole("menu")).toBeNull();
      await tick(10_000);
      expect(api.answerCard).not.toHaveBeenCalled();
    });

    it("names the worker in its label and tooltip when the card has one", async () => {
      await mount(boardState({ cards: [card({ link: THREAD, worker: { thread: "w-2", label: "widgets#12 PR 2/4", link: null, gate: "merge" } })] }));
      const open = screen.getByRole("link", { name: "Open thread widgets#12 PR 2/4 for c1" });
      expect(open.querySelector(".icon-btn-text")).toHaveTextContent(/^Open widgets#12 PR 2\/4$/);
      expect(tipOf(open)).toHaveTextContent(/^Open widgets#12 PR 2\/4$/);
    });

    it("leaves a modified click to the browser", async () => {
      const { api } = await mount(boardState({ service: desktop, cards: [card({ link: THREAD })] }));
      const open = screen.getByRole("link", { name: "Open thread widgets#12 for c1" });
      for (const mod of [{ ctrlKey: true }, { metaKey: true }, { shiftKey: true }]) expect(fireEvent.click(open, mod)).toBe(true);
      expect(api.openLink).not.toHaveBeenCalled();
    });

    it("keeps the More menu's thread item", async () => {
      const { user } = await mount(boardState({ cards: [card({ link: THREAD })] }));
      await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
      expect(screen.getByRole("menuitem", { name: "Open thread widgets#12 for c1" })).toHaveAttribute("href", THREAD);
    });

    it("shows nothing on a card with no thread link or an unsafe one", async () => {
      await mount(boardState({ cards: [card({ id: "c1" }), card({ id: "c2", label: "widgets#13", link: "javascript:alert(1)" })] }));
      for (const c of screen.getAllByRole("article")) {
        expect(within(c).getByRole("button", { name: "Open full message" })).toBeInTheDocument();
        expect(within(c).queryByRole("link", { name: /^Open thread/ })).toBeNull();
        expect(c.querySelector(".nc-thr")).toBeNull();
      }
    });

    it("goes inert on a card kept after it closed", async () => {
      const v = fakeDictation("hold for now");
      const { api, user, emit } = await mount(boardState({ service: desktop, cards: [card({ link: THREAD })] }), { dictation: v.d });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await emit(boardState({ service: desktop, cards: [] }));
      const tile = screen.getByRole("article");
      expect(tile).toHaveAttribute("data-stale");
      expect(within(tile).queryByRole("link", { name: /^Open thread/ })).toBeNull();
      expect(within(tile).queryByRole("button", { name: /^Open thread/ })).toBeNull();
      const held = tile.querySelector<HTMLElement>(".nc-thr")!;
      expect(held.tagName).toBe("BUTTON");
      expect(held).toBeDisabled();
      expect(held).toHaveAttribute("aria-hidden", "true");
      expect(held).toHaveClass("nc-void");
      expect(held).not.toHaveAttribute("href");
      fireEvent.click(held);
      expect(api.openLink).not.toHaveBeenCalled();
    });
  });

  it("shows Full message under the ask on a long card", async () => {
    const tree = [{ thread: "thread-1", label: "widgets#12", title: "widgets#12: Publish" }];
    const { user } = await mount(boardState({ tree, cards: [card({ text: "Checks ran twice on the old head.\n**ACTION NEEDED:** reply \"merge\" to merge #81 (the docs fix), here: https://github.com/acme/widgets/pull/81" })] }));
    const full = screen.getByRole("button", { name: "Open full message" });
    expect(full).toHaveAttribute("aria-haspopup", "dialog");
    const note = screen.getByRole("article").querySelector(".nc-q")!;
    expect(note).toHaveTextContent("The docs fix.");
    expect(note.compareDocumentPosition(full) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await user.click(full);
    expect(screen.getByRole("dialog", { name: "widgets#12 Publish" })).toBeInTheDocument();
  });

  it("shows Full message on a short card, opens the dialog and gets focus back on close", async () => {
    const { api, user } = await mount(boardState({ cards: [card({ options: [], text: "Pick a name" })] }));
    const c = screen.getByRole("article");
    const full = within(c).getByRole("button", { name: "Open full message" });
    expect(full.closest(".nc-body")).not.toBeNull();
    expect(within(c).queryByRole("button", { name: /^Full ask/ })).toBeNull();
    await user.click(full);
    await tick(0);
    const dialog = screen.getByRole("dialog", { name: "widgets#12" });
    expect(api.message).toHaveBeenCalledWith("m1");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(full).toHaveFocus();
  });

  it("says the message did not load when its body is missing, and keeps the board", async () => {
    const { user } = await mount(boardState({ cards: [card()] }), { api: { message: vi.fn(async () => ({}) as never) } });
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    await tick(0);
    expect(within(screen.getByRole("dialog", { name: "widgets#12" })).getByText("no message body")).toBeInTheDocument();
    expect(screen.getByRole("article")).toBeInTheDocument();
  });

  it("shows Full message on a card without a message handle", async () => {
    const { api, user } = await mount(boardState({ cards: [card({ handle: null })] }));
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    await tick(0);
    expect(screen.getByRole("dialog", { name: "widgets#12" })).toBeInTheDocument();
    expect(api.message).not.toHaveBeenCalled();
  });

  it("draws board reference tokens on the tile and in the full message", async () => {
    const tree = [ticket(14, { thread: "th-14", label: "widgets#14", status: "running", link: "https://app.t3.codes/threads/p/th-14" })];
    const body = "Blocked on [[ticket:widgets#14]].\n\n**ACTION NEEDED:** reply \"merge\" to merge [[pr:widgets#81]] once [[ticket:widgets#14]] lands, here: https://github.com/acme/widgets/pull/81";
    const { user } = await mount(
      boardState({ tree, cards: [card({ text: "**ACTION NEEDED:** merge once [[ticket:widgets#14]] lands, here: https://github.com/acme/widgets/pull/81" })] }),
      { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } },
    );
    const c = screen.getByRole("article", { name: /^widgets#12, / });
    expect(c).toHaveAccessibleName(expect.stringContaining("widgets#14 lands"));
    expect(within(c).getByRole("link", { name: "Open thread widgets#14, running" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-14");
    expect(within(c).getByRole("link", { name: "Open thread widgets#14, running" })).toHaveAttribute("tabindex", "-1");
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    const d = await screen.findByRole("dialog", { name: "widgets#12" });
    await tick(0);
    expect(within(d).getAllByRole("link", { name: "Open thread widgets#14, running" }).length).toBeGreaterThan(0);
    for (const l of within(d).getAllByRole("link", { name: "Open thread widgets#14, running" })) expect(l).not.toHaveAttribute("tabindex");
    expect(d).not.toHaveTextContent("[[");
  });

  it("draws tokens in the full message's answer explanations", async () => {
    const tree = [ticket(17, { thread: "th-17", label: "widgets#17", status: "running", link: "https://app.t3.codes/threads/p/th-17" })];
    const body = '**ACTION NEEDED:** reply "merge" to include [[ticket:widgets#17]], or "hold" to stop, here: https://github.com/acme/widgets/pull/81';
    const { user } = await mount(boardState({ tree, cards: [card({ text: body })] }), { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    const d = await screen.findByRole("dialog", { name: "widgets#12" });
    await tick(0);
    const opts = within(d).getByRole("group", { name: "Answers" });
    expect(within(opts).getByRole("link", { name: "Open thread widgets#17, running" })).toBeInTheDocument();
    expect(opts).not.toHaveTextContent("[[");
  });

  it("sorts blockers first and counts them in the summary bar", async () => {
    await mount(boardState({ cards: [card(), card({ id: "c2", kind: "escalate", text: "Sign in again", token: "t2" })] }));
    const [first, second] = screen.getAllByRole("article");
    expect(first).toHaveAttribute("data-card", "c2");
    expect(second).toHaveAttribute("data-card", "c1");
    expect(within(first!).getByText("Escalated")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("2 1 blocker · 1 decision");
  });

  it("keeps blockers with one cause together, links each to the others, and answers each on its own", async () => {
    const cause = "main red: pools::the_default_claude_instance_reads_usage_through_a_t3code_server";
    const held = (id: string, label: string, ticket: string, at: string, ask: string) =>
      card({ id, label, ticket, at, kind: "blocker", ask, text: ask, handle: `m-${id}`, token: `tok-${id}`, options: ["fix main first", "merge past it"] });
    const cards = [
      held("a1", "widgets#843", "thread-1", "2026-12-01T10:00:00Z", "Fix main first, or merge #946 past it?"),
      held("a2", "widgets#950", "thread-2", "2026-12-01T10:01:00Z", "Renew the review credits?"),
      held("a3", "widgets#919", "thread-3", "2026-12-01T10:02:00Z", "Fix main first, or merge #944 past it?"),
    ].map((c) => (c.id === "a2" ? c : { ...c, cause }));
    const { api, user } = await mount(boardState({ cards, causes: [{ cause, cards: ["a1", "a3"] }] }));
    const tiles = screen.getAllByRole("article");
    expect(tiles.map((t) => t.getAttribute("data-card"))).toEqual(["a1", "a3", "a2"]);
    const [first, second, alone] = tiles as [HTMLElement, HTMLElement, HTMLElement];
    expect(within(first).getByText(`Same cause: ${cause}`)).toBeInTheDocument();
    expect(within(first).getByRole("button", { name: "Go to card a3 for widgets#919" })).toBeInTheDocument();
    expect(within(second).getByRole("button", { name: "Go to card a1 for widgets#843" })).toBeInTheDocument();
    expect(within(first).queryByRole("button", { name: /answer on a3/ })).toBeNull();
    expect(alone.querySelector(".nc-cause")).toBeNull();

    await user.click(within(first).getByRole("button", { name: "fix main first, reply to a1 widgets#843" }));
    await tick(5100);
    expect(api.answerCard).toHaveBeenCalledTimes(1);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "a1" }), { text: "fix main first" });

    await user.click(within(second).getByRole("button", { name: "Open full message" }));
    await tick(0);
    const dialog = screen.getByRole("dialog", { name: /widgets#919/ });
    const same = within(dialog).getByRole("region", { name: "Same cause" });
    expect(within(same).getByRole("button", { name: "Go to card a1 for widgets#843" })).toBeInTheDocument();
    expect(same).toHaveTextContent("Each card is answered on its own");
  });

  it("holds a one-click reply for the undo window, then sends it", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    const undo = screen.getByRole("button", { name: "Undo reply “merge” to c1" });
    expect(undo).toHaveFocus();
    expect(screen.getByText("Sending “merge” to widgets#12")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Sending “merge” to widgets#12 in 5 seconds. Undo to cancel.");
    await tick(4900);
    expect(api.answerCard).not.toHaveBeenCalled();
    await tick(200);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "merge" });
    expect(screen.getByText("Sent “merge” to widgets#12. Waiting for the ticket.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Undo/ })).not.toBeInTheDocument();
  });

  it("cancels the reply on Undo and sends nothing", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "hold, reply to c1 widgets#12" }));
    await tick(2000);
    await user.click(screen.getByRole("button", { name: /^Undo/ }));
    expect(screen.getByRole("status")).toHaveTextContent("Cancelled. Nothing was sent for c1.");
    expect(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" })).toHaveFocus();
    await tick(10000);
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("counts the undo bar down in place without replacing its nodes", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    const undo = screen.getByRole("button", { name: /^Undo/ });
    const fill = document.querySelector<HTMLElement>(".nc-undo-fill")!;
    const secs = document.querySelector<HTMLElement>(".nc-undo-secs")!;
    expect(secs).toHaveTextContent("5s");
    await tick(2500);
    expect(secs).toHaveTextContent("3s");
    expect(fill.style.transform).toMatch(/^scaleX\(0\.[45]\d*\)$/);
    expect(document.querySelector(".nc-undo-fill")).toBe(fill);
    expect(screen.getByRole("button", { name: /^Undo/ })).toBe(undo);
    expect(undo).toHaveFocus();
  });

  it.each([1, 2, 3, 60])("drains the undo bar over a %is window to empty as the reply goes", async (secs) => {
    const drains: { el: Element; keyframes: Keyframe[]; options: KeyframeAnimationOptions; startTime: number | null; cancel: () => void }[] = [];
    Object.defineProperty(Element.prototype, "animate", {
      configurable: true,
      value(this: Element, keyframes: Keyframe[], options: KeyframeAnimationOptions) {
        const drain = { el: this, keyframes, options, startTime: null as number | null, cancel: vi.fn() };
        drains.push(drain);
        return drain;
      },
    });
    try {
      const { api, user, sources } = await mount(boardState({ cards: [card()], service: { ...boardState().service, undoSecs: secs } }));
      const wait = async (ms: number) => {
        for (let left = ms; left > 0; left -= 5000) {
          await tick(Math.min(5000, left));
          sources.last().emit("ping", "ping");
        }
      };
      let sentAt = -1;
      vi.mocked(api.answerCard).mockImplementation(async () => {
        sentAt = performance.now();
        return { ok: true };
      });
      await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
      const fill = document.querySelector<HTMLElement>(".nc-undo-fill")!;
      const drain = drains.find((d) => d.el === fill)!;
      expect(drain.keyframes).toEqual([{ transform: "scaleX(1)" }, { transform: "scaleX(0)" }]);
      expect(drain.options).toMatchObject({ duration: secs * 1000, easing: "linear" });
      expect(fill.style.transform).toBe("");
      expect(document.querySelector(".nc-undo-secs")).toHaveTextContent(`${secs}s`);
      await wait(secs * 1000 - 1);
      expect(api.answerCard).not.toHaveBeenCalled();
      await tick(1);
      expect(api.answerCard).toHaveBeenCalledTimes(1);
      expect(sentAt).toBe(drain.startTime! + secs * 1000);
      expect(drain.cancel).toHaveBeenCalled();
      expect(screen.getByText("Sent “merge” to widgets#12. Waiting for the ticket.")).toBeInTheDocument();
      expect(document.querySelector<HTMLElement>(".nc-undo-fill")?.style.transform).toBe("scaleX(0)");
      expect(document.querySelector(".nc-undo-secs")).toBeNull();
    } finally {
      Reflect.deleteProperty(Element.prototype, "animate");
    }
  });

  it("sends a custom reply typed in the card", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }));
    await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
    const input = screen.getByRole("textbox", { name: "Reply to c1 widgets#12" });
    expect(input).toHaveFocus();
    await user.type(input, "merge after the release");
    await user.click(screen.getByRole("button", { name: "Send reply to c1 widgets#12" }));
    expect(screen.getByText("Sending “merge after the release” to widgets#12")).toBeInTheDocument();
    await tick(5000);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "merge after the release" });
  });

  describe("discuss", () => {
    const asked = (answer = true) => [
      {
        id: "a1",
        text: "What's the purpose of the bootlog check?",
        at: "2026-12-01T10:20:00Z",
        atLocal: "2026-12-01 03:20",
        answer: answer ? { text: "It proves the canary booted before the merge.", by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "2026-12-01 03:25" } : null,
      },
    ];

    it("asks from the discuss icon, posts to the discuss route and leaves the card open to answer", async () => {
      const { api, user } = await mount(boardState({ cards: [card()] }));
      const c = screen.getByRole("article");
      const discuss = within(c).getByRole("button", { name: "Discuss c1 widgets#12" });
      expect(discuss.closest(".nc-quick")).toBe(within(c).getByRole("button", { name: "Reply in your own words to c1 widgets#12" }).closest(".nc-quick"));
      await user.click(discuss);
      const input = within(c).getByRole("textbox", { name: "Ask about c1 widgets#12" });
      expect(input).toHaveFocus();
      expect(input).toHaveAttribute("placeholder", "Ask about this card");
      await user.type(input, "What's the purpose of the bootlog check?");
      await user.click(within(c).getByRole("button", { name: "Send question about c1 widgets#12" }));
      expect(screen.getByText("Asking widgets#12 “What's the purpose of the bootlog check?”")).toBeInTheDocument();
      await tick(5000);
      expect(api.discussCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "What's the purpose of the bootlog check?" });
      expect(api.answerCard).not.toHaveBeenCalled();
      expect(screen.queryByText(/Waiting for the ticket/)).toBeNull();
      expect(within(c).queryByRole("textbox")).toBeNull();
      expect(within(c).getByRole("button", { name: "merge, reply to c1 widgets#12" })).not.toHaveAttribute("aria-disabled");
    });

    it("opens the question box from the More menu and switches the reply box to a question", async () => {
      const { user } = await mount(boardState({ cards: [card()] }));
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "why");
      await pick(user, "c1 widgets#12", "Discuss c1 widgets#12");
      const input = screen.getByRole("textbox", { name: "Ask about c1 widgets#12" });
      expect(input).toHaveFocus();
      expect(input).toHaveValue("why");
      expect(screen.getByRole("button", { name: "Send question about c1 widgets#12" })).toHaveTextContent("Ask");
    });

    it("undoes a question before it is sent", async () => {
      const { api, user } = await mount(boardState({ cards: [card()] }));
      await user.click(screen.getByRole("button", { name: "Discuss c1 widgets#12" }));
      await user.type(screen.getByRole("textbox", { name: "Ask about c1 widgets#12" }), "Why hold?{Enter}");
      await user.click(screen.getByRole("button", { name: "Undo question “Why hold?” to c1" }));
      await tick(6000);
      expect(api.discussCard).not.toHaveBeenCalled();
    });

    it("keeps a typed reply open when the service reads it as a question", async () => {
      const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard: vi.fn(async () => ({ ok: true, asked: true })) } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "What's the bootlog check?{Enter}");
      await tick(5000);
      expect(screen.queryByText(/Waiting for the ticket/)).toBeNull();
      expect(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" })).not.toHaveAttribute("aria-disabled");
    });

    const unclear = { card: "c1", clarify: { kind: "unclear", prompt: "inspan could not tell whether your reply answers this card or asks about it.", suggest: "hold", discuss: true, check: "k1" } };

    it("asks before sending a reply the service could not read, and sends it only as the user confirms", async () => {
      const answerCard = vi.fn().mockResolvedValueOnce(unclear).mockResolvedValue({ ok: true });
      const { api, user } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "the canary thing{Enter}");
      await tick(5000);
      const prompt = screen.getByRole("group", { name: /^Check your reply to/ });
      expect(within(prompt).getByText(unclear.clarify.prompt)).toBeInTheDocument();
      expect(within(prompt).getByText("It may mean “hold”: press that button on the card to choose it.")).toBeInTheDocument();
      expect(within(prompt).queryByRole("button", { name: /hold/ })).toBeNull();
      expect(within(prompt).getByRole("button", { name: "Ask as a question" })).toBeInTheDocument();
      expect(screen.getByRole("article")).toBeInTheDocument();
      await user.click(within(prompt).getByRole("button", { name: "Send as my answer" }));
      await tick(6000);
      expect(answerCard).toHaveBeenCalledTimes(2);
      expect(answerCard.mock.calls[1]![1]).toEqual({ text: "the canary thing", decision: true, check: "k1" });
      expect(api.discussCard).not.toHaveBeenCalled();
    });

    it("drops the prompt once the reply is edited, so a confirmation never sends older words", async () => {
      const answerCard = vi.fn().mockResolvedValueOnce(unclear).mockResolvedValue({ ok: true });
      const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "the canary thing{Enter}");
      await tick(5000);
      expect(screen.getByRole("group", { name: /^Check your reply to/ })).toBeInTheDocument();
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), " stays");
      expect(screen.queryByRole("group", { name: /^Check your reply to/ })).toBeNull();
    });

    it.each([
      ["changed", "the canary thing now"],
      ["erased", ""],
    ])("drops a late prompt for words the user already %s", async (_, edit) => {
      let answer: (v: unknown) => void = () => {};
      const answerCard = vi.fn().mockImplementationOnce(() => new Promise((r) => (answer = r))).mockResolvedValue({ ok: true });
      const { user, store } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "the canary thing{Enter}");
      await tick(5000);
      act(() => store.setDraft(cardKey(card()), edit));
      await act(async () => answer(unclear));
      await tick(0);
      expect(screen.queryByRole("group", { name: /^Check your reply to/ })).toBeNull();
    });

    it("names a suggested button only when the card shows it", async () => {
      const ghost = { card: "c1", clarify: { ...unclear.clarify, suggest: "Open thread" } };
      const answerCard = vi.fn().mockResolvedValueOnce(ghost).mockResolvedValue({ ok: true });
      const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "the canary thing{Enter}");
      await tick(5000);
      const prompt = screen.getByRole("group", { name: /^Check your reply to/ });
      expect(within(prompt).queryByText(/It may mean/)).toBeNull();
    });

    it("keeps the prompt when its confirmation is undone", async () => {
      const answerCard = vi.fn().mockResolvedValueOnce(unclear).mockResolvedValue({ ok: true });
      const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "the canary thing{Enter}");
      await tick(5000);
      await user.click(screen.getByRole("button", { name: "Send as my answer" }));
      expect(screen.queryByRole("group", { name: /^Check your reply to/ })).toBeNull();
      await user.click(screen.getByRole("button", { name: /^Undo/ }));
      await tick(6000);
      expect(answerCard).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("group", { name: /^Check your reply to/ })).toBeInTheDocument();
    });

    it("asks the reply as a question from the prompt", async () => {
      const answerCard = vi.fn().mockResolvedValueOnce(unclear).mockResolvedValue({ ok: true });
      const { api, user } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "the canary thing{Enter}");
      await tick(5000);
      expect(answerCard).toHaveBeenCalledTimes(1);
      await user.click(screen.getByRole("button", { name: "Ask as a question" }));
      await tick(6000);
      expect(api.discussCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "the canary thing", check: "k1" });
      expect(screen.queryByRole("group", { name: /^Check your reply to/ })).toBeNull();
    });

    it("offers a finished ticket's card a relaunch with the reply, and no discussion", async () => {
      const ask = { card: "c1", clarify: { kind: "question", prompt: "This ticket has finished, so no thread can answer that.", suggest: null, discuss: false, check: "k2" } };
      const answerCard = vi.fn().mockResolvedValueOnce(ask).mockResolvedValue({ ok: true });
      const finished = card({ options: ["closed it", "launch again"], openIssue: { issue: "Acme/widgets#41", ticket: "t1" } });
      const { user } = await mount(boardState({ cards: [finished] }), { api: { answerCard } });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.type(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" }), "Why is this still open{Enter}");
      await tick(5000);
      const prompt = screen.getByRole("group", { name: /^Check your reply to/ });
      expect(within(prompt).queryByRole("button", { name: "Ask as a question" })).toBeNull();
      await user.click(within(prompt).getByRole("button", { name: "Launch with my reply" }));
      await tick(6000);
      expect(answerCard.mock.calls[1]![1]).toEqual({ text: "Why is this still open", decision: true, check: "k2" });
    });

    const openAll = async (user: ReturnType<typeof userEvent.setup>) => {
      const row = screen.getByRole("button", { name: /questions? asked/ });
      if (row.getAttribute("aria-expanded") === "false") await user.click(row);
      for (const q of screen.queryAllByRole("button", { name: /^You asked/ })) if (q.getAttribute("aria-expanded") === "false") await user.click(q);
    };

    it("shows each question with its time and the thread's answer under it", async () => {
      const { user } = await mount(boardState({ cards: [card({ asked: asked() })] }));
      const c = screen.getByRole("article");
      expect(c).toHaveAttribute("data-asked", "answered");
      expect(within(c).getByText("Answered")).toBeInTheDocument();
      const thread = within(c).getByRole("region", { name: "Your questions on this card" });
      expect(within(thread).getByRole("button", { name: "1 question asked · 10m" })).toHaveAttribute("aria-expanded", "false");
      await openAll(user);
      const pair = within(thread).getByRole("listitem");
      expect(within(pair).getByText("You asked")).toBeInTheDocument();
      expect(within(pair).getByText("10m")).toHaveAttribute("datetime", "2026-12-01T10:20:00Z");
      expect(within(thread).getByText("What's the purpose of the bootlog check?")).toBeInTheDocument();
      expect(within(thread).getByText("widgets#12 answered")).toBeInTheDocument();
      expect(within(thread).getByText("5m")).toHaveAttribute("title", "2026-12-01 03:25");
      expect(within(thread).getByText("It proves the canary booted before the merge.")).toBeInTheDocument();
      expect(within(c).getByRole("button", { name: "merge, reply to c1 widgets#12" })).toBeInTheDocument();
    });

    describe("folding", () => {
      const older = { id: "a0", text: "Is the canary green?", at: "2026-12-01T10:05:00Z", atLocal: "", answer: { text: "Yes, since 10:00.", by: "widgets#12", at: "2026-12-01T10:08:00Z", atLocal: "" } };
      const pairs = (answered = true) => [older, { ...asked(answered)[0]! }];
      const summary = () => screen.getByRole("button", { name: /questions? asked/ });
      const newest = () => screen.getByRole("button", { name: /What's the purpose/ });
      const oldest = () => screen.getByRole("button", { name: /Is the canary green\?/ });
      const reload = () => {
        cleanup();
        forgetAskFolds();
      };

      it("starts questions already on the card folded into one row that one tap opens and a second closes", async () => {
        const { user } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveTextContent("2 questions asked · last 10m");
        expect(summary()).toHaveAttribute("aria-expanded", "false");
        expect(screen.queryByText("What's the purpose of the bootlog check?")).toBeNull();
        await user.click(summary());
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("What's the purpose of the bootlog check?")).toBeInTheDocument();
        await user.click(summary());
        expect(summary()).toHaveAttribute("aria-expanded", "false");
        expect(screen.queryByText("What's the purpose of the bootlog check?")).toBeNull();
      });

      it("shows each pair as its question line until a tap opens its answer", async () => {
        const { user } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        await user.click(summary());
        expect(oldest()).toHaveAttribute("aria-expanded", "false");
        expect(oldest()).toHaveTextContent("answered");
        expect(screen.queryByText("Yes, since 10:00.")).toBeNull();
        await user.click(oldest());
        expect(oldest()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("Yes, since 10:00.")).toBeInTheDocument();
      });

      it("opens the newest pair when its answer arrives on a live update", async () => {
        const { emit } = await mount(boardState({ cards: [card({ asked: pairs(false) })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "false");
        await emit(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(newest()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("It proves the canary booted before the merge.")).toBeInTheDocument();
        expect(oldest()).toHaveAttribute("aria-expanded", "false");
      });

      it("opens an answer that arrives in the same second as the newest question", async () => {
        const early = { ...older, answer: null };
        const { emit } = await mount(boardState({ cards: [card({ asked: [early, asked(false)[0]!] })] }));
        await emit(boardState({ rev: 2, cards: [card({ asked: [{ ...early, answer: { ...older.answer, at: "2026-12-01T10:20:00Z" } }, asked(false)[0]!] })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(oldest()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("Yes, since 10:00.")).toBeInTheDocument();
      });

      it("opens an answer that arrived while the page was closed", async () => {
        await mount(boardState({ cards: [card({ asked: pairs(false) })] }));
        reload();
        await mount(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("It proves the canary booted before the merge.")).toBeInTheDocument();
      });

      it("opens a question sent from this page on a card that had none", async () => {
        const { emit } = await mount(boardState({ cards: [card()] }));
        await emit(boardState({ rev: 2, cards: [card({ asked: asked(false) })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("Waiting for widgets#12 to answer")).toBeInTheDocument();
      });

      it("keeps the fold and a whole answer through a moved card, a failed browser write and a reload", async () => {
        const long = "The bootlog check reads the canary's boot log. ".repeat(10).trim();
        const answered = [older, { ...asked()[0]!, answer: { ...asked()[0]!.answer!, text: long } }];
        const { user, emit } = await mount(boardState({ cards: [card({ asked: answered })] }));
        await user.click(summary());
        await user.click(oldest());
        await user.click(newest());
        await user.click(screen.getByRole("button", { name: "Show the whole answer" }));
        const write = vi.spyOn(Storage.prototype, "setItem");
        write.mockImplementation(() => {
          throw new Error("QuotaExceededError");
        });
        await user.click(oldest());
        await away(user);
        await emit(boardState({ rev: 2, cards: [card({ token: "tok-1.1", asked: answered })] }));
        await tick(IDLE_MS);
        expect(document.querySelector('[data-key*="tok-1.1"]')).not.toBeNull();
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(oldest()).toHaveAttribute("aria-expanded", "false");
        expect(screen.getByText(long)).toHaveAttribute("data-whole");
        write.mockRestore();
        await user.click(oldest());
        reload();
        await mount(boardState({ rev: 3, cards: [card({ token: "tok-1.2", asked: answered })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(oldest()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText(long)).toHaveAttribute("data-whole");
      });

      it("opens a corrected answer to a question already seen", async () => {
        const { emit } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "false");
        await emit(boardState({ rev: 2, cards: [card({ asked: [{ ...older, answer: { ...older.answer, text: "No, it went red at 10:07." } }, asked()[0]!] })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(screen.getByText("No, it went red at 10:07.")).toBeInTheDocument();
      });

      it("opens every pair with something new when two arrive together", async () => {
        const early = { ...older, answer: null };
        const { emit } = await mount(boardState({ cards: [card({ asked: [early] })] }));
        await emit(boardState({ rev: 2, cards: [card({ asked: [{ ...early, answer: { ...older.answer, at: "2026-12-01T10:20:00Z" } }, asked(false)[0]!] })] }));
        expect(oldest()).toHaveAttribute("aria-expanded", "true");
        expect(newest()).toHaveAttribute("aria-expanded", "true");
      });

      it("saves nothing for a card without questions, and does not overwrite another tab's fold on a passive remount", async () => {
        const { emit } = await mount(boardState({ cards: [card()] }));
        expect(window.localStorage.getItem(FOLD_KEY) ?? "{}").toBe("{}");
        await emit(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        const saved = JSON.parse(window.localStorage.getItem(FOLD_KEY)!);
        const key = Object.keys(saved)[0]!;
        window.localStorage.setItem(FOLD_KEY, JSON.stringify({ [key]: { ...saved[key], open: false, pairs: { a0: true } } }));
        await emit(boardState({ rev: 3, cards: [card({ token: "tok-1.1", asked: pairs() })] }));
        await tick(IDLE_MS);
        expect(JSON.parse(window.localStorage.getItem(FOLD_KEY)!)[key].pairs).toEqual({ a0: true });
      });

      it("keeps another tab's saved pairs when an answer arrives in this tab", async () => {
        const { emit } = await mount(boardState({ cards: [card({ asked: pairs(false) })] }));
        const saved = JSON.parse(window.localStorage.getItem(FOLD_KEY)!);
        const key = Object.keys(saved)[0]!;
        window.localStorage.setItem(FOLD_KEY, JSON.stringify({ [key]: { ...saved[key], open: true, pairs: { a0: true }, whole: { a0: true } } }));
        await emit(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        const now = JSON.parse(window.localStorage.getItem(FOLD_KEY)!)[key];
        expect(now.pairs).toEqual({ a0: true, a1: true });
        expect(now.whole).toEqual({ a0: true });
      });

      it("saves a fold whose browser write failed on the next write that succeeds", async () => {
        const { user } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
          throw new Error("QuotaExceededError");
        });
        await user.click(summary());
        write.mockRestore();
        await user.click(oldest());
        reload();
        await mount(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(oldest()).toHaveAttribute("aria-expanded", "true");
      });

      it("leaves a fold another tab already made on an answer this tab sees late", async () => {
        const { emit } = await mount(boardState({ cards: [card({ asked: pairs(false) })] }));
        const saved = JSON.parse(window.localStorage.getItem(FOLD_KEY)!);
        const key = Object.keys(saved)[0]!;
        const answered = pairs();
        const theirs = { ...saved[key], open: false, pairs: { a1: false } };
        await emit(boardState({ rev: 2, cards: [card({ token: "tok-x", asked: answered })] }));
        const seenByThem = JSON.parse(window.localStorage.getItem(FOLD_KEY)!)[Object.keys(JSON.parse(window.localStorage.getItem(FOLD_KEY)!)).find((k) => k !== key)!].seen;
        window.localStorage.setItem(FOLD_KEY, JSON.stringify({ [key]: { ...theirs, seen: seenByThem } }));
        await emit(boardState({ rev: 3, cards: [card({ asked: answered })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        const now = JSON.parse(window.localStorage.getItem(FOLD_KEY)!)[key];
        expect(now.open).toBe(false);
        expect(now.pairs).toEqual({ a1: false });
      });

      it("keeps a fold pending while the browser refuses storage access", async () => {
        const { user } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        const blocked = vi.spyOn(window, "localStorage", "get").mockImplementation(() => {
          throw new Error("SecurityError");
        });
        await user.click(summary());
        blocked.mockRestore();
        await user.click(oldest());
        reload();
        await mount(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(oldest()).toHaveAttribute("aria-expanded", "true");
      });

      it("saves an answer's opening over a fold whose browser write failed before the answer arrived", async () => {
        const { user, emit } = await mount(boardState({ cards: [card({ asked: pairs(false) })] }));
        await user.click(summary());
        await user.click(newest());
        const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
          throw new Error("QuotaExceededError");
        });
        await user.click(newest());
        await user.click(summary());
        await away(user);
        await emit(boardState({ rev: 2, cards: [card({ asked: pairs() })] }));
        await tick(IDLE_MS);
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        write.mockRestore();
        await emit(boardState({ rev: 3, cards: [card({ asked: pairs() })] }));
        reload();
        await mount(boardState({ rev: 4, cards: [card({ asked: pairs() })] }));
        expect(summary()).toHaveAttribute("aria-expanded", "true");
        expect(newest()).toHaveAttribute("aria-expanded", "true");
      });

      it("keeps a card shown again in this tab when the 200 saved cards are full and a new one is saved", async () => {
        const { user } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        await user.click(summary());
        const saved = JSON.parse(window.localStorage.getItem(FOLD_KEY)!);
        const fill = Object.fromEntries(Array.from({ length: 199 }, (_, i) => [`dfill-${i}`, { open: false, pairs: {}, whole: {}, seen: ["x"], used: 1000 + i }]));
        window.localStorage.setItem(FOLD_KEY, JSON.stringify({ ...fill, ...Object.fromEntries(Object.entries(saved).map(([k, v]) => [k, { ...(v as object), used: 1 }])) }));
        reload();
        const { emit } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        await emit(boardState({ rev: 2, cards: [card({ asked: pairs() }), card({ id: "c2", token: "tok-2", asked: [{ ...older, id: "z0" }] })] }));
        expect(Object.keys(JSON.parse(window.localStorage.getItem(FOLD_KEY)!))).toContain("dtok-1");
      });

      it("starts a new decision that reuses a card id folded, with nothing open from the old one", async () => {
        const { user, emit } = await mount(boardState({ cards: [card({ asked: pairs() })] }));
        await user.click(summary());
        await user.click(oldest());
        await away(user);
        await emit(boardState({ rev: 2, cards: [] }));
        await tick(IDLE_MS);
        await emit(boardState({ rev: 3, cards: [card({ token: "tok-9", at: "2026-12-01T10:28:00Z", asked: [{ ...older, id: "b0" }] })] }));
        await tick(IDLE_MS);
        expect(summary()).toHaveAttribute("aria-expanded", "false");
      });
    });

    it("marks a card asked while the thread has not answered", async () => {
      const { user } = await mount(boardState({ cards: [card({ asked: asked(false) })] }));
      await openAll(user);
      const c = screen.getByRole("article");
      expect(c).toHaveAttribute("data-asked", "waiting");
      expect(within(c).getByText("Asked")).toBeInTheDocument();
      expect(within(c).getByText("Waiting for widgets#12 to answer")).toBeInTheDocument();
    });

    it("folds a long answer and shows the whole of it on request", async () => {
      const long = "The bootlog check reads the canary's boot log. ".repeat(10).trim();
      const { user } = await mount(boardState({ cards: [card({ asked: [{ ...asked()[0]!, answer: { text: long, by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "" } }] })] }));
      await openAll(user);
      const more = screen.getByRole("button", { name: "Show the whole answer" });
      expect(screen.getByText(long)).not.toHaveAttribute("data-whole");
      await user.click(more);
      expect(screen.getByText(long)).toHaveAttribute("data-whole");
      expect(more).toHaveAttribute("aria-expanded", "true");
      expect(more).toHaveTextContent("Show less");
    });

    it("opens an earlier question draft as a reply on a card that cannot be discussed", async () => {
      const move = card({ kind: "report", options: ["move", "wait"], moveOffer: true });
      const { store, user, emit } = await mount(boardState({ cards: [move] }));
      act(() => store.setDraft(cardKey(card({ token: "tok-0" })), "Why move it?", "", "discuss"));
      await emit(boardState({ rev: 2, cards: [move] }));
      await user.click(screen.getByRole("button", { name: "Use your earlier draft for c1 widgets#12" }));
      expect(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" })).toHaveValue("Why move it?");
    });

    it("links a card the thread's answer names when it opened after the question's card", async () => {
      const later = card({ id: "c2", token: "tok-2", label: "widgets#13", ticket: "thread-2", at: "2026-12-01T10:10:00Z" });
      const answer = { text: "It waits on [[card:c2]].", by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "" };
      const { user } = await mount(boardState({ cards: [card({ asked: [{ ...asked()[0]!, answer }] }), later] }));
      await openAll(user);
      const thread = screen.getByRole("region", { name: "Your questions on this card" });
      expect(within(thread).getByRole("button", { name: /^Go to card c2/ })).toBeInTheDocument();
    });

    it("offers no Discuss on a card with no ticket, a pool move card or a flow card", async () => {
      await mount(boardState({ cards: [card({ ticket: null }), card({ id: "c3", token: "tok-3", kind: "report", options: ["move", "wait"], moveOffer: true }), card({ id: "c2", token: "tok-2", flow: { repo: "acme/widgets", number: 5, label: "widgets#5", url: "https://github.com/acme/widgets/issues/5", title: "Five", key: "acme/widgets#5" } })] }));
      expect(screen.queryByRole("button", { name: /^Discuss/ })).toBeNull();
    });
  });

  describe("reply dictation", () => {
    const open = async (user: ReturnType<typeof userEvent.setup>) => {
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      return screen.getByRole("textbox", { name: "Reply to c1 widgets#12" });
    };

    it("dictates into the reply and sends it once the text is in when Send is pressed while recording", async () => {
      const v = fakeDictation("merge after the release");
      const { api, user } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      const input = await open(user);
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      expect(screen.getByRole("button", { name: "Stop dictating" })).toHaveAttribute("aria-pressed", "true");
      expect(screen.getByRole("group", { name: "Dictation" })).toHaveTextContent("Recording");
      v.speak();
      await user.click(screen.getByRole("button", { name: "Send reply to c1 widgets#12" }));
      expect(screen.getByRole("group", { name: "Dictation" })).toHaveTextContent("Sends once the text is in.");
      await act(async () => v.flushed());
      await tick(0);
      expect(input).toHaveValue("merge after the release");
      expect(screen.getByText("Sending “merge after the release” to widgets#12")).toBeInTheDocument();
      await tick(5000);
      expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "merge after the release" });
    });

    it("keeps a tile past the bound mounted while it records, so Show fewer does not drop the dictation", async () => {
      const v = fakeDictation("merge after the release");
      const cards = Array.from({ length: 6 }, (_, i) => card({ id: `c${i + 1}`, token: `t${i + 1}`, label: `widgets#${20 + i}`, ticket: `th-${20 + i}`, at: `2026-12-01T10:0${i}:00Z` }));
      const { user } = await mount(boardState({ cards }), { dictation: v.d });
      await user.click(screen.getByRole("button", { name: "Show all 6" }));
      await user.click(screen.getByRole("button", { name: "Reply in your own words to c6 widgets#25" }));
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c6 widgets#25" }));
      await tick(0);
      v.speak();
      await user.click(screen.getByRole("button", { name: "Show fewer" }));
      expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c1", "c2", "c3", "c4", "c6"]);
      expect(screen.getByRole("button", { name: "Stop dictating" })).toHaveAttribute("aria-pressed", "true");
      await act(async () => v.flushed());
      await tick(0);
      expect(screen.getByRole("textbox", { name: /c6 widgets#25/ })).toHaveValue("merge after the release");
    });

    it("sends a question pressed while recording as a question even when Reply opens before the text is in", async () => {
      const v = fakeDictation("merge after the bootlog check?");
      const { api, user } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      await user.click(screen.getByRole("button", { name: "Discuss c1 widgets#12" }));
      await user.click(screen.getByRole("button", { name: "Dictate a question about c1 widgets#12" }));
      await tick(0);
      v.speak();
      await user.click(screen.getByRole("button", { name: "Send question about c1 widgets#12" }));
      await user.click(screen.getByRole("button", { name: "Reply in your own words to c1 widgets#12" }));
      await act(async () => v.flushed());
      await tick(5000);
      expect(api.discussCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "merge after the bootlog check?" });
      expect(api.answerCard).not.toHaveBeenCalled();
    });

    it("brings a question dictated then switched to Reply back as a question on Undo", async () => {
      const v = fakeDictation("merge after the bootlog check?");
      const { api, user } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      await user.click(screen.getByRole("button", { name: "Discuss c1 widgets#12" }));
      await user.click(screen.getByRole("button", { name: "Dictate a question about c1 widgets#12" }));
      await tick(0);
      v.speak();
      await user.click(screen.getByRole("button", { name: "Send question about c1 widgets#12" }));
      await user.click(screen.getByRole("button", { name: "Reply in your own words to c1 widgets#12" }));
      await act(async () => v.flushed());
      await tick(0);
      await user.click(screen.getByRole("button", { name: "Undo question “merge after the bootlog check?” to c1" }));
      expect(screen.getByRole("textbox", { name: "Ask about c1 widgets#12" })).toHaveValue("merge after the bootlog check?");
      await tick(6000);
      expect(api.discussCard).not.toHaveBeenCalled();
      expect(api.answerCard).not.toHaveBeenCalled();
    });

    it("keeps a card that changes mid-dictation, dimmed, and holds the reply back", async () => {
      const v = fakeDictation("merge it");
      const { api, user, emit } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      const input = await open(user);
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await emit(boardState({ cards: [card({ token: "tok-2", text: "Merge #82 at e5ec08d?" })] }));
      const tiles = screen.getAllByRole("article");
      expect(tiles).toHaveLength(1);
      expect(document.querySelector(".nc-strip")).toHaveTextContent("Order updates when you move away");
      const old = tiles.find((t) => t.contains(input))!;
      expect(old).toHaveAttribute("data-stale");
      expect(old).not.toHaveAttribute("data-card");
      expect(within(old).getByRole("group", { name: "Dictation" })).toHaveTextContent("Recording");
      expect(within(old).getByRole("button", { name: "merge, reply to c1 widgets#12" })).toHaveAttribute("aria-disabled", "true");
      await user.click(within(old).getByRole("button", { name: "Send reply to c1 widgets#12" }));
      await act(async () => v.flushed());
      await tick(0);
      expect(input).toHaveValue("merge it");
      expect(within(old).getByRole("group", { name: "Dictation" })).toHaveTextContent(MOVED);
      await tick(10000);
      expect(api.answerCard).not.toHaveBeenCalled();
      await user.click(within(old).getByRole("button", { name: "Close" }));
      expect(screen.queryByRole("article")).toBeNull();
      expect(screen.getByRole("group", { name: "c1 changed" })).toHaveTextContent("Your draft for widgets#12");
      await away(user);
      expect(screen.getAllByRole("article")).toHaveLength(1);
      expect(screen.getByRole("article")).not.toHaveAttribute("data-stale");
      expect(screen.getByRole("button", { name: "Use your earlier draft for c1 widgets#12" })).toBeInTheDocument();
      expect(screen.queryByRole("textbox", { name: "Reply to c1 widgets#12" })).toBeNull();
    });

    it("keeps the reply field while a preset answer waits out its undo, so the transcript is not lost", async () => {
      const v = fakeDictation("merge after the release", { holdCleanup: true });
      const { api, user } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      await open(user);
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await user.click(screen.getByRole("button", { name: "Stop dictating" }));
      await act(async () => v.flushed());
      await tick(0);
      await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
      expect(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" })).toBeInTheDocument();
      await act(async () => v.finishCleanup());
      await tick(0);
      await user.click(screen.getByRole("button", { name: /^Undo/ }));
      expect(api.answerCard).not.toHaveBeenCalled();
      expect(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" })).toHaveValue("merge after the release");
    });

    it("reads the voice status when the reply first opens", async () => {
      const v = fakeDictation("x");
      const { user } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      expect(v.env.voice.status).not.toHaveBeenCalled();
      await open(user);
      expect(v.env.voice.status).toHaveBeenCalledTimes(1);
    });

    it("keeps a card that closes mid-dictation on screen until the note is closed", async () => {
      const v = fakeDictation("hold for now");
      const { api, user, emit } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      const input = await open(user);
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await emit(boardState({ cards: [] }));
      const tile = screen.getByRole("article");
      expect(tile).toHaveAttribute("data-stale");
      expect(screen.queryByText("No decisions due.")).toBeNull();
      await user.click(screen.getByRole("button", { name: "Stop dictating" }));
      await act(async () => v.flushed());
      await tick(0);
      expect(input).toHaveValue("hold for now");
      expect(within(tile).getByRole("group", { name: "Dictation" })).toHaveTextContent(MOVED);
      await user.click(within(tile).getByRole("button", { name: "Send reply to c1 widgets#12" }));
      await tick(10000);
      expect(api.answerCard).not.toHaveBeenCalled();
      await user.click(within(tile).getByRole("button", { name: "Close" }));
      expect(screen.queryByRole("article")).toBeNull();
      await away(user);
      expect(screen.getByText("No decisions due.")).toBeInTheDocument();
      expect(screen.getByRole("list", { name: "Kept drafts" })).toHaveTextContent("“hold for now”");
    });

    it("keeps the earlier-draft row on a card that goes stale mid-dictation, with its controls off", async () => {
      const v = fakeDictation("hold for now");
      const { user, emit, store } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      store.setDraft(cardKey(card({ token: "tok-old" })), "ship it Friday");
      await emit(boardState({ rev: 2, cards: [card()] }));
      await open(user);
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await emit(boardState({ rev: 3, cards: [] }));
      const tile = screen.getByRole("article");
      expect(within(tile).getByText("Your earlier draft: “ship it Friday”")).toBeInTheDocument();
      const drop = within(tile).getByRole("button", { name: "Discard your earlier draft for c1 widgets#12" });
      expect(drop).toHaveAttribute("aria-disabled", "true");
      await user.click(drop);
      expect(store.draft(cardKey(card({ token: "tok-old" })))).toBe("ship it Friday");
    });

    it("keeps a held card's note when its mic is pressed, and turns off its Full message", async () => {
      const v = fakeDictation("hold for now");
      const { user, emit } = await mount(boardState({ cards: [card()] }), { dictation: v.d });
      await open(user);
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await emit(boardState({ cards: [] }));
      const tile = screen.getByRole("article");
      await user.click(screen.getByRole("button", { name: "Stop dictating" }));
      await act(async () => v.flushed());
      await tick(0);
      const probes = vi.mocked(v.env.voice.status).mock.calls.length;
      await user.click(within(tile).getByRole("button", { name: /^Dictate a reply to c1 widgets#12, unavailable: this decision changed or closed/ }));
      await tick(0);
      expect(vi.mocked(v.env.voice.status).mock.calls.length).toBe(probes);
      expect(within(tile).queryByRole("button", { name: "Stop dictating" })).toBeNull();
      expect(within(tile).getByRole("group", { name: "Dictation" })).toHaveTextContent(MOVED);
      expect(within(tile).queryByRole("button", { name: "Open full message" })).toBeNull();
      await user.click(within(tile).getByRole("button", { name: "More for c1 widgets#12" }));
      expect(screen.getByRole("menuitem", { name: "Full message for c1 widgets#12" })).toHaveAttribute("aria-disabled", "true");
    });
  });

  it("offers Reply with decision on a card with no options and closes an empty reply on Escape", async () => {
    const { user } = await mount(boardState({ cards: [card({ options: [], text: "Pick a name for the crate" })] }));
    const reply = screen.getByRole("button", { name: "Reply with decision to c1 widgets#12" });
    await user.click(reply);
    expect(screen.getByRole("textbox")).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
    expect(reply).toHaveFocus();
  });

  it("names the reply a judged card wants, and only on that card", async () => {
    const cards = [card({ options: [], text: "Pick a name for the crate" }), card({ id: "c2", label: "widgets#13", options: [], text: "Send the export" })];
    await mount(boardState({ cards, sense: { provider: "unridden", reports: {}, asks: { c1: "choose" }, names: {} } }));
    expect(screen.getByRole("button", { name: "Reply with your choice to c1 widgets#12" })).toHaveTextContent("Reply with your choice");
    expect(screen.getByRole("button", { name: "Reply with decision to c2 widgets#13" })).toBeVisible();
  });

  it("dismisses a card after the undo window", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }));
    await pick(user, "c1 widgets#12", "Dismiss c1 widgets#12");
    expect(screen.getByText("Dismissing c1")).toBeInTheDocument();
    await tick(5000);
    expect(api.dismissCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }));
  });

  it("shows the error and restores the actions when a send fails", async () => {
    const { user } = await mount(boardState({ cards: [card()] }), {
      api: { answerCard: vi.fn(async () => Promise.reject(new ApiError("http", "card c1 is stale", 409))) },
    });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    expect(screen.getAllByRole("alert").map((a) => a.textContent)).toContain("card c1 is stale");
    expect(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" })).not.toHaveAttribute("aria-disabled");
  });

  it("drops a reply whose card was resolved elsewhere and says so", async () => {
    const { api, user, emit } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await emit(boardState({ rev: 2, cards: [] }));
    await away(user);
    expect(screen.getByText("No decisions due.")).toBeInTheDocument();
    await tick(5000);
    expect(api.answerCard).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent("c1 was resolved elsewhere. Nothing was sent. Your reply was \u201cmerge\u201d.");
  });

  it("drops a waiting reply when a new ask reuses the card id and leaves the new card answerable", async () => {
    const { api, user, emit } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await emit(boardState({ rev: 2, cards: [card({ at: "2026-12-01T10:20:00Z", token: "tok-2", text: "Ship the docs?" })] }));
    expect(screen.getByRole("alert")).toHaveTextContent("c1 was already resolved. Nothing was sent.");
    await away(user);
    const merge = screen.getByRole("button", { name: "merge, reply to c1 widgets#12" });
    expect(merge).not.toHaveAttribute("aria-disabled");
    await user.click(merge);
    await tick(5000);
    expect(api.answerCard).toHaveBeenCalledTimes(1);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ token: "tok-2" }), { text: "merge" });
  });

  it("drops a waiting reply when its card moves to another ticket and says where", async () => {
    const { api, user, emit } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await emit(boardState({ rev: 2, cards: [card({ ticket: "th-heir", label: "widgets#12 again", token: "tok-1.1" })] }));
    await tick(5000);
    expect(api.answerCard).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent("c1 moved to another ticket before it was sent. Nothing was sent. Your reply was “merge”.");
  });

  it("says a new decision on another ticket with the same id and time was already resolved", async () => {
    const { api, user, emit } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await emit(boardState({ rev: 2, cards: [card({ ticket: "th-other", token: "tok-9" })] }));
    await tick(5000);
    expect(api.answerCard).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toHaveTextContent("c1 was already resolved. Nothing was sent.");
  });

  it("keeps the reply in the notice when the server refuses it after the card moved", async () => {
    let refuse: (e: unknown) => void = () => {};
    const { user, emit } = await mount(boardState({ cards: [card()] }), {
      api: { answerCard: vi.fn<BoardApi["answerCard"]>(() => new Promise((_, reject) => (refuse = reject))) },
    });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await emit(boardState({ rev: 2, cards: [card({ ticket: "th-heir", label: "widgets#12 again", token: "tok-1.1" })] }));
    const refusal = 'no open board card "c1" as you saw it: it moved to another ticket since, so nothing was done; read it again first';
    await act(async () => refuse(new ApiError("http", refusal, 404)));
    expect(screen.getByRole("alert")).toHaveTextContent(`c1: ${refusal}. Your reply was “merge”.`);
  });

  const MOVED_REFUSAL = 'no open board card "c1" as you saw it: it moved to another ticket since, so nothing was done; read it again first';
  const heldSend = () => {
    const held = { refuse: (_: unknown) => {} };
    const answerCard = vi
      .fn<BoardApi["answerCard"]>(async () => ({ ok: true }))
      .mockImplementationOnce(() => new Promise((_, reject) => (held.refuse = reject)));
    return { held, answerCard };
  };
  const moved = (rev: number) => boardState({ rev, cards: [card({ ticket: "th-heir", label: "widgets#12 again", token: "tok-1.1" })] });

  it("shows a refusal in a dismissable notice when its moved card is resolved before the refusal lands", async () => {
    const { held, answerCard } = heldSend();
    const { user, emit } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await emit(moved(2));
    await emit(boardState({ rev: 3, cards: [] }));
    await away(user);
    await act(async () => held.refuse(new ApiError("http", MOVED_REFUSAL, 404)));
    const notice = screen.getByRole("alert");
    expect(notice).toBeVisible();
    expect(notice).toHaveTextContent(`c1: ${MOVED_REFUSAL}. Your reply was \u201cmerge\u201d.`);
    expect(screen.getByTestId("summary")).toHaveTextContent("0 1 to check blocker");
    within(notice).getByRole("button", { name: "Dismiss this notice" }).focus();
    await user.keyboard("{Enter}");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByText("No decisions due.").closest("p")).toHaveFocus();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 All clear clear");
  });

  it("keeps the blocker and decision tallies while a refused answer waits to be read", async () => {
    const { held, answerCard } = heldSend();
    const { user, emit } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    const left = [card({ id: "c2", ticket: "th-2", kind: "blocker" }), card({ id: "c3", ticket: "th-3" })];
    await emit(boardState({ rev: 2, cards: left }));
    await away(user);
    await act(async () => held.refuse(new ApiError("http", MOVED_REFUSAL, 404)));
    expect(screen.getByTestId("summary")).toHaveTextContent("2 1 to check · 1 blocker · 1 decision blocker");
  });

  const REUSED_REFUSAL = 'no open board card "c1" for that decision; a newer decision has that id, so nothing was done';
  const reused = (rev: number) => boardState({ rev, cards: [card({ at: "2026-12-01T10:20:00Z", token: "tok-2", text: "Ship the docs?" })] });

  it.each([
    ["moves to another ticket", moved(2), "merge, reply to c1 widgets#12 again"],
    ["is replaced by a new decision", reused(2), "merge, reply to c1 widgets#12"],
    ["is resolved", boardState({ rev: 2, cards: [] }), null],
  ] as const)("keeps a refusal's notice when the card %s after the refusal lands", async (_, next, button) => {
    const { held, answerCard } = heldSend();
    const { user, emit } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await act(async () => held.refuse(new ApiError("http", "the ticket is closed", 409)));
    await emit(next);
    await away(user);
    await tick(5000);
    expect(screen.getByRole("button", { name: "Dismiss this notice" }).closest("p")).toHaveTextContent("c1: the ticket is closed. Your reply was \u201cmerge\u201d.");
    if (button) expect(screen.getByRole("button", { name: button })).not.toHaveAttribute("aria-disabled");
  });

  it("keeps a refusal off a new decision that reused the card id", async () => {
    const { held, answerCard } = heldSend();
    const { user, emit } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await emit(reused(2));
    await away(user);
    await act(async () => held.refuse(new ApiError("http", REUSED_REFUSAL, 404)));
    expect(screen.getByRole("alert")).toHaveTextContent(`c1: ${REUSED_REFUSAL}. Your reply was \u201cmerge\u201d.`);
    expect(within(screen.getByRole("article")).queryByText(/Your reply was/)).not.toBeInTheDocument();
    const hold = screen.getByRole("button", { name: "hold, reply to c1 widgets#12" });
    expect(hold).not.toHaveAttribute("aria-disabled");
    await user.click(hold);
    await tick(5000);
    expect(answerCard).toHaveBeenLastCalledWith(expect.objectContaining({ token: "tok-2" }), { text: "hold" });
  });

  it.each([
    ["a moved card", moved(2), MOVED_REFUSAL, "hold, reply to c1 widgets#12 again", "tok-1.1"],
    ["a card replaced by a new decision", reused(2), REUSED_REFUSAL, "hold, reply to c1 widgets#12", "tok-2"],
  ] as const)("notes a late refusal for %s while a newer reply to it waits on Undo", async (_, next, refusal, button, token) => {
    const { held, answerCard } = heldSend();
    const { user, emit } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await emit(next);
    await away(user);
    await user.click(screen.getByRole("button", { name: button }));
    await act(async () => held.refuse(new ApiError("http", refusal, 404)));
    expect(screen.getByRole("alert")).toHaveTextContent(`c1: ${refusal}. Your reply was \u201cmerge\u201d.`);
    expect(screen.getByRole("button", { name: /^Undo reply/ })).toBeInTheDocument();
    await tick(5000);
    expect(answerCard).toHaveBeenCalledTimes(2);
    expect(answerCard).toHaveBeenLastCalledWith(expect.objectContaining({ token }), { text: "hold" });
  });

  it("keeps focus in the pane when the last notice is dismissed beside only a resolved card's row", async () => {
    const answerCard = vi.fn<BoardApi["answerCard"]>(async () => Promise.reject(new ApiError("http", "the ticket is closed", 409)));
    const { user, emit, store } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    void store.answerCard(card(), "merge");
    await tick(5000);
    await tick(IDLE_MS);
    await user.hover(screen.getByRole("list", { name: "Needs you" }));
    await emit(boardState({ rev: 2, cards: [] }));
    expect(screen.getByLabelText("c1 resolved")).toBeInTheDocument();
    screen.getByRole("button", { name: "Dismiss this notice" }).focus();
    await user.keyboard("{Enter}");
    expect(document.activeElement).not.toBe(document.body);
    expect(document.querySelector(".nc-pane")).toContainElement(document.activeElement as HTMLElement);
  });

  it("moves focus to the next notice when one of two is dismissed by keyboard", async () => {
    const answerCard = vi.fn<BoardApi["answerCard"]>(async () => Promise.reject(new ApiError("http", "the ticket is closed", 409)));
    const { user } = await mount(boardState({ cards: [card(), card({ id: "c2", token: "t2", at: "2026-12-01T10:10:00Z" })] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await user.click(screen.getByRole("button", { name: "hold, reply to c2 widgets#12" }));
    await tick(5000);
    await away(user);
    const [first, second] = screen.getAllByRole("button", { name: "Dismiss this notice" });
    first!.focus();
    await user.keyboard("{Enter}");
    expect(screen.getAllByRole("button", { name: "Dismiss this notice" })).toEqual([second]);
    expect(second).toHaveFocus();
  });

  const answered = async (over: Parameters<typeof card>[0] = {}) => {
    const m = await mount(boardState({ cards: [card(over)] }));
    await m.user.click(screen.getByRole("button", { name: /^merge, reply to c1/ }));
    await tick(5000);
    return { ...m, toast: () => document.querySelector<HTMLElement>(".nc-toast") };
  };

  it("fades a done notice about five seconds after it appears and links to Activity & Settled", async () => {
    const { toast } = await answered();
    const note = toast();
    expect(note).toHaveTextContent("widgets#12 answered: merge");
    expect(note).toHaveAttribute("role", "status");
    expect(within(note!).getByRole("link", { name: "Activity & Settled" })).toHaveAttribute("href", "#activity");
    await tick(4900);
    expect(toast()).toBeVisible();
    await tick(200);
    expect(toast()).toBeFalsy();
  });

  it.each([null, "ask"])("names the card id in a done notice when the card has no ticket, labeled %s", async (label) => {
    const loose = card({ ticket: null, label });
    const { store } = await mount(boardState({ cards: [loose] }));
    act(() => void store.dismissCard(loose));
    await tick(5000);
    expect(document.querySelector(".nc-toast")).toHaveTextContent("c1 dismissed.");
  });

  it.each(["BUG-123", "another/widgets#10"])("names the ticket %s in a done notice as the board labels it", async (label) => {
    const { toast } = await answered({ label });
    expect(toast()).toHaveTextContent(`${label} answered: merge`);
  });

  it("counts a repeated identical confirmation and puts new text in the status region", async () => {
    const { user } = await mount(boardState({ cards: [card(), card({ id: "c2", token: "t2", at: "2026-12-01T10:10:00Z" })] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(1000);
    await user.click(screen.getByRole("button", { name: "merge, reply to c2 widgets#12" }));
    await tick(4500);
    const first = document.querySelector(".nc-toast .nc-alert-text");
    expect(first).toHaveTextContent(/^widgets#12 answered: merge$/);
    await tick(1000);
    const again = document.querySelector(".nc-toast .nc-alert-text");
    expect(again).toHaveTextContent(/^widgets#12 answered: merge \(2\)$/);
    expect(again).not.toBe(first);
  });

  it("stacks a new done notice above a held one, keeping focus in the held one", async () => {
    const { user } = await mount(boardState({ cards: [card(), card({ id: "c2", token: "t2", label: "widgets#13", at: "2026-12-01T10:10:00Z" })] }));
    const toasts = () => [...document.querySelectorAll<HTMLElement>(".nc-toast")];
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    const link = within(toasts()[0]!).getByRole("link", { name: "Activity & Settled" });
    act(() => link.focus());
    await user.click(screen.getByRole("button", { name: "hold, reply to c2 widgets#13" }));
    act(() => link.focus());
    await tick(5000);
    expect(toasts().map((t) => t.querySelector(".nc-alert-text")?.textContent)).toEqual(["widgets#13 answered: hold", "widgets#12 answered: merge"]);
    expect(link).toHaveFocus();
    await tick(20000);
    expect(toasts().map((t) => t.querySelector(".nc-alert-text")?.textContent)).toEqual(["widgets#12 answered: merge"]);
  });

  it("holds a done notice while the pointer is over it and fades it five seconds after the pointer leaves", async () => {
    const { user, toast } = await answered();
    await tick(3000);
    await user.hover(toast()!);
    await tick(20000);
    expect(toast()).toBeVisible();
    await user.unhover(toast()!);
    await tick(4900);
    expect(toast()).toBeVisible();
    await tick(200);
    expect(toast()).toBeFalsy();
  });

  it("holds a done notice while focus is inside it and fades it five seconds after focus leaves", async () => {
    const { toast } = await answered();
    await tick(3000);
    const link = within(toast()!).getByRole("link", { name: "Activity & Settled" });
    act(() => link.focus());
    await tick(20000);
    act(() => within(toast()!).getByRole("button", { name: "Dismiss this notice" }).focus());
    await tick(20000);
    expect(toast()).toBeVisible();
    act(() => screen.getByRole("article").focus());
    await tick(4900);
    expect(toast()).toBeVisible();
    await tick(200);
    expect(toast()).toBeFalsy();
  });

  it("closes a done notice at once from its X", async () => {
    const { user, toast } = await answered();
    await user.click(within(toast()!).getByRole("button", { name: "Dismiss this notice" }));
    expect(toast()).toBeFalsy();
  });

  it("keeps a fail notice until it is dismissed", async () => {
    const answerCard = vi.fn<BoardApi["answerCard"]>(async () => Promise.reject(new ApiError("http", "the ticket is closed", 409)));
    const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await away(user);
    await tick(120000);
    const x = screen.getByRole("button", { name: "Dismiss this notice" });
    expect(x.closest("p")).toHaveTextContent("c1: the ticket is closed.");
    await user.click(x);
    expect(screen.queryByRole("button", { name: "Dismiss this notice" })).not.toBeInTheDocument();
  });

  it("keeps an unsent custom reply when the pane unmounts and comes back", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
    await user.type(screen.getByRole("textbox"), "after the release");
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    expect(screen.queryByRole("textbox")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    expect(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" })).toHaveValue("after the release");
  });

  it("keeps an unsent question a question when the pane unmounts and comes back", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "Discuss c1 widgets#12" }));
    await user.type(screen.getByRole("textbox"), "Merge after the bootlog check?");
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    const box = screen.getByRole("textbox", { name: "Ask about c1 widgets#12" });
    expect(box).toHaveValue("Merge after the bootlog check?");
    await user.type(box, "{Enter}");
    await tick(5000);
    expect(api.discussCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "Merge after the bootlog check?" });
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("clears a question sent while the pane was away from its box when the pane comes back", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }));
    await user.click(screen.getByRole("button", { name: "Discuss c1 widgets#12" }));
    await user.type(screen.getByRole("textbox"), "Why hold?{Enter}");
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    await tick(5000);
    expect(api.discussCard).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("keeps the answers live when only the flow read fails", async () => {
    const { store } = await mount(boardState({ flow: true, cards: [card()] }), {
      api: { flow: vi.fn(async () => Promise.reject(new ApiError("http", "flow is down", 502))) },
    });
    await act(() => store.refreshFlow());
    expect(store.getState().flow.error).not.toBeNull();
    expect(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" })).not.toHaveAttribute("aria-disabled");
  });

  it("reads Sending while the request is in flight and moves focus to the card when Undo goes", async () => {
    let finish: (v: unknown) => void = () => {};
    const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard: vi.fn(() => new Promise((r) => (finish = r))) } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    expect(screen.getByText("Sending \u201cmerge\u201d to widgets#12")).toBeInTheDocument();
    expect(screen.getByRole("article")).toHaveFocus();
    await act(async () => finish({ ok: true }));
    expect(screen.getByText("Sent \u201cmerge\u201d to widgets#12. Waiting for the ticket.")).toBeInTheDocument();
    expect(document.querySelector(".nc-toast .nc-alert-text")).toHaveTextContent("widgets#12 answered: merge");
  });

  it("returns focus to the reply when a send fails under the focused status", async () => {
    let refuse: (e: unknown) => void = () => {};
    const { user } = await mount(boardState({ cards: [card()] }), {
      api: { answerCard: vi.fn<BoardApi["answerCard"]>(() => new Promise((_, reject) => (refuse = reject))) },
    });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    const status = screen.getByRole("button", { name: "Sending \u201cmerge\u201d to widgets#12" });
    await user.click(status);
    expect(status).toHaveAttribute("aria-expanded", "true");
    expect(status).toHaveFocus();
    await act(async () => refuse(new ApiError("http", "the ticket is closed", 409)));
    expect(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" })).toHaveFocus();
  });

  it("leaves focus where the user put it when Undo ends after they clicked away", async () => {
    const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard: vi.fn(() => new Promise(() => {})) } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    expect(screen.getByRole("button", { name: /^Undo reply/ })).toHaveFocus();
    await act(async () => (document.activeElement as HTMLElement).blur());
    await tick(5000);
    expect(screen.getByText("Sending \u201cmerge\u201d to widgets#12")).toBeInTheDocument();
    expect(screen.getByRole("article")).not.toHaveFocus();
  });

  it("leaves focus alone when the send ends after the user left the tile Undo focused", async () => {
    let finish: (v: unknown) => void = () => {};
    const { user } = await mount(boardState({ cards: [card()] }), { api: { answerCard: vi.fn(() => new Promise((r) => (finish = r))) } });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    expect(screen.getByRole("article")).toHaveFocus();
    await act(async () => (document.activeElement as HTMLElement).blur());
    await act(async () => finish({ ok: true }));
    expect(screen.getByRole("article")).not.toHaveFocus();
  });

  it("moves focus from a card that resolves to its stand-in, then to the card in its slot on release", async () => {
    const { user, emit } = await mount(boardState({ cards: [card(), card({ id: "c2", token: "t2", at: "2026-12-01T10:10:00Z" })] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await emit(boardState({ rev: 2, cards: [card({ id: "c2", token: "t2", at: "2026-12-01T10:10:00Z" })] }));
    expect(screen.getByRole("article")).toHaveAttribute("data-card", "c2");
    expect(screen.getByRole("group", { name: "Merge sent widgets#12" })).toHaveFocus();
    await tick(IDLE_MS * 5);
    expect(screen.getByRole("group", { name: "Merge sent widgets#12" })).toBeInTheDocument();
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(screen.queryByRole("group", { name: "Merge sent widgets#12" })).toBeNull();
    expect(screen.getByRole("article")).toHaveFocus();
    vi.restoreAllMocks();
  });

  it("gives Undo focus after a keyboard Dismiss from the more menu", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    screen.getByRole("button", { name: "More for c1 widgets#12" }).focus();
    await user.keyboard("{Enter}{End}{Enter}");
    expect(screen.getByRole("button", { name: "Undo dismiss of c1" })).toHaveFocus();
  });

  it("moves focus from an open more menu to the stand-in when its card resolves", async () => {
    const { emit } = await mount(boardState({ cards: [card(), card({ id: "c2", token: "t2", at: "2026-12-01T10:10:00Z" })] }));
    expect(document.activeElement).toBe(document.body);
    fireEvent.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    expect(screen.getAllByRole("menuitem")[0]).toHaveFocus();
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    await emit(boardState({ rev: 2, cards: [card({ id: "c2", token: "t2", at: "2026-12-01T10:10:00Z" })] }));
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    const stand = screen.getByRole("group", { name: "c1 resolved" });
    expect(stand).toHaveFocus();
    expect(focus.mock.calls[focus.mock.contexts.lastIndexOf(stand)]).toEqual([{ preventScroll: true }]);
  });

  it("opens thread links on the desktop when the board is set to", async () => {
    const service = { ...boardState().service, openLinks: "desktop" as const };
    const { api, user } = await mount(boardState({ service, cards: [card({ link: "https://app.t3.codes/threads/p/t" })] }));
    await pick(user, "c1 widgets#12", /^Open thread/);
    expect(api.openLink).toHaveBeenCalledWith("https://app.t3.codes/threads/p/t");
  });

  it("keeps a refused custom reply and its text visible after its card and the pane go away", async () => {
    let refuse: (e: unknown) => void = () => {};
    const { user, emit } = await mount(boardState({ cards: [card()] }), {
      api: {
        answerCard: vi
          .fn<BoardApi["answerCard"]>(async () => ({ ok: true }))
          .mockImplementationOnce(() => new Promise((_, reject) => (refuse = reject))),
      },
    });
    await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
    await user.type(screen.getByRole("textbox"), "ship it Friday");
    await user.click(screen.getByRole("button", { name: "Send reply to c1 widgets#12" }));
    await tick(5000);
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    await emit(boardState({ rev: 2, cards: [] }));
    await act(async () => refuse(new ApiError("http", "the ticket is closed", 409)));
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    expect(screen.getByRole("alert")).toHaveTextContent("c1: the ticket is closed. Your reply was \u201cship it Friday\u201d.");
    await emit(boardState({ rev: 3, cards: [card({ id: "c2", token: "t2" })] }));
    await user.click(screen.getByRole("button", { name: "merge, reply to c2 widgets#12" }));
    await tick(5000);
    expect(document.querySelector(".nc-toast .nc-alert-text")).toHaveTextContent("widgets#12 answered: merge");
    expect(screen.getByRole("alert")).toHaveTextContent("the ticket is closed");
  });

  it("lets a replacement card act while the old card's send is still in flight", async () => {
    const { api, user, emit } = await mount(boardState({ cards: [card()] }), {
      api: { answerCard: vi.fn(() => new Promise<never>(() => {})) },
    });
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await tick(5000);
    await emit(boardState({ rev: 2, cards: [card({ token: "tok-2", at: "2026-12-01T10:20:00Z" })] }));
    await away(user);
    await pick(user, "c1 widgets#12", "Dismiss c1 widgets#12");
    expect(screen.getByText("Dismissing c1")).toBeInTheDocument();
    await tick(5000);
    expect(api.dismissCard).toHaveBeenCalledWith(expect.objectContaining({ token: "tok-2" }));
  });

  it.each([
    ["m1", "thread-1", false, true],
    ["m2", "thread-1", false, false],
    ["m1", "thread-9", false, false],
    ["m1", "thread-1", true, true],
    ["m2", "thread-1", true, false],
    [undefined, "thread-1", true, false],
  ] as const)("checks the watcher report's handle %s and ticket %s when expired=%s", async (handle, thread, expired, show) => {
    const { user } = await mount(boardState({ cards: [card({ kind: "report", handle: "m1", ticket: "thread-1" })] }), {
      api: {
        message: vi.fn(async () => {
          if (expired) throw new ApiError("http", "no message", 404);
          return { body: "The ticket is still busy.", from: "inspan" };
        }),
        cardContext: vi.fn(async () => ({ handle, thread, message: "Running the board tests." })),
      },
    });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    await tick(0);
    expect(!!screen.queryByText("Running the board tests.")).toBe(show);
    if (show) expect(screen.queryByText(/last message is not shown/)).not.toBeInTheDocument();
  });

  it("refuses to show another thread's message after the card id was reused", async () => {
    const { user } = await mount(boardState({ cards: [card({ ticket: "thread-1" })] }), {
      api: {
        message: vi.fn(async () => ({ body: "The ask.", from: "thread-1" })),
        cardContext: vi.fn(async () => ({ thread: "thread-9", message: "Someone else's reply." })),
      },
    });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    await tick(0);
    expect(screen.queryByText("Someone else's reply.")).not.toBeInTheDocument();
    expect(screen.getByText("This card has changed since it was shown. Reopen it for the thread's last message.")).toBeInTheDocument();
  });

  it("withholds the thread's message when the full message cannot vouch for it", async () => {
    const { user } = await mount(boardState({ cards: [card()] }), {
      api: {
        message: vi.fn(async () => Promise.reject(new ApiError("http", "no message", 404))),
        cardContext: vi.fn(async () => ({ thread: "thread-9", message: "Someone else's reply." })),
      },
    });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    await tick(0);
    expect(screen.queryByText("Someone else's reply.")).not.toBeInTheDocument();
    expect(screen.getByText("The thread's last message is not shown because the full message did not load.")).toBeInTheDocument();
  });

  it("shows no thread message while the full message is still loading", async () => {
    const { user } = await mount(boardState({ cards: [card()] }), {
      api: {
        message: vi.fn(() => new Promise<never>(() => {})),
        cardContext: vi.fn(async () => ({ message: "Unvouched text." })),
      },
    });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    await tick(0);
    expect(screen.queryByText("Unvouched text.")).not.toBeInTheDocument();
    expect(screen.getByText("Loading the thread's last message.")).toBeInTheDocument();
  });

  it("focuses the open reply field when Reply is pressed again", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
    screen.getByRole("button", { name: "More for c1 widgets#12" }).focus();
    await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
    expect(screen.getByRole("textbox")).toHaveFocus();
  });

  it("routes a thread URL in the ask through the desktop opener", async () => {
    const service = { ...boardState().service, openLinks: "desktop" as const };
    const { api, user } = await mount(boardState({ service, cards: [card({ text: "Check the worker, here: https://app.t3.codes/threads/p/w" })] }));
    await pick(user, "c1 widgets#12", "Open link for c1 widgets#12");
    expect(api.openLink).toHaveBeenCalledWith("https://app.t3.codes/threads/p/w");
  });

  it("closes the full message on Escape before anything else hears it", async () => {
    const { user } = await mount(boardState({ cards: [card()] }));
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    const heard = vi.fn((e: KeyboardEvent) => e.defaultPrevented);
    document.addEventListener("keydown", heard);
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    document.removeEventListener("keydown", heard);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(heard).not.toHaveBeenCalled();
  });

  it("disables the answers while the board is offline", async () => {
    const { sources, api, user } = await mount(boardState({ cards: [card()] }));
    await act(async () => sources.last().fail());
    const merge = screen.getByRole("button", { name: "merge, reply to c1 widgets#12" });
    expect(merge).toHaveAttribute("aria-disabled", "true");
    await user.click(merge);
    await tick(10000);
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("opens the full message with the thread's last message and returns focus on close", async () => {
    const { api, user } = await mount(boardState({ cards: [card({ link: "https://app.t3.codes/threads/p/t" })] }));
    const open = screen.getByRole("button", { name: "More for c1 widgets#12" });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    await tick(0);
    const dialog = screen.getByRole("dialog", { name: "widgets#12" });
    expect(api.message).toHaveBeenCalledWith("m1");
    expect(within(dialog).getByText(/Full body of the ask\./)).toBeInTheDocument();
    expect(within(dialog).getByText("The thread said this last.")).toBeInTheDocument();
    expect(within(dialog).getByRole("link", { name: "Open the thread for c1 widgets#12" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/t");
    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(open).toHaveFocus();
  });

  const gateLine =
    '**ACTION NEEDED:** reply "open the PR" to open it with the last review fix unverified by the reviewer, or "review again" for one more gpt-6.2-sol round, here: https://github.com/acme/widgets/compare/main...ci/12-grading';
  const gateCard = () =>
    card({ text: gateLine, options: ["open the PR", "review again"], label: "widgets#12: mutation grading that finishes", link: "https://app.t3.codes/threads/p/t" });

  it("leaves the tile's ask out of the full message when its decision already says it", async () => {
    const line = '**ACTION NEEDED:** Pick the deploy region, here: https://github.com/acme/widgets/pull/81';
    const body = [line, "**Decide:** Pick the deploy region."].join("\n");
    const { user } = await mount(boardState({ cards: [card({ text: line, options: ["east", "west"], label: "widgets#12: Deploy" })] }), {
      api: { message: vi.fn(async () => ({ body, from: "worker-1" })) },
    });
    expect(screen.getByRole("article").querySelector(".nc-q")).toHaveTextContent("Pick the deploy region");
    await pick(user, "c1 widgets#12: Deploy", "Full message for c1 widgets#12: Deploy");
    await tick(0);
    const call = within(screen.getByRole("dialog", { name: "widgets#12 Deploy" })).getByRole("region", { name: "Your call" });
    expect(within(call).getByText("Pick the deploy region.")).toBeInTheDocument();
    expect(call.querySelector(".nc-dlg-tile")).toBeNull();
  });

  it("leads the full message with the decision and lays out its details", async () => {
    const body = [
      gateLine,
      "**Decide:** Open the PR now, or run one more review round?",
      '- "open the PR": the S3 fix ships without a reviewer re-check',
      '- "review again": one more gpt-6.2-sol round on the S3 fix',
      "",
      "### Open (1)",
      "- **S3** upload races leftover writers",
      "  - **Reviewer:** nextest keeps appending after an OOM kill",
      "  - **Fix:** stop the `mutants-$SHARD` scope",
      "",
      "### Resolved (1)",
      "- [x] S1 completion marker",
      "",
      "### Evidence",
      "| Graded | Caught | Missed |",
      "| --- | --- | --- |",
      "| widgets#40 diff | 24 | 3 |",
    ].join("\n");
    const { user } = await mount(boardState({ cards: [gateCard()] }), {
      api: { message: vi.fn(async () => ({ body, from: "worker-1" })), cardContext: vi.fn(async () => ({ thread: "worker-1", message: body })) },
    });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    const dialog = screen.getByRole("dialog", { name: "widgets#12 Mutation grading that finishes" });
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(within(call).getByText("Open the PR now, or run one more review round?")).toBeInTheDocument();
    const tileAsk = screen.getByRole("article").querySelector(".nc-q")?.textContent ?? "";
    expect(tileAsk).not.toBe("");
    expect(call.querySelector(".nc-dlg-tile")).toHaveTextContent(`On the card: ${tileAsk}`);
    const rows = within(call).getAllByRole("button").map((b) => [b.textContent, b.nextElementSibling?.textContent ?? null]);
    expect(rows).toEqual([
      ["open the PR", "the S3 fix ships without a reviewer re-check"],
      ["review again", "one more gpt-6.2-sol round on the S3 fix"],
    ]);
    expect(within(call).getByRole("link", { name: "Diff main…ci/12-grading" })).toHaveAttribute("href", "https://github.com/acme/widgets/compare/main...ci/12-grading");
    const details = within(dialog).getByRole("heading", { name: "The message" }).parentElement as HTMLElement;
    expect(details).not.toHaveTextContent("ACTION NEEDED");
    expect(details).not.toHaveTextContent("Decide");
    expect(within(details).getAllByRole("heading", { level: 4 }).map((h) => h.textContent)).toEqual(["Open (1)", "Resolved (1)", "Evidence"]);
    expect([...details.querySelectorAll("li .md-kv dt")].map((d) => d.textContent)).toEqual(["Reviewer", "Fix"]);
    expect(details.querySelector("li.md-task.t-done")).toHaveTextContent("Done: S1 completion marker");
    expect([...details.querySelectorAll("td")].map((td) => td.className)).toEqual(["", "a-right num", "a-right num"]);
    expect(within(dialog).getByText("The thread's last message is the message above.")).toBeInTheDocument();
  });

  it("gives a prose gate one row per answer from its action line", async () => {
    const { user } = await mount(boardState({ cards: [gateCard()] }), {
      api: { message: vi.fn(async () => ({ body: gateLine + "\nReview loop ran 5 rounds.", from: "worker-1" })) },
    });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).queryByText(/^Reply/)).not.toBeInTheDocument();
    expect(within(call).getAllByRole("button").map((b) => b.nextElementSibling?.textContent)).toEqual([
      "Open it with the last review fix unverified by the reviewer",
      "For one more gpt-6.2-sol round",
    ]);
  });

  it("takes the answers and link from the loaded message when the card's text was cut short", async () => {
    const short = card({ text: 'reply "open the PR" to open it', options: ["open the PR", "review again"], label: "widgets#12: mutation grading that finishes" });
    const { user } = await mount(boardState({ cards: [short] }), { api: { message: vi.fn(async () => ({ body: gateLine, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getAllByRole("button").map((b) => b.nextElementSibling?.textContent)).toEqual([
      "Open it with the last review fix unverified by the reviewer",
      "For one more gpt-6.2-sol round",
    ]);
    expect(within(call).getByRole("link", { name: "Diff main…ci/12-grading" })).toBeInTheDocument();
  });

  it("keeps the notes nested under an answer bullet with that answer", async () => {
    const body = [gateLine, '- "open the PR": ships now', "  - Warning: bypasses the pending security review", '- "review again": one more round'].join("\n");
    const { user } = await mount(boardState({ cards: [gateCard()] }), { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByText("Warning: bypasses the pending security review")).toBeInTheDocument();
  });

  it("keeps the ask when the action line says more than its answers", async () => {
    const line = '**ACTION NEEDED:** Only after taking a production backup, reply "deploy" to deploy the release, or "hold" to leave production unchanged';
    const c = card({ text: line, options: ["deploy", "hold"], label: "widgets#12: release" });
    const { user } = await mount(boardState({ cards: [c] }), { api: { message: vi.fn(async () => ({ body: line, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: release", "Full message for c1 widgets#12: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByText(/production backup/)).toBeInTheDocument();
  });

  it("holds the dialog's answers while the board is offline", async () => {
    const { sources, api, user } = await mount(boardState({ cards: [gateCard()] }));
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    await act(async () => sources.last().fail());
    const dialog = screen.getByRole("dialog");
    const answer = within(dialog).getByRole("button", { name: "review again, reply to c1 widgets#12: mutation grading that finishes" });
    expect(answer).toHaveAttribute("aria-disabled", "true");
    await user.click(answer);
    await tick(10000);
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(within(dialog).getByText("The board is offline. Answers wait until it reconnects.")).toBeInTheDocument();
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("keeps the ask when an answer is quoted twice on the action line", async () => {
    const line = '**ACTION NEEDED:** reply "merge" to skip the "review again" step and ship now, or "review again" to run another security review';
    const c = card({ text: line, options: ["merge", "review again"], label: "widgets#12: release" });
    const { user } = await mount(boardState({ cards: [c] }), { api: { message: vi.fn(async () => ({ body: line, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: release", "Full message for c1 widgets#12: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByText(/skip the/)).toBeInTheDocument();
    expect(within(call).getAllByRole("button").map((b) => b.nextElementSibling)).toEqual([null, null]);
  });

  it("shows an oversized message as plain text", async () => {
    const body = gateLine + "\n" + "- x\n".repeat(5000);
    const { user } = await mount(boardState({ cards: [gateCard()] }), { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    const dialog = screen.getByRole("dialog");
    expect(dialog.querySelectorAll("li")).toHaveLength(0);
    expect(dialog.querySelector("pre.nc-raw")?.textContent).toBe(body);
  });

  it("ignores empty answer bullets and keeps the action line's consequences", async () => {
    const body = [gateLine, '- "open the PR":', '- "review again":'].join("\n");
    const { user } = await mount(boardState({ cards: [gateCard()] }), { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getAllByRole("button").map((b) => b.nextElementSibling?.textContent)).toEqual([
      "Open it with the last review fix unverified by the reviewer",
      "For one more gpt-6.2-sol round",
    ]);
  });

  it("keeps the ask when answer bullets replace the action line's own words", async () => {
    const line = '**ACTION NEEDED:** reply "deploy" or "hold"; take a production backup first';
    const body = [line, '- "deploy": ships the release', '- "hold": leaves production unchanged'].join("\n");
    const c = card({ text: line, options: ["deploy", "hold"], label: "widgets#12: release" });
    const { user } = await mount(boardState({ cards: [c] }), { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: release", "Full message for c1 widgets#12: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByText(/production backup/)).toBeInTheDocument();
  });

  it("opens thread links in the full message on the desktop", async () => {
    const service = { ...boardState().service, openLinks: "desktop" as const };
    const body = gateLine + "\nSee https://app.t3.codes/threads/p/w for the run.";
    const { api, user } = await mount(boardState({ service, cards: [gateCard()] }), { api: { message: vi.fn(async () => ({ body, from: "worker-1" })) } });
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    await user.click(within(screen.getByRole("dialog")).getByRole("link", { name: "https://app.t3.codes/threads/p/w" }));
    expect(api.openLink).toHaveBeenCalledWith("https://app.t3.codes/threads/p/w");
  });

  it("answers from the full message through the card's undo window", async () => {
    const { api, user } = await mount(boardState({ cards: [gateCard()] }));
    await pick(user, "c1 widgets#12: mutation grading that finishes", "Full message for c1 widgets#12: mutation grading that finishes");
    await tick(0);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "review again, reply to c1 widgets#12: mutation grading that finishes" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Undo reply/ })).toHaveFocus();
    await tick(5000);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "review again" });
  });

  const redMain =
    "PR #46 (head 1e4dc46) is otherwise ready, but check (ubuntu-latest) fails on pools::the_default_instance_reads_usage_through_the_server (tests/all/pools.rs, tally alpha 0 vs 4; every pick went to beta). It failed twice on #46. main is red on the same test in its last 3 CI runs (26066cc, 9a3028f, c69f36d). It passes locally. #46 changes no Rust, so this is a break on main, not in this PR, and the fix belongs on main.";
  const redMainBody = [redMain, "", "Your call: fix main first, or merge #46 past this check. I'm holding and will rerun CI once main is fixed."].join("\n");
  const cut = (t: string) => ({ text: t.slice(0, 400) + "...", textCut: true });

  it("leads a blocker with its Your call sentence, not the evidence", async () => {
    const blocker = card({ kind: "blocker", ...cut(redMain), options: [], label: "widgets#43: pools test" });
    const echo = [redMain, "", "| run | result |", "| --- | --- |", "| 26066cc | failed |"].join("\n");
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body: redMainBody, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: echo })) },
    });
    await pick(user, "c1 widgets#43: pools test", "Full message for c1 widgets#43: pools test");
    await tick(0);
    const dialog = screen.getByRole("dialog");
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent("Fix main first, or merge PR #46 past this check?");
    expect(call).not.toHaveTextContent("ubuntu-latest");
    expect(call.querySelector(".nc-dlg-tile")).toBeNull();
    const details = within(dialog).getByRole("heading", { name: "The message" }).parentElement as HTMLElement;
    expect(details).toHaveTextContent("ubuntu-latest");
    expect(details).toHaveTextContent("I'm holding and will rerun CI once main is fixed.");
    expect(details).not.toHaveTextContent("Your call");
    expect(within(dialog).queryByRole("table")).not.toBeInTheDocument();
    expect(within(dialog).getByText("The thread's last message repeats the message above.")).toBeInTheDocument();
  });

  it("leads a blocker sent with ask and options with that ask and those buttons", async () => {
    const ask = "Fix main's red pools test first, or merge #46 past the failing check?";
    const shown = "Fix main's red pools test first, or merge PR #46 past the failing check?";
    const blocker = card({ kind: "blocker", text: ask, ask, options: ["fix main first", "merge past it"], label: "widgets#43: pools test" });
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body: `**ACTION NEEDED:** ${ask}\n\n${redMain}`, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: "" })) },
    });
    const tile = screen.getByTitle(ask).closest("article") as HTMLElement;
    expect(tile.querySelector(".nc-q")).toHaveTextContent(shown);
    expect(tile).not.toHaveTextContent("ubuntu-latest");
    expect(within(tile).getByRole("button", { name: "fix main first, reply to c1 widgets#43: pools test" })).toBeInTheDocument();
    expect(within(tile).getByRole("button", { name: "merge past it, reply to c1 widgets#43: pools test" })).toBeInTheDocument();
    await pick(user, "c1 widgets#43: pools test", "Full message for c1 widgets#43: pools test");
    await tick(0);
    const dialog = screen.getByRole("dialog");
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent(shown);
    expect(call).not.toHaveTextContent("ubuntu-latest");
    expect(within(call).getAllByRole("button").map((b) => b.textContent)).toEqual(["fix main first", "merge past it"]);
    const details = within(dialog).getByRole("heading", { name: "The message" }).parentElement as HTMLElement;
    expect(details).toHaveTextContent("ubuntu-latest");
    expect(details).not.toHaveTextContent("ACTION NEEDED");
    expect(details).not.toHaveTextContent("past the failing check");
  });

  it("keeps a blocker's own ask over a Decide line and answer rows", async () => {
    const ask = 'Either "retry" the build, or "stop" the release?';
    const blocker = card({ kind: "blocker", text: ask, ask, options: ["retry", "stop"], label: "widgets#44: release" });
    const body = `**ACTION NEEDED:** ${ask}\n\n**Decide:** Roll back production?\n\nThe deploy job timed out twice.`;
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: "" })) },
    });
    await pick(user, "c1 widgets#44: release", "Full message for c1 widgets#44: release");
    await tick(0);
    const dialog = screen.getByRole("dialog");
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent('Either "retry" the build, or "stop" the release?');
    expect(call).not.toHaveTextContent("Roll back");
    expect(within(call).getAllByRole("button").map((b) => b.textContent)).toEqual(["retry", "stop"]);
    const details = within(dialog).getByRole("heading", { name: "The message" }).parentElement as HTMLElement;
    expect(details).toHaveTextContent("Roll back production?");
    expect(details).toHaveTextContent("timed out twice");
  });

  it("keeps a Decide line first on a blocker that did not send an ask", async () => {
    const line = "Review the failed release run";
    const blocker = card({ kind: "blocker", text: line, options: ["retry", "stop"], label: "widgets#46: release" });
    const body = `**ACTION NEEDED:** ${line}\n**Decide:** Retry the release, or stop it?\n- "retry": run it again\n- "stop": leave it for today`;
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: "" })) },
    });
    await pick(user, "c1 widgets#46: release", "Full message for c1 widgets#46: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent("Retry the release, or stop it?");
  });

  it("shows an oversized blocker's evidence as plain text without its ask", async () => {
    const ask = "Rerun the release, or stop it?";
    const body = `**ACTION NEEDED:** ${ask}\n\n` + "- x\n".repeat(5000);
    const blocker = card({ kind: "blocker", text: ask, ask, options: ["rerun", "stop"], label: "widgets#45: release" });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body, from: "thread-1" })) } });
    await pick(user, "c1 widgets#45: release", "Full message for c1 widgets#45: release");
    await tick(0);
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByRole("region", { name: "Your call" }).querySelector(".nc-dlg-ask")).toHaveTextContent(ask);
    expect(dialog.querySelector("pre.nc-raw")?.textContent).toBe("- x\n".repeat(5000));
  });

  it("leads a blocker with a plain ACTION NEEDED line and labels an unrelated thread message", async () => {
    const head = "#44 at 524c83b is held by two required checks that this PR does not cause";
    const body = [
      head + ":",
      "- check (ubuntu-latest): pools::reads_usage fails on main too, and #45's owner is on it",
      "- billing: the Quillo account is out of credits",
      "",
      "ACTION NEEDED: fix main's pools test (or let #45's owner do it), and add Quillo credits, here: https://github.com/acme/widgets/pull/44",
    ].join("\n");
    const moved = "Switching this thread to the other Claude login because the first one hit its weekly limit. Resuming shortly.";
    const blocker = card({ kind: "blocker", text: head + ":", options: [], label: "widgets#19: held checks" });
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: moved })) },
    });
    await pick(user, "c1 widgets#19: held checks", "Full message for c1 widgets#19: held checks");
    await tick(0);
    const dialog = screen.getByRole("dialog");
    const call = within(dialog).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent("Fix main's pools test (or let #45's owner do it), and add Quillo credits");
    expect(call.querySelector(".nc-dlg-ask")).not.toHaveTextContent("held by two required checks");
    expect(within(call).getByRole("link", { name: "Review PR #44" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/44");
    const details = within(dialog).getByRole("heading", { name: "The message" }).parentElement as HTMLElement;
    expect(details).not.toHaveTextContent("ACTION NEEDED");
    expect(details).toHaveTextContent("out of credits");
    const last = within(dialog).getByRole("heading", { name: "Thread's last message" }).parentElement as HTMLElement;
    expect(last).toHaveTextContent("About something else: the thread moved on after this card.");
    expect(last).toHaveTextContent(moved);
  });

  it("keeps a thread message that repeats the evidence and adds news", async () => {
    const blocker = card({ kind: "blocker", ...cut(redMain), options: [], label: "widgets#43: pools test" });
    const update = [redMain, "", "Main is green now. Please hold this PR until the rerun finishes."].join("\n");
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body: redMainBody, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: update })) },
    });
    await pick(user, "c1 widgets#43: pools test", "Full message for c1 widgets#43: pools test");
    await tick(0);
    const last = within(screen.getByRole("dialog")).getByRole("heading", { name: "Thread's last message" }).parentElement as HTMLElement;
    expect(last).toHaveTextContent("Main is green now.");
  });

  it("keeps a thread message whose only change is a new link", async () => {
    const item = (run: number) => `- the failed job and [its attached output](https://github.com/acme/widgets/actions/runs/${run})`;
    const body = ["Main is red on the pools test again today.", item(1), "", "Your call: fix main first, or merge #46 past it."].join("\n");
    const blocker = card({ kind: "blocker", text: "Main is red on the pools test again today.", options: [], label: "widgets#43: pools test" });
    const update = ["Main is red on the pools test again today.", "", item(2)].join("\n");
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message: update })) },
    });
    await pick(user, "c1 widgets#43: pools test", "Full message for c1 widgets#43: pools test");
    await tick(0);
    const last = within(screen.getByRole("dialog")).getByRole("heading", { name: "Thread's last message" }).parentElement as HTMLElement;
    expect(within(last).getByRole("link", { name: "its attached output" })).toHaveAttribute("href", "https://github.com/acme/widgets/actions/runs/2");
  });

  const lastOf = async (body: string, message: string) => {
    const blocker = card({ kind: "blocker", text: "Main is red on the pools test again today.", options: [], label: "widgets#43: pools test" });
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body, from: "thread-1" })), cardContext: vi.fn(async () => ({ thread: "thread-1", message })) },
    });
    await pick(user, "c1 widgets#43: pools test", "Full message for c1 widgets#43: pools test");
    await tick(0);
    return within(screen.getByRole("dialog")).getByRole("heading", { name: "Thread's last message" }).parentElement as HTMLElement;
  };

  it("keeps a thread message whose link differs only by a suffix", async () => {
    const body = "Main is red on the pools test again today, see [the run](https://github.com/acme/widgets/actions/runs/20).\n\nYour call: fix main first, or merge #46 past it.";
    const said = "Main is red on the pools test again today, see [the run](https://github.com/acme/widgets/actions/runs/2).\n\n| a | b |\n| - | - |\n| 1 | 2 |";
    const last = await lastOf(body, said);
    expect(within(last).getByRole("link", { name: "the run" })).toHaveAttribute("href", "https://github.com/acme/widgets/actions/runs/2");
  });

  it("hides a repeat with a bare URL and an added table", async () => {
    const body = "Main is red on the pools test again today: https://github.com/acme/widgets/actions/runs/20\n\nYour call: fix main first, or merge #46 past it.";
    const said = "Main is red on the pools test again today: https://github.com/acme/widgets/actions/runs/20\n\n| a | b |\n| - | - |\n| 1 | 2 |";
    expect(await lastOf(body, said)).toHaveTextContent("The thread's last message repeats the message above.");
  });

  it("shows a thread message that reverses an instruction in the card", async () => {
    const body = "Do not deploy the service before all checks are green.\n\nYour call: fix main first, or merge #46 past it.";
    expect(await lastOf(body, "Deploy the service before all checks are green.")).toHaveTextContent("Deploy the service before all checks are green.");
  });

  it("keeps the review link from the evidence when the ask has none", async () => {
    const body = "CI failed, here: https://github.com/acme/widgets/pull/81.\n\nRetry it now, or hold the release?";
    const blocker = card({ kind: "blocker", text: "CI failed, here: https://github.com/acme/widgets/pull/81.", options: [], label: "widgets#43: release" });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body, from: "thread-1" })) } });
    await pick(user, "c1 widgets#43: release", "Full message for c1 widgets#43: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent("Retry it now, or hold the release?");
    expect(within(call).getByRole("link", { name: /PR #81/ })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  });

  const lead = "Main is red on the pools test again today, and the fix is tracked";
  const ask = "\n\nYour call: fix main first, or merge #46 past it.";

  it("shows a thread message that changes a reference kind", async () => {
    const last = await lastOf(`${lead} in [[pr:acme/widgets#46]].${ask}`, `${lead} in [[issue:acme/widgets#46]].`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that moves a link to other words", async () => {
    const pr = "https://github.com/acme/widgets/pull/1";
    const last = await lastOf(`${lead} in [the fix](${pr}) and the revert.${ask}`, `${lead} in the fix and [the revert](${pr}).`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that trades destinations between look-alike labels", async () => {
    const run = (a: string, b: string) => `${lead} in [${a}](https://github.com/acme/widgets/pull/1) and [${b}](https://github.com/acme/widgets/pull/2).`;
    expect(await lastOf(run("release/v2.1", "release-v2-1") + ask, run("release-v2-1", "release/v2.1"))).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that changes spacing inside inline code", async () => {
    const last = await lastOf(`${lead}; tag it \`"release  candidate"\` today.${ask}`, `${lead}; tag it \`"release candidate"\` today.`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that turns a done item into a failed one", async () => {
    const item = "run the schema migration on the primary database";
    const last = await lastOf(`${lead}.\n\n- ✓ ${item}${ask}`, `${lead}.\n\n- ✗ ${item}`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that moves a step under another parent", async () => {
    const hold = "- Hold until the maintenance window";
    const now = "- Approved to run immediately";
    const step = "  - restart the primary database";
    const last = await lastOf(`${lead}.\n\n${hold}\n${now}\n${step}${ask}`, `${lead}.\n\n${hold}\n${step}`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that trades destinations between labels that differ only in markup", async () => {
    const run = (a: string, b: string) => `${lead} in [${a}](https://github.com/acme/widgets/pull/1) and [${b}](https://github.com/acme/widgets/pull/2).`;
    expect(await lastOf(run("**pre**release", "pre release") + ask, run("pre release", "**pre**release"))).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that changes punctuation in a release name", async () => {
    expect(await lastOf(`${lead}; deploy release v2.1 tonight.${ask}`, `${lead}; deploy release v2-1 tonight.`)).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that adds an item holding only inline code", async () => {
    expect(await lastOf(`${lead}.${ask}`, `${lead}.\n\n- \`--\``)).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that changes a pipe-prefixed line outside a table", async () => {
    const last = await lastOf(`${lead}.\n\n| Hold deployment until the migration finishes${ask}`, `${lead}.\n\n| Deploy immediately`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a thread message that changes an operator in inline code", async () => {
    const last = await lastOf(`${lead}; only merge when \`failures <= 5\` holds.${ask}`, `${lead}; only merge when \`failures >= 5\` holds.`);
    expect(last).toHaveTextContent("failures >= 5");
  });

  it("shows a thread message that reorders the steps", async () => {
    const one = "disable writes on the primary database";
    const two = "run the schema migration on the primary";
    const last = await lastOf(`${lead}.\n\n1. ${one}\n2. ${two}${ask}`, `${lead}.\n\n1. ${two}\n2. ${one}`);
    expect(last).not.toHaveTextContent("repeats the message above");
  });

  it("shows a prose instruction that the card only had in a table", async () => {
    const body = ["Main is red on the pools test again today.", "", "| Rejected options |", "| --- |", "| Deploy the service before the database migration finishes |", "", "Your call: fix main first, or merge #46 past it."].join("\n");
    expect(await lastOf(body, "Deploy the service before the database migration finishes")).not.toHaveTextContent("repeats the message above");
  });

  it("links the card's own PR before a fenced log or stored metadata", async () => {
    const text = "CI failed, here: https://github.com/acme/widgets/pull/81.";
    const body = [text, "```", "see https://github.com/acme/widgets/pull/80", "```", "Retry it now, or hold the release?"].join("\n");
    const blocker = card({ kind: "blocker", text, options: [], label: "widgets#43: release", prUrl: "https://github.com/acme/widgets/pull/80" });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body, from: "thread-1" })) } });
    await pick(user, "c1 widgets#43: release", "Full message for c1 widgets#43: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByRole("link", { name: /PR #81/ })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  });

  it("keeps the card's PR when its text cut the link short and the body has no ask", async () => {
    const url = "https://github.com/acme/widgets/pull/123";
    const line = `${"Main stayed red on the pools test. ".repeat(11)}See ${url} for the run.`;
    const text = line.slice(0, line.indexOf(url) + url.length - 2) + "...";
    const blocker = card({ kind: "blocker", text, textCut: true, options: [], label: "widgets#43: release", prUrl: url });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body: line, from: "thread-1" })) } });
    await pick(user, "c1 widgets#43: release", "Full message for c1 widgets#43: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByRole("link", { name: /PR #123/ })).toHaveAttribute("href", url);
  });

  it("keeps the card's PR when the ask cut its link short", async () => {
    const url = "https://github.com/acme/widgets/pull/123";
    const text = "Merge https://github.com/acme/widgets/pull/12...";
    const body = `Main is green again.\n\n**ACTION NEEDED:** ${text}`;
    const blocker = card({ kind: "blocker", text, options: [], label: "widgets#43: release", prUrl: url });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body, from: "thread-1" })) } });
    await pick(user, "c1 widgets#43: release", "Full message for c1 widgets#43: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(within(call).getByRole("link", { name: /PR #123/ })).toHaveAttribute("href", url);
  });

  it("leaves the Your call link out when the only URL is in a fenced log", async () => {
    const text = "CI failed on the release branch.";
    const body = [text, "```", "see https://github.com/acme/widgets/pull/80", "```", "Retry it now, or hold the release?"].join("\n");
    const blocker = card({ kind: "blocker", text, options: [], label: "widgets#43: release" });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body, from: "thread-1" })) } });
    await pick(user, "c1 widgets#43: release", "Full message for c1 widgets#43: release");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent("Retry it now, or hold the release?");
    expect(within(call).queryByRole("link", { name: /PR #80/ })).toBeNull();
  });

  it("shows a short thread message found inside the card", async () => {
    expect(await lastOf("Main is red.\n\nYour call: fix main first, or merge #46 past it.", "Main is red.")).toHaveTextContent("Main is red.");
  });

  it("keeps the evidence on a bold action line that ends in a question", async () => {
    const line = "The dry run deleted the QA data. Retry the deploy, or roll back?";
    const blocker = card({ kind: "blocker", text: line, options: [], label: "widgets#43: deploy" });
    const { user } = await mount(boardState({ cards: [blocker] }), { api: { message: vi.fn(async () => ({ body: "**ACTION NEEDED:** " + line, from: "thread-1" })) } });
    await pick(user, "c1 widgets#43: deploy", "Full message for c1 widgets#43: deploy");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-ask")).toHaveTextContent(line);
  });

  it("leaves a short card text in the details only", async () => {
    const blocker = card({ kind: "blocker", text: "Main is red.", options: [], label: "widgets#43: pools test" });
    const { user } = await mount(boardState({ cards: [blocker] }), {
      api: { message: vi.fn(async () => ({ body: "Main is red.\n\nYour call: fix main first, or merge #46 past it.", from: "thread-1" })) },
    });
    await pick(user, "c1 widgets#43: pools test", "Full message for c1 widgets#43: pools test");
    await tick(0);
    const call = within(screen.getByRole("dialog")).getByRole("region", { name: "Your call" });
    expect(call.querySelector(".nc-dlg-tile")).toBeNull();
    expect(call).not.toHaveTextContent("Main is red.");
  });

  it("leads the tile with the ask its card text carries", async () => {
    const blocker = card({ kind: "blocker", text: "Main is red on the pools test. Your call: fix main first, or merge #46 past it.", options: [], label: "widgets#43" });
    await mount(boardState({ cards: [blocker] }));
    expect(screen.getByRole("article")).toHaveTextContent(/^.*Fix main first, or merge PR #46 past it\?/);
  });

  it("explains that the thread's last message shows only on loopback", async () => {
    const { api, user } = await mount(boardState({ cards: [card()] }), { loopback: false });
    await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
    await tick(0);
    expect(api.cardContext).not.toHaveBeenCalled();
    expect(screen.getByText("The thread's last message shows only on this machine's board.")).toBeInTheDocument();
  });

  it("calls out the top bottleneck on the card that holds it", async () => {
    const node = (id: string, unlocks: string[], thread: string | null = null): GraphNode => ({
      id,
      repo: "acme/widgets",
      number: Number(id.split("#")[1]),
      label: id,
      url: `https://github.com/${id.replace("#", "/issues/")}`,
      title: null,
      state: "open",
      tracked: true,
      labels: [],
      priority: null,
      milestone: null,
      track: "main",
      trackBy: "default",
      parent: null,
      subIssues: [],
      moreSubIssues: false,
      blockedBy: [],
      moreBlockers: false,
      unlocks,
      flowList: null,
      ready: false,
      external: false,
      ticket: thread ? { thread, link: null, status: "running" } : null,
      warnings: [],
    });
    const flow = flowView({
      graph: {
        nodes: [node("acme/widgets#12", ["acme/widgets#13"], "thread-2"), node("acme/widgets#13", ["acme/widgets#14"]), node("acme/widgets#14", [])],
        edges: [],
        warnings: [],
      },
      topBottleneck: {
        issueId: "acme/widgets#12",
        cardId: "c2",
        initiativeId: "i1",
        directCount: 1,
        directIssues: ["acme/widgets#13"],
        transitiveCount: 2,
        transitiveIssues: ["acme/widgets#13", "acme/widgets#14"],
        crossScopeIssues: [],
      },
    });
    const cards = [card(), card({ id: "c2", kind: "blocker", ticket: "thread-2", text: "CI is red", token: "t2" })];
    const { emit } = await mount(boardState({ flow: true, cards }), { flow });
    const chain = "widgets#12 holds 1 direct (widgets#13) · 2 total (adds widgets#14 via #13)";
    const holder = screen.getAllByRole("article").find((a) => a.getAttribute("data-card") === "c2")!;
    const badge = within(holder).getByRole("button", { name: `widgets#12 is the top bottleneck: ${chain}` });
    expect(badge.closest(".nc-quick")).not.toBeNull();
    expect(within(holder).queryByRole("button", { name: /^Inspect/ })).toBeNull();
    expect(screen.getAllByText("Top bottleneck")).toHaveLength(1);
    expect(screen.queryByRole("tooltip", { hidden: true })).toBeNull();
    await emit(boardState({ rev: 2, flow: false, cards }));
    expect(screen.queryByText("Top bottleneck")).not.toBeInTheDocument();
  });

  it("lays the tiles in an auto-fill grid and wraps whole answers before the age and More", () => {
    const css = readFileSync(resolve(__dirname, "needs.css"), "utf8");
    expect(css).toMatch(/\.nc-list \{[^}]*grid-template-columns: repeat\(auto-fill, minmax\(min\(340px, 100%\), 1fr\)\)/);
    expect(css).toMatch(/\.nc-btn\.nc-answer \{[^}]*max-width: 100%[^}]*white-space: normal/);
    expect(css).toMatch(/\.nc-btn\.nc-answer \{[^}]*background: var\(--fg\);[^}]*color: var\(--surface-2\)/);
    expect(css).toMatch(/\.nc-opt-text \{[^}]*line-clamp: 5;[^}]*overflow-wrap: anywhere/);
    expect(css).not.toMatch(/\.nc-opt-text \{[^}]*text-overflow: ellipsis/);
    expect(css).not.toMatch(/\.nc \{[^}]*ochre/);
    expect(css).toMatch(/\.nc-act \{[^}]*flex-wrap: wrap/);
    expect(css).toMatch(/\.nc-tail \{[^}]*flex: none;[^}]*margin-left: auto/);
    const tight = [...css.matchAll(/@container pane \(([^)]+)\) \{([\s\S]*?)\n\}/g)].find((m) => m[1] === "max-width: 300px");
    expect(tight?.[2]).not.toMatch(/\.nc-opts/);
    expect(css).toMatch(/\.nc-menu \{[^}]*position: fixed;[^}]*z-index: 70;/);
  });

  describe("answers that overflow the tile", () => {
    const options = ["ship as is", "pin the directory", "refuse group-writable"];
    const many = [...options, "rebuild the cache", "drop the cache", "ask the owner"];
    const wide = (room = 290) => {
      const shown = (el: HTMLElement, act: Element) => el.style.display !== "none" && !el.hidden && !(el.classList.contains("nc-over") && !act.classList.contains("nc-measure"));
      const widthOf = (el: HTMLElement) => (el.classList.contains("nc-tail") ? 80 : el.classList.contains("nc-plus") ? 36 : el.classList.contains("nc-answer") ? Math.min(room, 32 + 9 * (el.textContent ?? "").length) : 0);
      vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
        const act = this.closest(".nc-act");
        if (!act) return DOMRect.fromRect({ width: 0, height: 0 });
        const items = [...act.querySelectorAll<HTMLElement>(":scope > .nc-opts > *, :scope > .nc-tail")].filter((el) => shown(el, act));
        const at = new Map<Element, DOMRect>();
        let x = 0;
        let line = 0;
        for (const el of items) {
          const w = widthOf(el);
          if (x > 0 && x + w > room) {
            line += 1;
            x = 0;
          }
          at.set(el, DOMRect.fromRect({ x, y: line * 32, width: w, height: 32 }));
          x += w + 8;
        }
        if (this === act) return DOMRect.fromRect({ width: room, height: (line + 1) * 32 });
        return at.get(this) ?? DOMRect.fromRect({ width: 0, height: 0 });
      });
      const long = (el: Element) => el.classList.contains("nc-opt-text") && (el.textContent ?? "").length > 30;
      vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (this: HTMLElement) {
        return long(this) ? 80 : 0;
      });
      vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
        return long(this) ? 58 : 0;
      });
    };

    it("wraps every answer of a three-way choice onto lines of their own instead of a +N chip", async () => {
      wide();
      await mount(boardState({ cards: [card({ options, text: 'Reply "ship as is", "pin the directory" or "refuse group-writable", here: https://github.com/acme/widgets/pull/81' })] }));
      const c = screen.getByRole("article");
      for (const o of options) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).not.toHaveClass("nc-over");
      for (const o of options) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).not.toHaveClass("nc-clamp");
      expect(c.querySelector(".nc-plus")).not.toBeVisible();
      expect(c.querySelector(".nc-act > .nc-tail")).not.toBeNull();
    });

    it("moves the answers past four rows behind a +N chip into the More menu", async () => {
      wide(200);
      const { api, user } = await mount(boardState({ cards: [card({ options: many })] }));
      const c = screen.getByRole("article");
      for (const o of many.slice(0, 3)) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).not.toHaveClass("nc-over");
      for (const o of many.slice(3)) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).toHaveClass("nc-over");
      const plus = within(c).getByRole("button", { name: "3 more answers for c1 widgets#12" });
      expect(plus).toHaveTextContent("+3");
      expect(plus).toHaveAttribute("aria-haspopup", "menu");

      await user.click(plus);
      const items = within(screen.getByRole("menu", { name: "More for c1 widgets#12" })).getAllByRole("menuitem");
      expect(items.slice(0, 3).map((i) => i.textContent)).toEqual(many.slice(3));
      expect(items[0]).toHaveFocus();
      await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
      expect(screen.getByText("Sending “ask the owner” to widgets#12")).toBeInTheDocument();
      await tick(5100);
      expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "ask the owner" });
    });

    it("keeps both answers of a two-way choice whole, the long one wrapped, instead of a +1 chip", async () => {
      wide(230);
      await mount(boardState({ cards: [card({ options: ["approve", "make the task files an input"] })] }));
      const c = screen.getByRole("article");
      for (const o of ["approve", "make the task files an input"]) {
        const b = within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` });
        expect(b).not.toHaveClass("nc-over");
        expect(b).not.toHaveClass("nc-clamp");
        expect(b).not.toHaveAttribute("title");
      }
      expect(c.querySelector(".nc-plus")).not.toBeVisible();
      expect(c.querySelector<HTMLElement>(".nc-opts")!.hasAttribute("style")).toBe(false);
    });

    it("marks an answer cut short at five lines, and only that one", async () => {
      wide(340);
      await mount(boardState({ cards: [card({ options: ["send now", "make the task files an input instead"] })] }));
      const c = screen.getByRole("article");
      expect(within(c).getByRole("button", { name: "send now, reply to c1 widgets#12" })).not.toHaveClass("nc-clamp");
      expect(within(c).getByRole("button", { name: "make the task files an input instead, reply to c1 widgets#12" })).toHaveClass("nc-clamp");
      expect(within(c).getByRole("button", { name: "make the task files an input instead, reply to c1 widgets#12" })).not.toHaveClass("nc-over");
    });

    it("hides no answer when they fit on one line", async () => {
      wide(900);
      await mount(boardState({ cards: [card({ options: many })] }));
      const c = screen.getByRole("article");
      for (const o of many) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).not.toHaveClass("nc-over");
      expect(c.querySelector(".nc-plus")).not.toBeVisible();
    });

    it("answers an overflowed option from the More button by keyboard", async () => {
      wide(200);
      const { api, user } = await mount(boardState({ cards: [card({ options: many })] }));
      const more = screen.getByRole("button", { name: "More for c1 widgets#12" });
      act(() => more.focus());
      await user.keyboard("{ArrowDown}");
      expect(screen.getByRole("menuitem", { name: "rebuild the cache, reply to c1 widgets#12" })).toHaveFocus();
      await user.keyboard("{Enter}");
      await tick(5100);
      expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "rebuild the cache" });
    });

    it("marks the +N chip expanded and returns focus to it on Escape", async () => {
      wide(200);
      const { user } = await mount(boardState({ cards: [card({ options: many })] }));
      const plus = screen.getByRole("button", { name: "3 more answers for c1 widgets#12" });
      expect(plus).toHaveAttribute("aria-expanded", "false");
      await user.click(plus);
      expect(plus).toHaveAttribute("aria-expanded", "true");
      await user.keyboard("{Escape}");
      expect(screen.queryByRole("menu")).not.toBeInTheDocument();
      expect(plus).toHaveFocus();
      expect(plus).toHaveAttribute("aria-expanded", "false");
    });

    it("opens the More menu on a hidden answer its number key asks for", async () => {
      wide(200);
      await mount(boardState({ cards: [card({ options: many })] }));
      act(() => {
        screen.getByRole("article").dispatchEvent(new CustomEvent(OPT_EVENT, { detail: "5" }));
      });
      expect(screen.getByRole("menuitem", { name: "drop the cache, reply to c1 widgets#12" })).toHaveFocus();
      expect(screen.getByRole("button", { name: "3 more answers for c1 widgets#12" })).toHaveAttribute("aria-expanded", "true");
    });

    it("leaves number keys alone inside the menu while single-key shortcuts are off", async () => {
      wide(200);
      setShortcutsOn(false);
      try {
        const { user } = await mount(boardState({ cards: [card({ options: many })] }));
        await user.click(screen.getByRole("button", { name: "3 more answers for c1 widgets#12" }));
        const first = screen.getByRole("menuitem", { name: "rebuild the cache, reply to c1 widgets#12" });
        expect(first).toHaveFocus();
        await user.keyboard("6");
        expect(first).toHaveFocus();
      } finally {
        setShortcutsOn(true);
      }
    });

    it("moves to a hidden answer's menu item on its number key while shortcuts are on", async () => {
      wide(200);
      const { user } = await mount(boardState({ cards: [card({ options: many })] }));
      await user.click(screen.getByRole("button", { name: "3 more answers for c1 widgets#12" }));
      await user.keyboard("6");
      expect(screen.getByRole("menuitem", { name: "ask the owner, reply to c1 widgets#12" })).toHaveFocus();
    });

    it("hides the chip and keeps every answer on the row when they fit", async () => {
      await mount(boardState({ cards: [card({ options })] }));
      const c = screen.getByRole("article");
      for (const o of options) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).not.toHaveClass("nc-over");
      expect(within(c).queryByRole("button", { name: /more answers? for/ })).not.toBeInTheDocument();
    });

    describe("a truncated answer's full text", () => {
      const two = ["approve", "make the task files an input instead"];
      const longName = `${two[1]}, reply to c1 widgets#12`;
      const gateBody = ["**ACTION NEEDED:** reply \"approve\" or \"make the task files an input instead\", here: https://github.com/acme/widgets/pull/81", "", "- \"approve\": the worker merges as is", "- \"make the task files an input instead\": the worker reruns the build with the task files as an input", ""].join("\n");
      const message = vi.fn(async () => ({ body: gateBody, from: "worker-1" }));
      const touchTap = (el: HTMLElement) => {
        fireEvent.pointerDown(el, { pointerType: "touch" });
        fireEvent.pointerUp(el, { pointerType: "touch" });
        fireEvent.click(el, { detail: 1 });
      };

      it("shows the full text and its consequence from the gate body on hover, and hides it on leave", async () => {
        wide(340);
        await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const c = screen.getByRole("article");
        const long = within(c).getByRole("button", { name: longName });
        fireEvent.pointerEnter(within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }), { pointerType: "mouse" });
        expect(screen.queryByRole("tooltip")).toBeNull();
        fireEvent.pointerEnter(long, { pointerType: "mouse" });
        await tick(0);
        const tip = screen.getByRole("tooltip");
        expect(message).toHaveBeenCalledWith("m1");
        expect(tip).toHaveTextContent(two[1]!);
        expect(tip).toHaveTextContent("the worker reruns the build with the task files as an input");
        expect(long).toHaveAccessibleDescription("the worker reruns the build with the task files as an input");
        fireEvent.pointerLeave(long, { pointerType: "mouse" });
        await tick(200);
        expect(screen.queryByRole("tooltip")).toBeNull();
        expect(long).not.toHaveAttribute("aria-describedby");
      });

      const watchResize = () => {
        const seen: { cb: () => void; els: Element[] }[] = [];
        vi.stubGlobal("ResizeObserver", class {
          els: Element[] = [];
          constructor(cb: () => void) { seen.push({ cb, els: this.els }); }
          observe(el: Element) { this.els.push(el); }
          unobserve() {}
          disconnect() { this.els.length = 0; }
        });
        return (el: Element) => act(() => seen.filter((o) => o.els.includes(el)).forEach((o) => o.cb()));
      };
      const moveTo = (el: HTMLElement, top: number) => {
        el.getBoundingClientRect = () => DOMRect.fromRect({ x: 40, y: top, width: 160, height: 20 });
      };

      it("moves the tooltip with its answer when the pane resizes without a window resize", async () => {
        const resized = watchResize();
        wide(340);
        await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const long = within(screen.getByRole("article")).getByRole("button", { name: longName });
        fireEvent.pointerEnter(long, { pointerType: "mouse" });
        await tick(0);
        const tip = screen.getByRole("tooltip");
        const before = tip.style.top;
        moveTo(long, 300);
        resized(long);
        expect(tip.style.top).not.toBe(before);
        expect(tip.style.top).toBe("294px");
        vi.unstubAllGlobals();
      });

      it("moves the touch confirm with its answer when the pane resizes", async () => {
        const resized = watchResize();
        wide(340);
        await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const long = within(screen.getByRole("article")).getByRole("button", { name: longName });
        touchTap(long);
        await tick(0);
        const ask = screen.getByRole("dialog");
        moveTo(long, 300);
        resized(long);
        expect(ask.style.top).toBe("294px");
        vi.unstubAllGlobals();
      });

      it("shows the tooltip on keyboard focus with the action line's consequence, and Escape hides it", async () => {
        wide(340);
        const { user } = await mount(boardState({ cards: [card({ options: two, handle: null, text: 'Reply "approve" to merge as is, or "make the task files an input instead" to rerun with the files as input' })] }));
        const c = screen.getByRole("article");
        const long = within(c).getByRole("button", { name: longName });
        act(() => within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }).focus());
        await user.tab();
        expect(long).toHaveFocus();
        const tip = screen.getByRole("tooltip");
        expect(tip).toHaveTextContent(two[1]!);
        expect(tip).toHaveTextContent("Rerun with the files as input");
        expect(long).toHaveAccessibleDescription("Rerun with the files as input");
        await user.keyboard("{Escape}");
        expect(screen.queryByRole("tooltip")).toBeNull();
        expect(long).toHaveFocus();
      });

      it("asks before sending a truncated answer tapped on a touch screen", async () => {
        wide(340);
        const { api } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const c = screen.getByRole("article");
        const long = within(c).getByRole("button", { name: longName });
        touchTap(long);
        await tick(0);
        const ask = screen.getByRole("dialog", { name: `Send “${two[1]}” to widgets#12?` });
        expect(ask).toHaveTextContent(two[1]!);
        expect(ask).toHaveTextContent("the worker reruns the build with the task files as an input");
        expect(screen.queryByRole("tooltip")).toBeNull();
        expect(within(c).queryByText(/^Sending/)).toBeNull();
        expect(within(ask).getByRole("button", { name: "Send" })).toHaveFocus();

        fireEvent.click(within(ask).getByRole("button", { name: "Cancel" }));
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(long).toHaveFocus();
        await tick(6000);
        expect(api.answerCard).not.toHaveBeenCalled();

        touchTap(long);
        fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(long).toHaveFocus();

        touchTap(long);
        fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Send" }));
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(within(c).getByText(`Sending “${two[1]}” to widgets#12`)).toBeInTheDocument();
        expect(within(c).getByRole("button", { name: /^Undo reply/ })).toHaveFocus();
        await tick(5000);
        expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: two[1] });
      });

      it("sends the answer the confirm shows after a live update moves it in the list", async () => {
        wide(340);
        const { api, emit } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        touchTap(within(screen.getByRole("article")).getByRole("button", { name: longName }));
        await tick(0);
        await emit(boardState({ rev: 2, cards: [card({ options: ["hold", ...two] })] }));
        const ask = screen.getByRole("dialog", { name: `Send “${two[1]}” to widgets#12?` });
        fireEvent.click(within(ask).getByRole("button", { name: "Send" }));
        await tick(5000);
        expect(api.answerCard).toHaveBeenCalledTimes(1);
        expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: two[1] });
      });

      it("closes the confirm and sends nothing when its answer leaves the card", async () => {
        wide(340);
        const { api, emit } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        touchTap(within(screen.getByRole("article")).getByRole("button", { name: longName }));
        await tick(0);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        await emit(boardState({ rev: 2, cards: [card({ options: ["approve", "hold"] })] }));
        expect(screen.queryByRole("dialog")).toBeNull();
        await tick(6000);
        expect(api.answerCard).not.toHaveBeenCalled();
      });

      it("holds Send until the consequence loads", async () => {
        wide(340);
        let release: (v: { body: string; from: string }) => void = () => {};
        const slow = vi.fn(() => new Promise<{ body: string; from: string }>((r) => (release = r)));
        const { api } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message: slow } });
        touchTap(within(screen.getByRole("article")).getByRole("button", { name: longName }));
        const ask = screen.getByRole("dialog");
        const send = within(ask).getByRole("button", { name: "Send" });
        expect(send).toHaveAttribute("aria-disabled", "true");
        expect(ask).toHaveTextContent("Loading what this answer does…");
        fireEvent.click(send);
        await tick(6000);
        expect(api.answerCard).not.toHaveBeenCalled();
        expect(screen.getByRole("dialog")).toBe(ask);
        await act(async () => release({ body: gateBody, from: "worker-1" }));
        expect(ask).toHaveTextContent("the worker reruns the build with the task files as an input");
        expect(send).not.toHaveAttribute("aria-disabled");
        fireEvent.click(send);
        await tick(5000);
        expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: two[1] });
      });

      it("lets Send go and says so when the consequence fails to load", async () => {
        wide(340);
        const { api } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message: vi.fn(async () => Promise.reject(new Error("down"))) } });
        touchTap(within(screen.getByRole("article")).getByRole("button", { name: longName }));
        await tick(0);
        const ask = screen.getByRole("dialog");
        expect(ask).toHaveTextContent("Could not load the full message for this answer.");
        fireEvent.click(within(ask).getByRole("button", { name: "Send" }));
        await tick(5000);
        expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: two[1] });
      });

      it("stops waiting on a stalled message and lets Send go, keeping the action line's consequence", async () => {
        wide(340);
        const { api } = await mount(boardState({ cards: [card({ options: two, text: 'Reply "approve" to merge as is, or "make the task files an input instead" to rerun with the files as input' })] }), {
          api: { message: vi.fn(() => new Promise<never>(() => {})) },
        });
        touchTap(within(screen.getByRole("article")).getByRole("button", { name: longName }));
        const ask = screen.getByRole("dialog");
        expect(ask).toHaveTextContent("Rerun with the files as input");
        expect(ask).toHaveTextContent("Loading what this answer does…");
        expect(within(ask).getByRole("button", { name: "Send" })).toHaveAttribute("aria-disabled", "true");
        await tick(4000);
        expect(ask).toHaveTextContent("Could not load the full message for this answer.");
        expect(ask).toHaveTextContent("Rerun with the files as input");
        fireEvent.click(within(ask).getByRole("button", { name: "Send" }));
        await tick(5000);
        expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: two[1] });
      });

      it("keeps a retried read's consequence when the timed-out first read fails later", async () => {
        wide(340);
        const reads: { ok: (v: { body: string; from: string }) => void; no: (e: Error) => void }[] = [];
        const twice = vi.fn(() => new Promise<{ body: string; from: string }>((ok, no) => reads.push({ ok, no })));
        await mount(boardState({ cards: [card({ options: two })] }), { api: { message: twice } });
        const long = within(screen.getByRole("article")).getByRole("button", { name: longName });
        await tick(4000);
        touchTap(long);
        expect(twice).toHaveBeenCalledTimes(2);
        await act(async () => reads[1]!.ok({ body: gateBody, from: "worker-1" }));
        const ask = screen.getByRole("dialog");
        expect(ask).toHaveTextContent("the worker reruns the build with the task files as an input");
        await act(async () => reads[0]!.no(new Error("late")));
        expect(ask).toHaveTextContent("the worker reruns the build with the task files as an input");
        expect(ask).not.toHaveTextContent("Could not load");
        expect(within(ask).getByRole("button", { name: "Send" })).not.toHaveAttribute("aria-disabled");
      });

      it("starts one retry when a leave timer and keyboard focus both ask after a timed-out read", async () => {
        wide(340);
        const reads: { ok: (v: { body: string; from: string }) => void }[] = [];
        const many = vi.fn(() => new Promise<{ body: string; from: string }>((ok) => reads.push({ ok })));
        const { user } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message: many } });
        const c = screen.getByRole("article");
        const long = within(c).getByRole("button", { name: longName });
        await tick(4000);
        fireEvent.pointerEnter(long, { pointerType: "mouse" });
        expect(many).toHaveBeenCalledTimes(2);
        await tick(4000);
        fireEvent.pointerEnter(screen.getByRole("tooltip"), { pointerType: "mouse" });
        fireEvent.pointerLeave(long, { pointerType: "mouse" });
        fireEvent.pointerLeave(screen.getByRole("tooltip"), { pointerType: "mouse" });
        act(() => within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }).focus());
        await user.tab();
        await tick(200);
        expect(many).toHaveBeenCalledTimes(3);
        await act(async () => reads[2]!.ok({ body: gateBody, from: "worker-1" }));
        expect(screen.getByRole("tooltip")).toHaveTextContent("the worker reruns the build with the task files as an input");
      });

      it("keeps a timed-out read's late success while a newer retry is still out", async () => {
        wide(340);
        const reads: { ok: (v: { body: string; from: string }) => void; no: (e: Error) => void }[] = [];
        const many = vi.fn(() => new Promise<{ body: string; from: string }>((ok, no) => reads.push({ ok, no })));
        await mount(boardState({ cards: [card({ options: two })] }), { api: { message: many } });
        const long = within(screen.getByRole("article")).getByRole("button", { name: longName });
        await tick(4000);
        fireEvent.pointerEnter(long, { pointerType: "mouse" });
        expect(many).toHaveBeenCalledTimes(2);
        await act(async () => reads[0]!.ok({ body: gateBody, from: "worker-1" }));
        expect(screen.getByRole("tooltip")).toHaveTextContent("the worker reruns the build with the task files as an input");
        await act(async () => reads[1]!.no(new Error("late")));
        await tick(4000);
        expect(screen.getByRole("tooltip")).toHaveTextContent("the worker reruns the build with the task files as an input");
      });

      it("announces a late consequence when focus reaches the answer while the pointer rests on its tooltip", async () => {
        wide(340);
        let release: (v: { body: string; from: string }) => void = () => {};
        const slow = vi.fn(() => new Promise<{ body: string; from: string }>((r) => (release = r)));
        const { user } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message: slow } });
        const c = screen.getByRole("article");
        const long = within(c).getByRole("button", { name: longName });
        fireEvent.pointerEnter(long, { pointerType: "mouse" });
        const tip = screen.getByRole("tooltip");
        fireEvent.pointerEnter(tip, { pointerType: "mouse" });
        fireEvent.pointerLeave(long, { pointerType: "mouse" });
        act(() => within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }).focus());
        await user.tab();
        expect(long).toHaveFocus();
        await act(async () => release({ body: gateBody, from: "worker-1" }));
        expect(screen.getByRole("tooltip")).toHaveTextContent("the worker reruns the build with the task files as an input");
        expect(document.querySelector(".sr[role=status]")).toHaveTextContent("the worker reruns the build with the task files as an input");
      });

      it("returns focus to the card when the answer under confirmation leaves it", async () => {
        wide(340);
        const { emit } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        touchTap(within(screen.getByRole("article")).getByRole("button", { name: longName }));
        await tick(0);
        expect(within(screen.getByRole("dialog")).getByRole("button", { name: "Send" })).toHaveFocus();
        await emit(boardState({ rev: 2, cards: [card({ options: ["approve", "hold"] })] }));
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(screen.getByRole("article")).toHaveFocus();
      });

      it("announces the gate body's consequence when it replaces the action line's on a focused answer", async () => {
        wide(340);
        let release: (v: { body: string; from: string }) => void = () => {};
        const slow = vi.fn(() => new Promise<{ body: string; from: string }>((r) => (release = r)));
        const { user } = await mount(boardState({ cards: [card({ options: two, text: 'Reply "approve" to merge as is, or "make the task files an input instead" to rerun with the files as input' })] }), { api: { message: slow } });
        const c = screen.getByRole("article");
        act(() => within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }).focus());
        await user.tab();
        expect(screen.getByRole("tooltip")).toHaveTextContent("Rerun with the files as input");
        await act(async () => release({ body: gateBody, from: "worker-1" }));
        expect(screen.getByRole("tooltip")).toHaveTextContent("the worker reruns the build with the task files as an input");
        expect(document.querySelector(".sr[role=status]")).toHaveTextContent("the worker reruns the build with the task files as an input");
      });

      it("keeps the focused answer's tooltip while the pointer rests on a short answer", async () => {
        wide(340);
        const { user } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const c = screen.getByRole("article");
        const long = within(c).getByRole("button", { name: longName });
        act(() => within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }).focus());
        await user.tab();
        expect(screen.getByRole("tooltip")).toHaveTextContent(two[1]!);
        fireEvent.pointerEnter(within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }), { pointerType: "mouse" });
        expect(screen.getByRole("tooltip")).toHaveTextContent(two[1]!);
        expect(long).toHaveAccessibleDescription("the worker reruns the build with the task files as an input");
      });

      it("announces a consequence that arrives after the answer took keyboard focus", async () => {
        wide(340);
        let release: (v: { body: string; from: string }) => void = () => {};
        const slow = vi.fn(() => new Promise<{ body: string; from: string }>((r) => (release = r)));
        const { user } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message: slow } });
        const c = screen.getByRole("article");
        act(() => within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }).focus());
        await user.tab();
        expect(screen.getByRole("tooltip")).toHaveTextContent(two[1]!);
        await act(async () => release({ body: gateBody, from: "worker-1" }));
        expect(document.querySelector(".sr[role=status]")).toHaveTextContent("the worker reruns the build with the task files as an input");
      });

      it("sends an untruncated answer on the first tap", async () => {
        wide(340);
        const { api } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const c = screen.getByRole("article");
        touchTap(within(c).getByRole("button", { name: "approve, reply to c1 widgets#12" }));
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(within(c).getByText("Sending “approve” to widgets#12")).toBeInTheDocument();
        await tick(5000);
        expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "approve" });
      });

      it("sends a truncated answer clicked with a mouse at once", async () => {
        wide(340);
        const { user } = await mount(boardState({ cards: [card({ options: two })] }), { api: { message } });
        const c = screen.getByRole("article");
        await user.click(within(c).getByRole("button", { name: longName }));
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(within(c).getByText(`Sending “${two[1]}” to widgets#12`)).toBeInTheDocument();
      });
    });
  });

  it("names the more button and every answer with the ticket", async () => {
    await mount(boardState({ cards: [card()] }));
    for (const b of document.querySelectorAll<HTMLButtonElement>(".nc-act button")) {
      expect(b.getAttribute("aria-label")).toMatch(/c1 widgets#12$/);
    }
  });

  describe("escalate cards", () => {
    const THREAD = "https://app.t3.codes/threads/p/t";
    const BODY = "widgets#12 stopped and isn't responding.\nNo activity since 03:00 MST, and 2 nudges went unanswered.\nOpen its thread to see where it stopped.";
    const escalate = (over: Partial<CardEscalation> = {}, extra: Partial<PlacedCard> = {}) =>
      card({
        kind: "escalate",
        ticket: "mcp:launch:abc123",
        link: THREAD,
        text: BODY,
        options: ["Open thread", "Nudge again", "Relaunch", "Close link"],
        escalation: { reason: "idle", idleSince: "2026-12-01T10:00:00Z", nudges: 2, thread: "mcp:launch:abc123", recovered: false, ...over },
        ...extra,
      });
    const quiet = { message: vi.fn(async () => ({ body: BODY, from: "mcp:launch:abc123" })), cardContext: vi.fn(async () => ({ thread: "mcp:launch:abc123", message: "Working on the tests." })) };
    const noCode = (el: HTMLElement) => {
      expect(el.outerHTML).not.toMatch(/mcp:|\b(?:wf|t3)\.\w+\(/);
    };

    it("shows the headline, a live idle age, nudges and the option buttons", async () => {
      const { user } = await mount(boardState({ cards: [escalate()] }));
      const c = screen.getByRole("article", { name: "widgets#12, widgets#12 stopped and isn't responding." });
      expect(within(c).getByText("Escalated")).toHaveClass("nc-kind");
      expect(within(c).getByText("widgets#12 stopped and isn't responding.")).toHaveClass("nc-title");
      expect(within(c).getByText("Idle 30m · 2 nudges unanswered")).toHaveClass("nc-esc");
      expect(within(c).getByRole("link", { name: "Open thread, c1 widgets#12" })).toHaveAttribute("href", THREAD);
      for (const o of ["Nudge again", "Relaunch", "Close link"]) expect(within(c).getByRole("button", { name: `${o}, reply to c1 widgets#12` })).toBeInTheDocument();
      expect(within(c).queryByRole("button", { name: /^Dismiss, reply/ })).toBeNull();
      noCode(c);
      await user.click(within(c).getByRole("button", { name: "More for c1 widgets#12" }));
      expect(screen.getAllByRole("menuitem").map((i) => i.textContent)).toEqual(["Full message", "Open the thread", "Reply in your own words", "Discuss this card", "Snooze 1 hour", "Snooze 4 hours", "Snooze until tomorrow 09:00", "Snooze until…"]);
      await user.keyboard("{Escape}");
      await tick(31 * 60_000);
      expect(within(c).getByText("Idle 1h 1m · 2 nudges unanswered")).toBeInTheDocument();
    });

    it("drops the thread links from a tile kept while its ticket moves mid-dictation", async () => {
      const v = fakeDictation("look again");
      const { user, emit } = await mount(boardState({ cards: [escalate()] }), { dictation: v.d });
      await pick(user, "c1 widgets#12", "Reply in your own words to c1 widgets#12");
      await user.click(screen.getByRole("button", { name: "Dictate a reply to c1 widgets#12" }));
      await tick(0);
      v.speak();
      await emit(boardState({ cards: [escalate({ thread: "mcp:launch:fork" }, { ticket: "mcp:launch:fork", link: null })] }));
      const old = screen.getAllByRole("article").find((t) => t.hasAttribute("data-stale"))!;
      expect(old).toBeDefined();
      expect(within(old).queryByRole("link", { name: /Open thread/ })).toBeNull();
      expect(within(old).queryByRole("button", { name: /^Open thread/ })).toBeNull();
      await user.click(within(old).getByRole("button", { name: "More for c1 widgets#12" }));
      expect(screen.queryByRole("menuitem", { name: /Open thread/ })).toBeNull();
    });

    it("opens the thread from Open thread without answering or resolving the card", async () => {
      const service = { ...boardState().service, openLinks: "desktop" as const };
      const { api, user } = await mount(boardState({ service, cards: [escalate()] }));
      await user.click(screen.getByRole("link", { name: "Open thread, c1 widgets#12" }));
      expect(api.openLink).toHaveBeenCalledWith(THREAD);
      await tick(10_000);
      expect(api.answerCard).not.toHaveBeenCalled();
      expect(screen.queryByText(/Sending|Sent/)).toBeNull();
      expect(screen.getByRole("button", { name: "Nudge again, reply to c1 widgets#12" })).not.toHaveAttribute("aria-disabled");
    });

    it("shows a clipped Open thread answer's full text on keyboard focus", async () => {
      const cut = (el: HTMLElement) => el.classList.contains("nc-opt-text") && el.textContent === "Open thread";
      vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (this: HTMLElement) {
        return cut(this) ? 80 : 0;
      });
      vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
        return cut(this) ? 58 : 0;
      });
      const { user } = await mount(boardState({ cards: [escalate()] }));
      const open = screen.getByRole("link", { name: "Open thread, c1 widgets#12" });
      act(() => screen.getByRole("button", { name: "Nudge again, reply to c1 widgets#12" }).focus());
      await user.tab({ shift: true });
      expect(open).toHaveFocus();
      expect(screen.getByRole("tooltip")).toHaveTextContent("Open thread");
      await user.tab();
      expect(screen.queryByRole("tooltip")).toBeNull();
    });

    it("sends the other options as answers", async () => {
      const { api, user } = await mount(boardState({ cards: [escalate()] }));
      await user.click(screen.getByRole("button", { name: "Nudge again, reply to c1 widgets#12" }));
      await tick(10_000);
      expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "Nudge again" });
    });

    it("says how a failed ticket's runs ended and offers Dismiss once it recovers", async () => {
      const failed = { reason: "failed" as const, failedRuns: 3, ended: "interrupted", nudges: 1 };
      const { emit, user } = await mount(boardState({ cards: [escalate(failed, { options: ["Open thread", "Nudge again", "Close link", "Dismiss"] })] }));
      const c = screen.getByRole("article");
      expect(within(c).getByText("Last 3 runs failed, the latest interrupted · Idle 30m · 1 nudge unanswered")).toBeInTheDocument();
      expect(within(c).queryByRole("button", { name: /^Dismiss, reply/ })).toBeNull();
      await emit(boardState({ rev: 2, cards: [escalate({ ...failed, failedRuns: 1, ended: "cancelled", recovered: true }, { options: ["Open thread", "Nudge again", "Close link", "Dismiss"] })] }));
      expect(within(c).getByText("Last run cancelled · Idle 30m · 1 nudge unanswered")).toBeInTheDocument();
      expect(within(c).getByRole("button", { name: "Dismiss, reply to c1 widgets#12" })).toBeInTheDocument();
      const more = within(c).getByRole("button", { name: "More for c1 widgets#12" });
      await user.click(more);
      act(() => screen.getByRole("menuitem", { name: "Dismiss c1 widgets#12" }).focus());
      await emit(boardState({ rev: 3, cards: [escalate({ ...failed, failedRuns: 1, ended: "cancelled", recovered: false })] }));
      expect(screen.queryByRole("menu")).toBeNull();
      expect(more).toHaveFocus();
    });

    it("drops Open thread while T3 has no link for the thread, keeping each answer's number", async () => {
      const { api, user, emit } = await mount(boardState({ cards: [escalate({}, { link: null })] }), { api: quiet });
      expect(screen.queryByRole("link", { name: /^Open thread/ })).toBeNull();
      expect(screen.queryByRole("button", { name: /^Open thread/ })).toBeNull();
      expect(screen.getByRole("button", { name: "Nudge again, reply to c1 widgets#12" })).toHaveAttribute("data-opt", "2");
      await emit(boardState({ rev: 2, cards: [escalate()] }));
      expect(screen.getByRole("link", { name: "Open thread, c1 widgets#12" })).toHaveAttribute("data-opt", "1");
      expect(screen.getByRole("button", { name: "Nudge again, reply to c1 widgets#12" })).toHaveAttribute("data-opt", "2");
      await emit(boardState({ rev: 3, cards: [escalate({}, { link: null })] }));
      await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
      await tick(0);
      await user.click(within(screen.getByRole("dialog", { name: "widgets#12" })).getByRole("button", { name: "Close link, reply to c1 widgets#12" }));
      await tick(10_000);
      expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "c1" }), { text: "Close link" });
    });

    it("renders the same in the full message, with the idle age still counting", async () => {
      const { api, user } = await mount(boardState({ cards: [escalate()] }), { api: quiet });
      await pick(user, "c1 widgets#12", "Full message for c1 widgets#12");
      await tick(0);
      const dialog = screen.getByRole("dialog", { name: "widgets#12" });
      expect(within(dialog).getByText("widgets#12 stopped and isn't responding.")).toHaveClass("nc-dlg-ask");
      const facts = within(dialog).getByRole("list", { name: "What happened" });
      expect(within(facts).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Idle 30m", "2 nudges unanswered"]);
      const answers = within(dialog).getByRole("group", { name: "Answers" });
      expect(within(answers).getByRole("link", { name: "Open thread, c1 widgets#12" })).toHaveAttribute("href", THREAD);
      expect(within(answers).getAllByRole("button").map((b) => b.textContent)).toEqual(["Nudge again", "Relaunch", "Close link"]);
      expect(within(dialog).queryByRole("link", { name: "Open the thread for c1 widgets#12" })).toBeNull();
      noCode(dialog);
      await tick(60_000);
      expect(within(facts).getAllByRole("listitem")[0]).toHaveTextContent("Idle 31m");
      await user.click(within(answers).getByRole("link", { name: "Open thread, c1 widgets#12" }));
      await tick(10_000);
      expect(api.answerCard).not.toHaveBeenCalled();
    });
  });
});

describe("Needs you decision target", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: Date.parse("2026-12-01T10:30:00Z") });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const tile = (id: string) => document.querySelector<HTMLElement>(`article[data-card="${id}"]`)!;
  const target = (id: string) => tile(id).querySelector<HTMLElement>(".nc-target")!;

  it("keeps the ticket number and its repository together and names a cross-repository merge in full", async () => {
    await mount(boardState({ cards: [card({ repo: "acme/catalog", label: "catalog#48", ticket: "th-48", options: ["merge", "hold"], text: '**ACTION NEEDED:** reply "merge" to merge #807, here: https://github.com/acme/storefront/pull/807' })] }));
    const key = tile("c1").querySelector(".nc-key")!;
    expect(key).toHaveTextContent("#48catalog");
    expect(within(key as HTMLElement).getByText("#48")).toHaveClass("nc-num");
    expect(within(key as HTMLElement).getByText("catalog")).toHaveClass("nc-repo");
    expect(target("c1")).toHaveTextContent("Merge PR acme/storefront#807?");
    expect(target("c1")).not.toHaveAttribute("data-sure");
    expect(target("c1").closest(".nc-line")!.previousElementSibling).toHaveClass("nc-top");
    expect(target("c1").closest(".nc-line")!.nextElementSibling).toHaveClass("nc-act");
    expect(within(target("c1")).getByRole("link", { name: "Open PR acme/storefront#807" })).toHaveAttribute("href", "https://github.com/acme/storefront/pull/807");
  });

  it("tells two PRs with one number in different repositories apart and routes each answer to its own card", async () => {
    const { api, user } = await mount(
      boardState({
        cards: [
          card({ id: "w", repo: "acme/widgets", label: "widgets#12", ticket: "th-12", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/widgets/pull/48' }),
          card({ id: "g", token: "t2", repo: "acme/gizmo", label: "gizmo#12", ticket: "th-g12", text: '**ACTION NEEDED:** reply "merge" to merge #48, here: https://github.com/acme/gizmo/pull/48' }),
        ],
      }),
    );
    expect(target("w")).toHaveTextContent("Merge PR acme/widgets#48?");
    expect(target("g")).toHaveTextContent("Merge PR acme/gizmo#48?");
    await user.click(within(tile("g")).getByRole("button", { name: "merge, reply to g gizmo#12" }));
    await tick(5100);
    expect(api.answerCard).toHaveBeenCalledTimes(1);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "g", ticket: "th-g12", repo: "acme/gizmo" }), { text: "merge" });
  });

  it("qualifies a bare merge number by the card's repository, or by the ticket's worker PR, and says when it cannot", async () => {
    const tree = [
      ticket(48, { thread: "th-48", repo: "acme/catalog", issue: "acme/catalog#48", label: "catalog#48", workers: [worker("w-48", { pr: pr(807, { url: "https://github.com/acme/storefront/pull/807" }) })] }),
      ticket(49, { thread: "th-49", repo: "acme/catalog", issue: "acme/catalog#49", label: "catalog#49", workers: [worker("w-a", { pr: pr(5, { url: "https://github.com/acme/storefront/pull/5" }) }), worker("w-b", { pr: pr(5, { url: "https://github.com/acme/billing/pull/5" }) })] }),
    ];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "own", text: "Merge #81 at d4db97c?\nChecks are green." }),
          card({ id: "away", token: "t2", repo: "acme/catalog", label: "catalog#48", ticket: "th-48", text: "Merge #807 at d4db97c?" }),
          card({ id: "two", token: "t3", repo: "acme/catalog", label: "catalog#49", ticket: "th-49", text: "Merge #5 at d4db97c?" }),
          card({ id: "none", token: "t4", repo: null, label: "PROJ-7", ticket: null, text: "Merge #81 at d4db97c?" }),
        ],
      }),
    );
    expect(target("own")).toHaveTextContent("Merge PR acme/widgets#81?");
    expect(target("away")).toHaveTextContent("Merge PR acme/storefront#807?");
    expect(target("two")).toHaveTextContent("Which one: PR acme/storefront#5 or PR acme/billing#5? See Full message.");
    expect(target("none")).toHaveTextContent("Merge PR #81 from which repository? See Full message.");
    for (const id of ["own", "away"]) expect(target(id)).not.toHaveAttribute("data-sure");
    for (const id of ["two", "none"]) expect(target(id)).toHaveAttribute("data-sure", "false");
    expect(within(tile("none")).getByRole("button", { name: "Open full message" })).toHaveTextContent("Full message");
  });

  it("lists every change when the links disagree and never picks one", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "r", kind: "report", options: [], text: "Both https://github.com/acme/widgets/pull/152 and https://github.com/acme/gizmo/pull/152 fail the same check." }),
          card({ id: "h", token: "t2", kind: "report", options: [], text: "Both https://github.com/acme/widgets/pull/48 and https://git.acme.example/acme/widgets/pull/48 fail." }),
          card({ id: "b", token: "t3", options: ["first", "second"], text: '**ACTION NEEDED:** pick which lands first, PR #60 or PR #61: reply "first" or "second"' }),
        ],
      }),
    );
    expect(target("r")).toHaveTextContent("Which one: PR acme/widgets#152 or PR acme/gizmo#152? See Full message.");
    expect(target("h")).toHaveTextContent("Which one: PR acme/widgets#48 or PR git.acme.example/acme/widgets#48? See Full message.");
    expect(target("b")).toHaveTextContent("Which one: PR #60 or PR #61? See Full message.");
    for (const id of ["r", "h", "b"]) expect(target(id)).toHaveAttribute("data-sure", "false");
  });

  it("names the ticket's own issue when the card names no change, for blockers and other trackers", async () => {
    const tree = [ticket(12, { thread: "th-12" }), ticket(7, { thread: "th-jira", label: "PROJ-7", issue: "PROJ-7", repo: null, tracker: "jira" })];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "k", kind: "blocker", ticket: "th-12", options: ["fix main first", "merge past it"], text: "Main is red on the save test." }),
          card({ id: "j", token: "t2", label: "PROJ-7", repo: null, ticket: "th-jira", options: ["yes", "no"], text: "Ship the export?" }),
          card({ id: "n", token: "t3", label: null, repo: null, ticket: null, kind: "report", options: [], text: "Something happened." }),
        ],
      }),
    );
    expect(target("k")).toHaveTextContent("Your call on issue acme/widgets#12");
    expect(within(tile("k")).getByText("Blocker")).toHaveClass("dc-verdict");
    expect(target("j")).toHaveTextContent("Your call on issue PROJ-7");
    expect(target("n")).toHaveTextContent("No target named. See Full message.");
  });

  it("names a GitLab merge request with its host and path", async () => {
    const url = "https://gitlab.acme.example/group/gizmo/-/merge_requests/48";
    await mount(boardState({ cards: [card({ label: "gizmo#7", repo: "group/gizmo", text: `**ACTION NEEDED:** merge #48 at head d4db97c: reply "merge", here: ${url}` })] }));
    expect(target("c1")).toHaveTextContent("Merge MR gitlab.acme.example/group/gizmo!48?");
  });

  it("qualifies a short token only by the card's own repository or one board PR, else asks", async () => {
    const tree = [ticket(13, { repo: "acme/gizmo", issue: "acme/gizmo#13", label: "gizmo#13", pr: pr(49, { url: "https://github.com/acme/gizmo/pull/49" }) })];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "a", options: ["a", "b"], text: 'settle [[pr:gizmo#48]]: reply "a" or "b"' }),
          card({ id: "b", token: "t2", options: ["a", "b"], text: 'settle [[pr:widgets#48]]: reply "a" or "b"' }),
          card({ id: "c", token: "t3", options: ["a", "b"], text: 'settle [[pr:gizmo#49]]: reply "a" or "b"' }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which repository has PR gizmo#48? See Full message.");
    expect(target("a")).toHaveAttribute("data-sure", "false");
    expect(target("b")).toHaveTextContent("Your call on PR acme/widgets#48");
    expect(within(target("c")).getByRole("link", { name: "Open PR acme/gizmo#49" })).toHaveAttribute("href", "https://github.com/acme/gizmo/pull/49");
  });

  it("never lets a board PR elsewhere settle a bare number the card or its ticket contradicts", async () => {
    const tree = [
      ticket(12, { thread: "thread-1", workers: [worker("w-1", { pr: pr(81, { url: "https://github.com/acme/widgets/pull/81" }) }), worker("w-2", { pr: pr(81, { url: "https://github.com/acme/storefront/pull/81" }) })] }),
      ticket(30, { thread: "thread-30", repo: "acme/widgets", issue: "acme/widgets#30", label: "widgets#30", pr: pr(81, { url: "https://github.com/acme/widgets/pull/81" }) }),
    ];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "a", text: "Merge #81 at d4db97c?", prUrl: "https://github.com/acme/storefront/pull/90", ticket: "thread-9" }),
          card({ id: "b", token: "t2", text: "Merge #81 at d4db97c?" }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which one: PR #81 or PR acme/storefront#90? See Full message.");
    expect(within(target("a")).queryByRole("link")).toBeNull();
    expect(target("b")).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/storefront#81? See Full message.");
    expect(within(target("b")).queryByRole("link")).toBeNull();
  });

  it("doubts a merge gate whose here link names a different PR from the one it merges", async () => {
    await mount(
      boardState({ cards: [card({ text: '**ACTION NEEDED:** reply "merge" to merge #81, here: https://github.com/acme/widgets/pull/81', prUrl: "https://github.com/acme/storefront/pull/81" })] }),
    );
    expect(target("c1")).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/storefront#81? See Full message.");
    expect(within(target("c1")).queryByRole("link")).toBeNull();
  });

  it("names a written-out cross-repository PR and doubts options or links that point elsewhere", async () => {
    const tree = [ticket(12, { thread: "thread-1", issue: "acme/widgets#12" })];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "a", options: ["merge", "hold"], text: 'Merge PR acme/storefront#81? Reply "merge" or "hold".' }),
          card({ id: "b", token: "t2", options: ["Merge PR acme/storefront#81", "Merge PR acme/billing#82"], text: "Which one ships first?" }),
          card({ id: "c", token: "t3", options: ["close", "keep"], text: 'Close https://github.com/acme/billing/issues/5 as a duplicate? Reply "close" or "keep".' }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Merge PR acme/storefront#81?");
    expect(target("a")).not.toHaveAttribute("data-sure");
    expect(target("b")).toHaveTextContent("Which one: PR acme/storefront#81 or PR acme/billing#82? See Full message.");
    expect(target("c")).toHaveTextContent("Which one: issue acme/widgets#12 or acme/billing#5? See Full message.");
  });

  it("names a relayed worker's own issue and never calls a plain label an issue", async () => {
    const tree = [ticket(12, { thread: "thread-1", issue: "acme/widgets#12", workers: [{ ...worker("w-81"), issue: "acme/storefront#81" } as ReturnType<typeof worker>] })];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "a", options: ["close", "keep"], text: 'Close its issue? Reply "close" or "keep".', worker: { thread: "w-81", label: "storefront#81", link: null, gate: "close" } }),
          card({ id: "b", token: "t2", repo: null, label: "Cut a release", ticket: null, kind: "report", options: [], text: "Release notes are ready." }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Your call on issue acme/storefront#81");
    expect(target("b")).toHaveTextContent("No target named. See Full message.");
  });

  it("finds the step of an inspan merge gate through its exact PR", async () => {
    const url = "https://github.com/acme/widgets/pull/81";
    const tree = [ticket(12, { thread: "thread-1", progress: { step: 2, of: 4, merged: 1 }, workers: [worker("w-1", { step: { n: 1, of: 4 }, pr: pr(80, { url: "https://github.com/acme/widgets/pull/80" }) }), worker("w-2", { step: { n: 2, of: 4 }, pr: pr(81, { url }) })] })];
    await mount(boardState({ tree, cards: [card({ worker: null, prUrl: url })] }));
    expect(target("c1")).toHaveTextContent("Merge PR acme/widgets#81? Step 2 of 4");
  });

  it("adds the worker's step when the board knows it", async () => {
    const tree = [ticket(12, { thread: "thread-1", progress: { step: 2, of: 4, merged: 1 }, workers: [worker("w-1", { step: { n: 1, of: 4 }, done: true }), worker("w-2", { step: { n: 2, of: 4 } })] })];
    await mount(boardState({ tree, cards: [card({ worker: { thread: "w-2", label: "widgets#12 PR 2/4", link: null, gate: "merge" }, prUrl: "https://github.com/acme/widgets/pull/81" })] }));
    expect(within(target("c1")).getByText("Step 2 of 4")).toHaveClass("nc-step");
    expect(target("c1")).toHaveTextContent("Merge PR acme/widgets#81? Step 2 of 4");
  });

  it("leaves the step out when a ticket has only one", async () => {
    const tree = [ticket(12, { thread: "thread-1", progress: { step: 1, of: 1, merged: 0 }, workers: [worker("w-1", { step: { n: 1, of: 1 } })] })];
    await mount(boardState({ tree, cards: [card({ worker: { thread: "w-1", label: "widgets#12 PR 1/1", link: null, gate: "merge" }, prUrl: "https://github.com/acme/widgets/pull/81" })] }));
    expect(target("c1")).toHaveTextContent(/Merge PR acme\/widgets#81\?$/);
  });

  it("finds the step through a worker's follow-up PR too", async () => {
    const url = "https://github.com/acme/widgets/pull/82";
    const tree = [ticket(12, { thread: "thread-1", progress: { step: 3, of: 4, merged: 2 }, workers: [worker("w-3", { step: { n: 3, of: 4 }, pr: pr(81, { url: "https://github.com/acme/widgets/pull/81" }), otherPrs: [pr(82, { url })] })] })];
    await mount(boardState({ tree, cards: [card({ worker: null, text: "Merge #82 at d4db97c?", prUrl: url })] }));
    expect(target("c1")).toHaveTextContent("Merge PR acme/widgets#82? Step 3 of 4");
  });

  it("doubts a linked PR when the answers choose between two PRs", async () => {
    await mount(
      boardState({ cards: [card({ options: ["Ship PR acme/widgets#81", "Ship PR acme/billing#82"], text: "Which ships first? here: https://github.com/acme/widgets/pull/81", prUrl: "https://github.com/acme/widgets/pull/81" })] }),
    );
    expect(target("c1")).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/billing#82? See Full message.");
  });

  const preview = (head: string, tail: string) => ({ text: `${head}${"Checks are green. ".repeat(30)}`.slice(0, 400 - tail.length) + tail + "...", textCut: true });
  const merging = { options: ["merge", "hold"] };

  it("doubts a linked PR when one answer names a different PR, written out or linked", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", options: ["Ship PR acme/billing#82", "Hold"], text: "Your call, here: https://github.com/acme/widgets/pull/81" }),
          card({ id: "b", token: "t2", options: ["Ship https://github.com/acme/billing/pull/92", "Hold"], text: "Your call, here: https://github.com/acme/widgets/pull/91" }),
          card({ id: "c", token: "t3", options: ["Ship PR acme/billing#72...", "Ship PR acme/widgets#71"], text: "Pick one." }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/billing#82? See Full message.");
    expect(target("b")).toHaveTextContent("Which one: PR acme/widgets#91 or PR acme/billing#92? See Full message.");
    expect(target("c")).toHaveTextContent("Which one: PR acme/billing#72 or PR acme/widgets#71? See Full message.");
  });

  it("says a PR number the card's preview cuts short may be cut short", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge PR acme/widgets#123') }),
          card({ id: "b", token: "t2", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge PR acme/widgets#9'), prUrl: "https://github.com/acme/widgets/pull/81" }),
          card({ id: "c", token: "t3", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge #15'), prUrl: "https://github.com/acme/widgets/pull/82" }),
          card({ id: "d", token: "t4", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge MR acme/widgets!15'), prUrl: "https://github.com/acme/widgets/pull/152" }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("b")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("c")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("d")).toHaveTextContent("Which MR? Its number may be cut short. See Full message.");
  });

  it("reads a bare merge number cut short in any case, and takes its forge from the card's link", async () => {
    const branch = preview('Reply "merge" to merge PR #83, here: https://github.com/acme/widgets/pull/83. ', " then merge release/2026");
    await mount(
      boardState({
        cards: [
          card({ id: "a", ...merging, ...preview("Checks are green. ", 'Reply "MERGE" to MERGE #15'), prUrl: "https://github.com/acme/widgets/pull/82" }),
          card({ id: "b", token: "t2", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge #') }),
          card({ id: "c", token: "t3", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge #15'), prUrl: "https://gitlab.acme.example/team/widgets/-/merge_requests/152" }),
          card({ id: "d", token: "t4", ...merging, ...branch, glanceText: branch.text.replace(/\.\.\.$/, " too.") }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("b")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("c")).toHaveTextContent("Which MR? Its number may be cut short. See Full message.");
    expect(target("d")).toHaveTextContent("Merge PR acme/widgets#83?");
  });

  it("reads an answer's link whole even when the answer ends in dots, and asks when two changes share a name", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", options: ["Ship https://github.com/acme/widgets/pull/8...", "Hold"], text: "Your call, here: https://github.com/acme/widgets/pull/81" }),
          card({ id: "b", token: "t2", options: ["Ship https://g.example/a/b/-/merge_requests/81", "Hold"], text: "Your call, here: https://gitlab.com/g.example/a/b/-/merge_requests/81" }),
          card({ id: "c", token: "t3", options: ["Ship https://g.example/a/b/-/merge_requests/71", "Ship https://gitlab.com/g.example/a/b/-/merge_requests/71"], text: "Pick one." }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which one: PR acme/widgets#81 or PR acme/widgets#8? See Full message.");
    expect(target("b")).toHaveTextContent("More than one has that name. See Full message.");
    expect(target("c")).toHaveTextContent("More than one has that name. See Full message.");
  });

  it("doubts a cut PR number that another repository's link only starts like", async () => {
    await mount(boardState({ cards: [card({ ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge PR acme/widgets#15'), prUrl: "https://github.com/acme/widgets-next/pull/152" })] }));
    expect(target("c1")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
  });

  it("doubts a PR link the card's preview cuts short even when the card's own link starts like it", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge PR #153, here: https://github.com/acme/widgets/pull/15'), prUrl: "https://github.com/acme/widgets/pull/152" }),
          card({ id: "b", token: "t2", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge it, here: https://gitlab.acme.example/team/widgets/-/merge_requests/'), prUrl: "https://gitlab.acme.example/team/widgets/-/merge_requests/9" }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which PR? Its link may be cut short. See Full message.");
    expect(target("b")).toHaveTextContent("Which MR? Its link may be cut short. See Full message.");
  });

  it("doubts the card's PR when the server left the link or the number out of a cut request", async () => {
    const prUrl = "https://github.com/acme/widgets/pull/152";
    await mount(
      boardState({
        cards: [
          card({ id: "a", ...merging, text: 'Reply "merge" to merge it, here:...', textCut: true, prUrl }),
          card({ id: "b", token: "t2", ...merging, text: 'Reply "merge" to merge PR...', textCut: true, prUrl }),
          card({ id: "c", token: "t3", ...merging, text: 'Reply "merge" to merge it, here:...', textCut: true, prUrl: "https://gitlab.acme.example/team/widgets/-/merge_requests/9" }),
          card({ id: "d", token: "t4", ...merging, text: 'Reply "merge" to merge it, here:...', prUrl }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which PR? Its link may be cut short. See Full message.");
    expect(target("b")).toHaveTextContent("Which PR? Its link may be cut short. See Full message.");
    expect(target("c")).toHaveTextContent("Which MR? Its link may be cut short. See Full message.");
    expect(target("d")).toHaveTextContent("Your call on PR acme/widgets#152");
  });

  const lost = 'Reply "merge" to merge it, here: the release...';
  it.each([
    ["the link's words", lost],
    ["another PR before them", "PR acme/widgets#152 landed, so merge the release..."],
    ["a number in them", "PR acme/widgets#152 landed, so merge the release #153..."],
    ["a number after here", 'Reply "merge" to merge PR acme/widgets#152, here: the fix for #12...'],
    ["half a name after here", 'Reply "merge" to merge it, here: acme/widgets#15...'],
    ["another PR's link before them", "PR acme/widgets#152 is in, see here: https://github.com/acme/widgets/pull/152; now merge the release..."],
    ["a link to something else before them", "See the notes here: https://acme.example/ci then merge the release..."],
    ["the start of its link", 'PR acme/widgets#152 landed. Reply "merge" to merge it, here: https://github.com/acme/widgets/pu...'],
    ["another PR in quotes", 'PR acme/widgets#152 landed. Merge it (replaces "PR #151") from...'],
  ])("doubts the card's PR when a cut request keeps only %s", async (_, text) => {
    const prUrl = "https://github.com/acme/widgets/pull/152";
    await mount(boardState({ cards: [card({ ...merging, text, textCut: true, prUrl })] }));
    expect(target("c1")).toHaveTextContent("Which PR? Its link may be cut short. See Full message.");
  });

  const landed = "PR acme/widgets#81 landed. Checks are green.";
  it.each([
    ["to approve", `${landed} Please approve...`],
    ["to approve, with the link's words", `${landed} Please approve the release PR...`],
    ["to review", `${landed} Review the release PR...`],
    ["after prose about a merge", "The merge of PR acme/widgets#81 went fine. Please approve the release PR..."],
    ["it words in its own way", `${landed} Sign off on the release PR...`],
    ["worded in its own way after prose about a merge", "The merge of PR acme/widgets#81 went fine. Sign off on the release PR..."],
  ])("doubts an earlier PR when the cut took the link of a request %s", async (_, text) => {
    await mount(boardState({ cards: [card({ text, textCut: true })] }));
    expect(target("c1")).toHaveTextContent("Which PR? Its link may be cut short. See Full message.");
  });

  it.each([
    ["the cut request names it", "Please approve PR acme/widgets#81 for the pilot and..."],
    ["the request ends before the cut", "Please approve PR acme/widgets#81 for the pilot. Checks are green and..."],
    ["a merge names it in a longer sentence", "Checks are green, so merge PR acme/widgets#81 after the freeze and..."],
  ])("keeps the PR of a cut card when %s", async (_, text) => {
    await mount(boardState({ cards: [card({ text, textCut: true })] }));
    expect(target("c1")).toHaveTextContent("PR acme/widgets#81");
    expect(target("c1")).not.toHaveTextContent("Which PR?");
  });

  it("names no PR for a cut request on a card with none", async () => {
    await mount(boardState({ cards: [card({ text: "Please approve the budget for...", textCut: true })] }));
    expect(target("c1")).not.toHaveTextContent("Which PR?");
  });

  it("doubts a blocker's PR only when its own link was cut", async () => {
    const prUrl = "https://github.com/acme/widgets/pull/152";
    await mount(
      boardState({
        cards: [
          card({ id: "a", kind: "blocker", text: lost, textCut: true, prUrl }),
          card({ id: "b", token: "t2", kind: "blocker", text: "The merge train stopped and...", textCut: true, prUrl }),
          card({ id: "c", token: "t3", ...merging, text: "Merge PR acme/widgets#152 once the release...", textCut: true, prUrl }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which PR? Its link may be cut short. See Full message.");
    expect(target("b")).toHaveTextContent("PR acme/widgets#152");
    expect(target("c")).toHaveTextContent("Merge PR acme/widgets#152?");
  });

  it("doubts a cut PR number even when the card's own link starts like it", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge PR acme/widgets#123'), prUrl: "https://github.com/acme/widgets/pull/12345" }),
          card({ id: "b", token: "t2", ...merging, ...preview("Checks are green. ", 'Reply "merge" to merge #15'), prUrl: "https://github.com/acme/widgets/pull/152" }),
          card({ id: "c", token: "t3", options: ["a", "b"], ...preview("Checks are green. ", " Compare PR acme/billing#81 against PR acme/widgets#15"), prUrl: "https://github.com/acme/widgets/pull/153" }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("b")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
    expect(target("c")).toHaveTextContent("Which PR? Its number may be cut short. See Full message.");
  });

  it("reads a whole PR number before an ellipsis the server did not add, and prose after PR", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", ...merging, text: 'Reply "merge" to merge PR acme/widgets#123...' }),
          card({ id: "b", token: "t2", ...merging, ...preview('Reply "merge" to merge PR #82, here: https://github.com/acme/widgets/pull/82. ', " Checks on the PR are") }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Merge PR acme/widgets#123?");
    expect(target("b")).toHaveTextContent("Merge PR acme/widgets#82?");
  });

  it("never takes a short label for the owner of a short token", async () => {
    await mount(boardState({ cards: [card({ repo: null, label: "gizmo#12", options: ["a", "b"], text: 'settle [[pr:gizmo#48]]: reply "a" or "b"' })] }));
    expect(target("c1")).toHaveTextContent("Which repository has PR gizmo#48? See Full message.");
  });

  it("tells a GitLab.com or Jira issue link apart from the ticket's own issue", async () => {
    const tree = [ticket(81, { thread: "th-g", repo: "team/widgets", issue: "team/widgets#81", label: "widgets#81" }), ticket(7, { thread: "th-j", repo: null, issue: "PROJ-7", label: "PROJ-7" })];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "g", repo: "team/widgets", label: "widgets#81", ticket: "th-g", options: ["close", "keep"], text: 'Close https://gitlab.com/team/widgets/-/issues/81? Reply "close" or "keep".' }),
          card({ id: "j", token: "t2", repo: null, label: "PROJ-7", ticket: "th-j", options: ["close", "keep"], text: 'Close https://jira.example/browse/PROJ-8? Reply "close" or "keep".' }),
          card({ id: "s", token: "t3", repo: null, label: "PROJ-7", ticket: "th-j", options: ["close", "keep"], text: 'Close https://jira.example/browse/PROJ-7? Reply "close" or "keep".' }),
        ],
      }),
    );
    expect(target("g")).toHaveTextContent("Which one: issue team/widgets#81 or gitlab.com/team/widgets#81? See Full message.");
    expect(target("j")).toHaveTextContent("Which one: issue PROJ-7 or jira.example/PROJ-8? See Full message.");
    expect(target("s")).toHaveTextContent("Your call on issue PROJ-7");
  });

  it("keeps an issue's site, port and context path as the server does", async () => {
    const tree = [
      ticket(7, { thread: "th-a", repo: null, issue: "jira-a.example/PROJ-7", label: "PROJ-7" }),
      ticket(81, { thread: "th-g", repo: "gitlab.acme.example/team/widgets", issue: "gitlab.acme.example/team/widgets#81", label: "widgets#81" }),
      ticket(82, { thread: "th-p", repo: "gitlab.acme.example/team/widgets", issue: "https://gitlab.acme.example:8443/team/widgets/-/issues/82", label: "widgets#82" }),
    ];
    await mount(
      boardState({
        tree,
        cards: [
          card({ id: "a", repo: null, label: "PROJ-7", ticket: "th-a", options: ["close", "keep"], text: 'Close https://jira-b.example/browse/PROJ-7? Reply "close" or "keep".' }),
          card({ id: "w", token: "t2", repo: "gitlab.acme.example/team/widgets", label: "widgets#81", ticket: "th-g", options: ["close", "keep"], text: 'Close https://www.gitlab.acme.example/team/widgets/-/issues/81? Reply "close" or "keep".' }),
          card({ id: "p", token: "t3", repo: "gitlab.acme.example/team/widgets", label: "widgets#82", ticket: "th-p", options: ["close", "keep"], text: 'Close https://gitlab.acme.example:8443/team/widgets/-/issues/82? Reply "close" or "keep".' }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which one: issue jira-a.example/PROJ-7 or jira-b.example/PROJ-7? See Full message.");
    expect(target("w")).toHaveTextContent("Which one: issue gitlab.acme.example/team/widgets#81 or www.gitlab.acme.example/team/widgets#81? See Full message.");
    expect(target("p")).toHaveTextContent("Your call on issue https://gitlab.acme.example:8443/team/widgets/-/issues/82");
  });

  it("checks answers against a short token's resolved repository, and asks for an owner in answers too", async () => {
    await mount(
      boardState({
        cards: [
          card({ id: "a", options: ["Ship PR acme/widgets#81", "Ship PR other/widgets#81"], text: "Ship [[pr:widgets#81]] which way?" }),
          card({ id: "b", token: "t2", repo: null, label: "gizmo#12", options: ["take [[pr:gizmo#48]]", "drop it"], text: "Pick one." }),
        ],
      }),
    );
    expect(target("a")).toHaveTextContent("Which one: PR acme/widgets#81 or PR other/widgets#81? See Full message.");
    expect(target("b")).toHaveTextContent("Which repository has PR gizmo#48? See Full message.");
  });

  it("keeps a dotted GitLab group as part of the path when it matches the card's own MR", async () => {
    const url = "https://gitlab.acme.example/team.tools/sub/widgets/-/merge_requests/81";
    await mount(boardState({ cards: [card({ repo: "gitlab.acme.example/team.tools/sub/widgets", options: ["ok", "hold"], text: 'Settle MR team.tools/sub/widgets!81? Reply "ok" or "hold".', prUrl: url })] }));
    expect(within(target("c1")).getByRole("link", { name: "Open MR gitlab.acme.example/team.tools/sub/widgets!81" })).toHaveAttribute("href", url);
  });

  it("matches a written-out self-hosted MR to its own link", async () => {
    const url = "https://gitlab.acme.example/team/widgets/-/merge_requests/81";
    await mount(boardState({ cards: [card({ repo: "gitlab.acme.example/team/widgets", options: ["merge", "hold"], text: 'Merge MR gitlab.acme.example/team/widgets!81? Reply "merge" or "hold".', prUrl: url })] }));
    expect(target("c1")).toHaveTextContent("Your call on MR gitlab.acme.example/team/widgets!81");
    expect(within(target("c1")).getByRole("link", { name: "Open MR gitlab.acme.example/team/widgets!81" })).toHaveAttribute("href", url);
  });

  it("names a duplicate decision's issue, keeps both ticket numbers in its answers, sends the exact answer and states the consequence once", async () => {
    const options = ["Close #985 as duplicate of #982", "Launch anyway", "Hold"];
    const text = "**ACTION NEEDED:** console#982 may already cover this CI timeout. Launching starts a second worker on the same tests.";
    const tree = [
      ticket(985, { thread: "th-d", repo: "acme/console", issue: "acme/console#985", label: "console#985" }),
      ticket(985, { thread: "th-e", repo: "acme/billing", issue: "acme/billing#985", label: "billing#985" }),
    ];
    const { api, user } = await mount(
      boardState({
        tree,
        cards: [
          card({ id: "d", repo: "acme/console", label: "console#985", ticket: "th-d", options, text }),
          card({ id: "e", token: "t2", repo: "acme/billing", label: "billing#985", ticket: "th-e", options, text }),
        ],
      }),
    );
    expect(target("d")).toHaveTextContent("Your call on issue acme/console#985");
    expect(target("e")).toHaveTextContent("Your call on issue acme/billing#985");
    for (const id of ["d", "e"]) {
      const t = tile(id);
      expect(within(t).getByRole("button", { name: /^Close #985 as duplicate of #982, reply to/ })).toHaveTextContent("Close #985 as duplicate of #982");
      expect(t.textContent?.split("second worker").length).toBe(2);
    }
    await user.click(within(tile("e")).getByRole("button", { name: /^Close #985 as duplicate of #982, reply to/ }));
    await tick(5100);
    expect(api.answerCard).toHaveBeenCalledTimes(1);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "e", ticket: "th-e" }), { text: "Close #985 as duplicate of #982" });
  });

  it("tabs from the answers to More, then Full message, Reply and Discuss, and returns focus from the dialog", async () => {
    const { user } = await mount(boardState({ cards: [card({ prUrl: "https://github.com/acme/widgets/pull/81" })] }));
    const t = tile("c1");
    within(t).getByRole("button", { name: "merge, reply to c1 widgets#12" }).focus();
    const order = ["hold, reply to c1 widgets#12", "More for c1 widgets#12", "Open full message", "Reply in your own words to c1 widgets#12", "Discuss c1 widgets#12"];
    for (const name of order) {
      await user.tab();
      expect(document.activeElement).toBe(within(t).getByRole("button", { name }));
    }
    const full = within(t).getByRole("button", { name: "Open full message" });
    await user.keyboard("{Shift>}{Tab}{Tab}{/Shift}");
    expect(document.activeElement).toBe(full);
    await user.keyboard("{Enter}");
    await tick(0);
    const dialog = screen.getByRole("dialog", { name: "widgets#12" });
    expect(within(dialog).getByText("Full message", { selector: ".nc-dlg-kind" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(full).toHaveFocus();
  });

  it("renders eligible unticketed loose PR cards with cause-specific fix actions, visible Dismiss, and compact text", async () => {
    const url = "https://github.com/acme/widgets/pull/7";
    const { api, user } = await mount(
      boardState({
        cards: [
          card({
            id: "lc1",
            kind: "report",
            label: "github",
            ticket: null,
            link: null,
            repo: "acme/widgets",
            prUrl: url,
            options: ["Rebase & resolve"],
            text: `acme/widgets#7 conflicts with its base branch at 1111111: rebase it on its base branch, here: ${url}`,
            loosePr: {
              cause: "conflict",
              repo: "acme/widgets",
              number: 7,
              head: "1111111111111111111111111111111111111111",
              branch: "feat/fix-7",
              baseBranch: "release/2026-q4-platform-hotfix-branch",
              action: "Rebase & resolve",
            },
          }),
          card({
            id: "lc2",
            token: "t2",
            kind: "report",
            label: "github",
            ticket: null,
            link: null,
            repo: "acme/widgets",
            prUrl: "https://github.com/acme/widgets/pull/8",
            options: ["Fix checks"],
            text: "acme/widgets#8 fails a check that counts at 2222222: fix the failing check, here: https://github.com/acme/widgets/pull/8",
            loosePr: {
              cause: "checks",
              repo: "acme/widgets",
              number: 8,
              head: "2222222222222222222222222222222222222222",
              branch: "feat/fix-8",
              baseBranch: "main",
              action: "Fix checks",
            },
          }),
          card({
            id: "lc3",
            token: "t3",
            kind: "report",
            label: "github",
            ticket: null,
            link: null,
            repo: "acme/widgets",
            prUrl: "https://github.com/acme/widgets/pull/9",
            options: ["Address review"],
            text: "acme/widgets#9 has unresolved review threads that block its merge at 3333333: resolve the review threads, here: https://github.com/acme/widgets/pull/9",
            loosePr: {
              cause: "threads",
              repo: "acme/widgets",
              number: 9,
              head: "3333333333333333333333333333333333333333",
              branch: "feat/fix-9",
              baseBranch: "main",
              action: "Address review",
            },
          }),
        ],
      }),
    );

    const t1 = tile("lc1");
    expect(within(target("lc1")).getByRole("link", { name: "Open PR acme/widgets#7" })).toHaveAttribute("href", url);
    expect(t1).toHaveTextContent("Conflicts with base branch at 1111111");
    expect(t1).toHaveTextContent("Rebase on base branch, or dismiss.");
    expect(t1.textContent).not.toContain("release/2026-q4-platform-hotfix-branch");
    expect(t1.textContent).not.toContain("no ticket tracks it");
    expect(t1.textContent).not.toContain("wf.merge");
    const fixBtn = within(t1).getByRole("button", { name: "Rebase & resolve, reply to lc1 github" });
    const dismissBtn = within(t1).getByRole("button", { name: "Dismiss lc1 github" });
    expect(fixBtn).toBeVisible();
    expect(dismissBtn).toBeVisible();

    expect(tile("lc2")).toHaveTextContent("Failing required check at 2222222");
    expect(within(tile("lc2")).getByRole("button", { name: "Fix checks, reply to lc2 github" })).toBeVisible();
    expect(tile("lc3")).toHaveTextContent("Unresolved review threads at 3333333");
    expect(within(tile("lc3")).getByRole("button", { name: "Address review, reply to lc3 github" })).toBeVisible();

    await user.click(fixBtn);
    await tick(5100);
    expect(api.answerCard).toHaveBeenCalledTimes(1);
    expect(api.answerCard).toHaveBeenCalledWith(expect.objectContaining({ id: "lc1" }), { text: "Rebase & resolve" });

    await user.click(within(tile("lc2")).getByRole("button", { name: "Dismiss lc2 github" }));
    await tick(5100);
    expect(api.dismissCard).toHaveBeenCalledTimes(1);
    expect(api.dismissCard).toHaveBeenCalledWith(expect.objectContaining({ id: "lc2" }));
  });

  it("degrades gracefully for ineligible loose PR cards, keeping the PR link, explanation, and visible Dismiss button", async () => {
    const url = "https://github.com/acme/widgets/pull/14";
    const { api, user } = await mount(
      boardState({
        cards: [
          card({
            id: "fork1",
            kind: "report",
            label: "github",
            ticket: null,
            link: null,
            repo: "acme/widgets",
            prUrl: url,
            options: [],
            text: `acme/widgets#14 conflicts with its base branch at 1111111: rebase it on its base branch, here: ${url}`,
            loosePr: {
              cause: "conflict",
              repo: "acme/widgets",
              number: 14,
              head: "1111111111111111111111111111111111111111",
              branch: "external-fix",
              baseBranch: "main",
              reason: "Fork PR: act on GitHub or dismiss.",
            },
          }),
          card({
            id: "app1",
            token: "t2",
            kind: "report",
            label: "github",
            ticket: null,
            link: null,
            repo: "acme/widgets",
            prUrl: "https://github.com/acme/widgets/pull/15",
            options: [],
            text: "acme/widgets#15 fails a check that counts at 2222222: fix the failing check, here: https://github.com/acme/widgets/pull/15",
            loosePr: {
              cause: "checks",
              repo: "acme/widgets",
              number: 15,
              head: "2222222222222222222222222222222222222222",
              reason: "GitHub App does not cover this repo; act on GitHub or dismiss.",
            },
          }),
        ],
      }),
    );

    const t1 = tile("fork1");
    expect(within(target("fork1")).getByRole("link", { name: "Open PR acme/widgets#14" })).toHaveAttribute("href", url);
    expect(t1).toHaveTextContent("Conflicts with base branch at 1111111");
    expect(t1).toHaveTextContent("Fork PR: act on GitHub or dismiss.");
    expect(within(t1).queryByRole("button", { name: /Rebase & resolve/ })).not.toBeInTheDocument();
    const dismissBtn = within(t1).getByRole("button", { name: "Dismiss fork1 github" });
    expect(dismissBtn).toBeVisible();

    const t2 = tile("app1");
    expect(t2).toHaveTextContent("GitHub App does not cover this repo; act on GitHub or dismiss.");
    expect(within(t2).queryByRole("button", { name: /Fix checks/ })).not.toBeInTheDocument();
    expect(within(t2).getByRole("button", { name: "Dismiss app1 github" })).toBeVisible();

    await user.click(dismissBtn);
    await tick(5100);
    expect(api.dismissCard).toHaveBeenCalledTimes(1);
    expect(api.dismissCard).toHaveBeenCalledWith(expect.objectContaining({ id: "fork1" }));
  });
});
