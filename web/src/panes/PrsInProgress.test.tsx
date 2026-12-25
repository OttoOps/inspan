import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, fireEvent, screen, within } from "@testing-library/react";
import { useState } from "react";
import { flushSync } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card } from "../test/fixtures";
import { flowWith, minsAgo, mountPane, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { IDLE_MS } from "./liveEdge";
import { PrsInProgress, usePrsSummary } from "./PrsInProgress";

function Summary() {
  const s = usePrsSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text} ${s.urgency ?? ""}`}</p>;
}

function Host() {
  const [shown, setShown] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setShown((v) => !v)}>
        Switch tab
      </button>
      {shown ? <PrsInProgress /> : null}
    </>
  );
}

const mount = (state: Partial<BoardState>, flow?: FlowView) =>
  mountPane(
    <>
      <Summary />
      <Host />
    </>,
    boardState(state),
    { flow },
  );

const group = (id: string) => document.querySelector<HTMLElement>(`[data-group="${id}"]`)!;
const head = (id: string) => group(id).querySelector<HTMLButtonElement>(".pr-hd")!;
const groupIds = () => [...document.querySelectorAll<HTMLElement>(".pr-list > [data-group]")].map((g) => g.dataset.group);
const rowKeys = (el: ParentNode) => [...el.querySelectorAll<HTMLElement>(".pr-row")].map((r) => r.dataset.key);
const url = (n: number) => `pr:https://github.com/acme/widgets/pull/${n}`;
const idle = async () => {
  await act(() => vi.advanceTimersByTimeAsync(0));
  await act(() => vi.advanceTimersByTimeAsync(IDLE_MS));
};

function tree() {
  return [
    ticket(12, {
      status: "running",
      progress: { step: 2, of: 3, merged: 1 },
      workers: [
        worker("w-12a", { label: "widgets#12 PR 1/3", step: { n: 1, of: 3 }, pr: pr(80, { state: "merged", verdict: "merged" }), done: true, upAt: minsAgo(90) }),
        worker("w-12b", { label: "widgets#12 PR 2/3", step: { n: 2, of: 3 }, pr: pr(81, { verdict: "ready" }), humanTitle: "Port the pane", upAt: minsAgo(5) }),
        worker("w-12c", { label: "widgets#12 PR 3/3", step: { n: 3, of: 3 }, status: "running", upAt: minsAgo(2) }),
      ],
    }),
    ticket(30, {
      issue: "acme/gizmo#30",
      label: "gizmo#30",
      repo: "acme/gizmo",
      title: "Gizmo fix",
      pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90", verdict: "checksFailing" }),
    }),
    ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", pr: pr(95, { url: "https://github.com/acme/ledger/pull/95", verdict: "draft" }) }),
  ];
}

describe("PRs in progress pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("says so when no pull request is in progress", async () => {
    await mount({ tree: [ticket(12)] });
    expect(screen.getByText("No pull requests in progress.")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None active");
  });

  it("leads Active with the only initiative with a failing PR, preserving the order of the others", async () => {
    await mount({ tree: tree() });
    expect(groupIds()).toEqual(["repo:acme/gizmo", "repo:acme/widgets", "repo:acme/ledger"]);
    expect(head("repo:acme/gizmo").querySelector(".pr-hd-r")).toHaveTextContent(/^1 PR$/);
    expect(head("repo:acme/gizmo")).toHaveAccessibleName(/^acme\/gizmo, 1 PR · ci failing$/);
    expect(head("repo:acme/widgets").querySelector(".pr-hd-r")).toHaveTextContent(/^1 PR · 1 worker$/);
    expect(head("repo:acme/widgets")).toHaveAccessibleName(/^acme\/widgets, 1 PR · 1 worker · 1 ready · 1 building$/);
    expect(rowKeys(group("repo:acme/widgets"))).toEqual([url(81), "w:w-12c"]);
    const ready = group("repo:acme/widgets").querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!;
    expect(within(ready).getByRole("link", { name: "Open PR #81" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    expect(within(ready).getByText("Port the pane")).toBeInTheDocument();
    expect(within(ready).getByText("Ready", { selector: ".pr-stage" })).toBeInTheDocument();
    expect(ready.querySelector(".pr-p")).toHaveTextContent("widgets#12 · Step 2/3");
    expect(ready).toHaveAccessibleDescription("Ticket 12");
    expect(ready.querySelector(".pr-p")).toHaveAttribute("title", "acme/widgets#12 · Ticket 12");
    expect(within(ready).getByText("5m")).toBeInTheDocument();
    const wip = group("repo:acme/widgets").querySelector<HTMLElement>('[data-key="w:w-12c"]')!;
    expect(within(wip).getByText("WIP 3/3")).toBeInTheDocument();
    expect(within(wip).getByText("Building", { selector: ".pr-stage" })).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 failing blocker$/);
  });

  it("folds only identical building work and reveals the first change in context", async () => {
    const crew = [1, 2, 3].map((i) => worker(`worker-${i}`, { status: "running", step: { n: 1, of: 2 }, humanTitle: "Port the pane" }));
    const [first, ...others] = crew;
    const team = (extra = {}) => [ticket(12, { workers: [worker("worker-1", { ...first, ...extra }), ...others] })];
    const { emit } = await mount({ tree: team() });
    const button = () => head("repo:acme/widgets");
    expect(button()).toHaveAttribute("aria-expanded", "false");
    expect(button()).toHaveTextContent("widgets#12");
    expect(button()).toHaveTextContent("Port the pane");
    expect(button()).toHaveTextContent("3 workers");
    expect(button()).toHaveTextContent("building");
    expect(button()).toHaveAccessibleName(/, 3 workers · 3 building, collapsed:/);
    expect(button()).not.toHaveTextContent("0 PRs");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^0$/);
    await emit(boardState({ rev: 2, tree: team({ step: { n: 2, of: 2 } }) }));
    expect(button()).toHaveAttribute("aria-expanded", "true");
    await emit(boardState({ rev: 3, tree: team({ humanTitle: "Other work" }) }));
    expect(button()).toHaveAttribute("aria-expanded", "true");
    await emit(boardState({ rev: 4, tree: team({ pr: pr(81, { verdict: "checksFailing" }) }) }));
    expect(button()).toHaveAttribute("aria-expanded", "true");
    expect(button()).toHaveTextContent("1 PR · 2 workers");
    expect(screen.getByRole("link", { name: "Open PR #81" })).toBeVisible();
  });

  it("keeps each worker addressable beneath its shared ticket and step", async () => {
    const workers = [1, 2, 3].map((i) => worker(`worker-${i}`, { status: "running", label: `Part ${i}`, step: { n: 1, of: 2 } }));
    const { user, inspected } = await mount({ tree: [ticket(12, { workers })] });
    await user.click(head("repo:acme/widgets"));
    const second = screen.getByRole("button", { name: /Inspect WIP 1\/2: Part 2, Ticket 12/ });
    expect(second).toHaveTextContent("Part 2");
    await user.click(second);
    expect(inspected).toEqual([{ kind: "ticket", key: "th-12", worker: "worker-2", pr: null }]);
  });

  it("says an unopened PR's step once", async () => {
    await mount({ tree: tree() });
    const wip = group("repo:acme/widgets").querySelector<HTMLElement>('[data-key="w:w-12c"]')!;
    expect(wip.querySelector(".pr-b")).toHaveTextContent("WIP 3/3");
    expect(wip.querySelector(".pr-p")).toHaveTextContent(/^widgets#12$/);
  });

  it("filters Active, Merged and All with live counts", async () => {
    const { user } = await mount({ tree: tree() });
    const active = screen.getByRole("button", { name: "Active, 3 pull requests · 1 worker" });
    expect(active).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Merged, 1 pull request" }));
    expect(screen.getByRole("button", { name: "Merged, 1 pull request" })).toHaveAttribute("aria-pressed", "true");
    expect(rowKeys(document.querySelector(".pr-list")!)).toEqual([url(80)]);
    expect(within(document.querySelector(".pr-list")!).getByText("Merged", { selector: ".pr-stage" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "All, 4 pull requests · 1 worker" }));
    expect(groupIds()).toEqual(["repo:acme/widgets", "repo:acme/gizmo", "repo:acme/ledger"]);
    expect(rowKeys(document.querySelector(".pr-list")!).sort()).toEqual([url(80), url(81), "pr:https://github.com/acme/gizmo/pull/90", "pr:https://github.com/acme/ledger/pull/95", "w:w-12c"].sort());
  });

  it("gives no number to a filter that shows the same pull requests as the one picked", async () => {
    const { user } = await mount({ tree: [ticket(12, { pr: pr(81) }), ticket(13, { pr: pr(82) })] });
    const n = (name: RegExp) => screen.getByRole("button", { name }).querySelector(".pr-seg-n");
    expect(n(/^All,/)).toBeNull();
    await user.click(screen.getByRole("button", { name: /^All,/ }));
    expect(n(/^Active,/)).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Merged,/ }));
    expect([n(/^Active,/)!.textContent, n(/^All,/)!.textContent]).toEqual(["2", "2"]);
  });

  it("says when a filter is empty", async () => {
    const { user } = await mount({ tree: [ticket(12, { pr: pr(81) })] });
    await user.click(screen.getByRole("button", { name: "Merged, 0 pull requests" }));
    expect(screen.getByText("No merged pull requests on open tickets.")).toBeInTheDocument();
  });

  it("marks a pull request with a merge card as a merge gate and raises it in the summary", async () => {
    const gate = card({ ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" });
    await mount({ tree: tree(), cards: [gate] });
    expect(groupIds()[0]).toBe("repo:acme/widgets");
    expect(rowKeys(document.querySelector(".pr-list")!).slice(0, 2)).toEqual(["pr:https://github.com/acme/gizmo/pull/90", url(81)]);
    expect(document.querySelector(".pr-row[data-priority]")).toHaveTextContent("CI failing");
    const gated = document.querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!;
    expect(within(gated).getByText("Ready", { selector: ".pr-stage" })).toBeInTheDocument();
    expect(within(gated).getByRole("button", { name: /View the decision for PR #81 in Needs you$/ })).toHaveTextContent(/^Merge\?$/);
    expect(within(gated).queryByText("Merge gate")).toBeNull();
    expect(gated).not.toHaveTextContent("d4db97c");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 failing · 1 needs you blocker$/);
  });

  it("names another repository's pull request with its owner and repository beside the ticket", async () => {
    const away = pr(807, { url: "https://github.com/acme/storefront/pull/807", verdict: "ready" });
    const gate = card({ ticket: "th-48", label: "catalog#48", text: "Merge https://github.com/acme/storefront/pull/807 at d4db97c?" });
    const { user } = await mount({ tree: [ticket(48, { issue: "acme/catalog#48", label: "catalog#48", repo: "acme/catalog", pr: away })], cards: [gate] });
    const r = document.querySelector<HTMLElement>('[data-key="pr:https://github.com/acme/storefront/pull/807"]')!;
    expect(r.querySelector(".pr-b")).toHaveTextContent("PR acme/storefront#807");
    expect(r.querySelector(".pr-p")).toHaveTextContent("catalog#48");
    expect(within(r).getByRole("button", { name: /View the decision for PR acme\/storefront#807 in Needs you$/ })).toBeInTheDocument();
    await user.click(head("repo:acme/catalog"));
    expect(head("repo:acme/catalog")).toHaveAttribute("aria-label", expect.stringContaining("PR acme/storefront#807 (catalog#48)"));
  });

  it("qualifies a pull request in the ticket's project when the ticket's issue lives in another repository", async () => {
    const here = pr(807, { url: "https://github.com/acme/storefront/pull/807", verdict: "ready" });
    await mount({ tree: [ticket(48, { issue: "acme/catalog#48", label: "catalog#48", repo: "acme/storefront", pr: here })] });
    const r = document.querySelector<HTMLElement>('[data-key="pr:https://github.com/acme/storefront/pull/807"]')!;
    expect(r.querySelector(".pr-b")).toHaveTextContent("PR acme/storefront#807");
  });

  it("links each pull request to the merge card that targets it, not one that only mentions it", async () => {
    const other = pr(82, { url: "https://github.com/acme/widgets/pull/82", verdict: "ready" });
    const gate = card({
      ticket: null,
      text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c? It needs https://github.com/acme/widgets/pull/82 first.",
      prUrl: "https://github.com/acme/widgets/pull/81",
    });
    await mount({ tree: [ticket(12, { pr: pr(81, { verdict: "ready" }), workers: [] }), ticket(13, { pr: other })], cards: [gate] });
    expect(within(document.querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!).getByRole("button", { name: /View the decision/ })).toBeInTheDocument();
    expect(within(document.querySelector<HTMLElement>(`[data-key="${url(82)}"]`)!).queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it("links only the pull request a merge ask's action line names, when the card has no target URL", async () => {
    const other = pr(82, { url: "https://github.com/acme/widgets/pull/82", verdict: "ready" });
    const gate = card({
      ticket: null,
      text: "Merge #81 only after https://github.com/acme/widgets/pull/82 lands.\n**ACTION NEEDED:** merge #81 at head d4db97c: reply \"merge\", or review it first, here: https://github.com/acme/widgets/pull/81",
    });
    await mount({ tree: [ticket(12, { pr: pr(81, { verdict: "ready" }), workers: [] }), ticket(13, { pr: other })], cards: [gate] });
    expect(within(document.querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!).getByRole("button", { name: /View the decision/ })).toBeInTheDocument();
    expect(within(document.querySelector<HTMLElement>(`[data-key="${url(82)}"]`)!).queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it("links no other pull request when a merge ask names its target only by number", async () => {
    const gate = card({ ticket: null, text: "Please merge #81 after https://github.com/acme/widgets/pull/82 lands." });
    await mount({ tree: [ticket(12, { pr: pr(81, { verdict: "ready" }), workers: [] }), ticket(13, { pr: pr(82, { url: "https://github.com/acme/widgets/pull/82", verdict: "ready" }) })], cards: [gate] });
    expect(within(document.querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!).getByRole("button", { name: /View the decision/ })).toBeInTheDocument();
    expect(within(document.querySelector<HTMLElement>(`[data-key="${url(82)}"]`)!).queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it.each([
    ["Merge #81?", []],
    ["Merge PR #81 in acme/widgets.", ["PR #81"]],
    ["Merge PR #81 in github.com/acme/gizmo.", ["PR acme/gizmo#81"]],
    ["Merge PR #81 (https://github.com/acme/gizmo/pull/81)?", ["PR acme/gizmo#81"]],
    ["Merge PR #81 (https://github.com/acme/gizmo/pull/82)?", []],
    ["Merge PR #81 (https://github.com/acme/gizmo/pull/81), here: https://github.com/acme/widgets/pull/81", []],
    ["Merge https://github.com/acme/widgets/pull/81 or https://github.com/acme/gizmo/pull/81?", []],
    ["Merge acme/widgets#81 or acme/gizmo#81?", []],
    ["Reply `merge acme/gizmo#81` or merge PR acme/widgets#81.", ["PR #81"]],
    ["Merge **acme/widgets#81** after PR acme/gizmo#81 lands?", ["PR #81"]],
    ["Merge `acme/widgets#81` after PR acme/gizmo#81 lands?", ["PR #81"]],
    ["Merge acme/widgets#81 after section 1".padStart(400) + "...", ["PR #81"]],
    ["For [[issue:acme/gizmo#81]], PR acme/widgets#81 is ready to merge.", ["PR #81"]],
    ['Reply "merge acme/gizmo#81" or merge PR acme/widgets#81.', ["PR #81"]],
    ["Merge [[pr:acme/widgets PR #81]]?", ["PR #81"]],
    ["Merge acme/widgets#81 after https://github.com/acme/gizmo/pull/81 and https://github.com/acme/ledger/pull/82 land, here: https://github.com/acme/widgets/issues/12", ["PR #81"]],
    ["Merge acme/widgets#81".padStart(400, " ") + "...", []],
    ["Merge #81 after https://github.com/acme/gizmo/pull/81 lands.", []],
    ["Merge [[pr:gizmo#81]]?", ["PR acme/gizmo#81"]],
    ["[[pr:gizmo#81]] is ready to merge.", ["PR acme/gizmo#81"]],
    ["Merge github.com/acme/widgets#81?", ["PR #81"]],
    ["Merge PR Acme/Gizmo#81?", ["PR acme/gizmo#81"]],
    ["Merge [[pr:acme/widgets#81]]?", ["PR #81"]],
    ["Merge acme/ledger#81?", []],
    ["PR acme/ledger#81 is ready to merge.", []],
    ["Merge PR forge.example/acme/widgets#81?", []],
  ] as const)("matches only the repository targeted by %s", async (text, targets) => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const t = ticket(12, { workers: [worker("w", { pr: pr(81), otherPrs: [other] })] });
    await mount({ tree: [t], cards: [card({ ticket: "th-12", text, textCut: text.endsWith("...") })] });
    const buttons = screen.queryAllByRole("button", { name: /View the decision/ });
    expect(buttons).toHaveLength(targets.length);
    targets.forEach((target, i) => expect(buttons[i]).toHaveAccessibleName(expect.stringContaining(`View the decision for ${target} in Needs you`)));
    expect(screen.getByTestId("summary")).toHaveTextContent(targets.length ? /^2 1 needs you gate$/ : /^2$/);
  });

  it("keeps dots inside the repository name before a sentence-ending period", async () => {
    const dotted = pr(81, { url: "https://github.com/acme/widgets.js/pull/81" });
    const gate = card({ ticket: "th-12", text: "Merge PR #81 in acme/widgets.js." });
    await mount({ tree: [ticket(12, { pr: dotted })], cards: [gate] });
    expect(screen.getByRole("button", { name: /View the decision/ }).closest(".pr-row")).toHaveAttribute("data-key", `pr:${dotted.url}`);
  });

  it("uses the URL beside a merge number even when only another repository has that number on the ticket", async () => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const cards = [card({ ticket: "th-12", text: `Merge PR #81 (${other.url})?`, prUrl: other.url })];
    const { emit } = await mount({ tree: [ticket(12, { pr: pr(81) })], cards });
    expect(screen.queryByRole("button", { name: /View the decision/ })).toBeNull();
    await emit(boardState({ rev: 2, tree: [ticket(12, { pr: pr(81), otherPrs: [other] })], cards }));
    expect(screen.getByRole("button", { name: /View the decision/ }).closest(".pr-row")).toHaveAttribute("data-key", `pr:${other.url}`);
  });

  it("keeps a prerequisite URL inferred by the server from redirecting the decision", async () => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(12, { pr: pr(81), otherPrs: [other] })];
    const gate = card({ ticket: "th-12", text: `Merge PR acme/widgets#81 after ${other.url} lands.`, prUrl: other.url });
    await mount({ tree, cards: [gate] });
    expect(screen.getByRole("button", { name: /View the decision/ })).toHaveAccessibleName(/View the decision for PR #81 in Needs you$/);
  });

  it("reads the target from the full line when the server cut the card short of its link", async () => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(12, { pr: pr(81), otherPrs: [other] })];
    const line = `Checks are green, so merge it, here: ${other.url}`;
    const gate = card({ ticket: "th-12", text: "Checks are green, so merge it, here:...", textCut: true, prUrl: other.url });
    const { emit } = await mount({ tree, cards: [gate] });
    expect(screen.queryByRole("button", { name: /View the decision/ })).toBeNull();
    await emit(boardState({ rev: 2, tree, cards: [{ ...gate, glanceText: `${line}\n\nDetail.` }] }));
    expect(screen.getByRole("button", { name: /View the decision/ }).closest(".pr-row")).toHaveAttribute("data-key", `pr:${other.url}`);
    await emit(boardState({ rev: 3, tree, cards: [{ ...gate, glanceText: `Detail.\n${line.slice(0, 50)}...`, glanceCut: true }] }));
    expect(screen.queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it.each([
    ["nothing of its line", "..."],
    ["only the words of its link", "Checks are green, so merge the release..."],
  ])("reads the target from the asked line when the cut kept %s", async (_, text) => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(12, { pr: pr(81), otherPrs: [other] })];
    const gate = card({
      ticket: "th-12",
      text,
      textCut: true,
      glanceText: `Merge PR acme/widgets#81 landed earlier.\n**ACTION NEEDED:** merge [the release PR](${other.url})`,
    });
    await mount({ tree, cards: [gate] });
    expect(screen.getByRole("button", { name: /View the decision/ }).closest(".pr-row")).toHaveAttribute("data-key", `pr:${other.url}`);
  });

  it.each([
    ["before the asked line", "Merge PR acme/widgets#81 landed earlier.\n\nChecks..."],
    ["at the start of the asked line", "Merge PR acme/widgets#81 landed earlier.\n**ACTION NEEDED:**..."],
  ])("takes no target from another line when the longer message is cut %s", async (_, glanceText) => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(12, { pr: pr(81), otherPrs: [other] })];
    const gate = card({ ticket: "th-12", text: "Checks are green, so merge the release...", textCut: true, glanceText, glanceCut: true, prUrl: other.url });
    await mount({ tree, cards: [gate] });
    expect(screen.queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it.each([
    ["ends before the cut", "\n\nChecks..."],
    ["runs into the cut", " once the freeze ends, and..."],
  ])("reads the target from an unmarked message's first line when that line %s", async (_, rest) => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(12, { pr: pr(81), otherPrs: [other] })];
    const glanceText = `**Checks** are green, so merge it, here: [the release PR](${other.url})${rest}`;
    const gate = card({ ticket: "th-12", text: "**Checks** are green, so merge it, here: the release...", textCut: true, glanceText, glanceCut: true, prUrl: other.url });
    await mount({ tree, cards: [gate] });
    expect(screen.getByRole("button", { name: /View the decision/ }).closest(".pr-row")).toHaveAttribute("data-key", `pr:${other.url}`);
  });

  it("takes no target from a merge that landed when the cut took the link of the request after it", async () => {
    const text = "Merge PR acme/widgets#81 landed earlier. Please approve the release PR...";
    await mount({ tree: [ticket(12, { pr: pr(81) })], cards: [card({ ticket: "th-12", text, textCut: true })] });
    expect(screen.queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it("requires the complete target when a card preview ends at the number sign", async () => {
    const other = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(12, { pr: pr(81), otherPrs: [other] })];
    const prefix = `After ${other.url} lands, merge acme/widgets#`.padStart(400);
    const gate = card({ ticket: "th-12", text: prefix + "...", textCut: true, prUrl: other.url });
    const { emit } = await mount({ tree, cards: [gate] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2$/);
    await emit(boardState({ rev: 2, tree, cards: [{ ...gate, glanceText: prefix + "81?" }] }));
    expect(screen.getByRole("button", { name: /View the decision/ })).toHaveAccessibleName(/View the decision for PR #81 in Needs you$/);
  });

  it("counts a URL-free MR gate and leaves a dotted group ambiguous when it also names a host", async () => {
    const nested = pr(81, { url: "https://gitlab.com/team.name/sub/widgets/-/merge_requests/81" });
    const hosted = pr(81, { url: "https://team.name/sub/widgets/-/merge_requests/81" });
    const cards = [card({ ticket: "th-12", text: "Merge MR team.name/sub/widgets!81?" })];
    const { emit } = await mount({ tree: [ticket(12, { pr: nested })], cards });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1 1 needs you gate$/);
    await emit(boardState({ rev: 2, tree: [ticket(12, { pr: nested, otherPrs: [hosted] })], cards }));
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2$/);
  });

  it("rejects a different repository even when the ticket shows only one PR", async () => {
    await mount({ tree: [ticket(12, { pr: pr(81) })], cards: [card({ ticket: "th-12", text: "Merge acme/gizmo#81?" })] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1$/);
  });

  it("counts a PR shared with an earlier ticket before deciding a number is unique", async () => {
    const shared = pr(81, { url: "https://github.com/acme/gizmo/pull/81" });
    const tree = [ticket(11, { pr: shared }), ticket(12, { pr: pr(81), otherPrs: [shared] })];
    await mount({ tree, cards: [card({ ticket: "th-12", text: "Merge #81?" })] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2$/);
  });

  it.each([
    ["Merge PR acme/widgets#81?", "https://gitlab.example/acme/widgets/-/merge_requests/81"],
    ["Merge forge.example/acme/widgets#81?", "https://github.com/forge.example/acme/widgets/pull/81"],
  ])("keeps %s off a different forge or change type", async (text, url) => {
    await mount({ tree: [ticket(12, { pr: pr(81, { url }) })], cards: [card({ ticket: "th-12", text })] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1$/);
  });

  it("counts a repeated PR once and scopes a bare number to the card's ticket", async () => {
    const t = ticket(12, { pr: pr(81), workers: [worker("w", { pr: pr(81) })] });
    const other = ticket(13, { pr: pr(81, { url: "https://github.com/acme/gizmo/pull/81" }) });
    await mount({ tree: [t, other], cards: [card({ ticket: "th-12", text: "Merge #81?" })] });
    expect(screen.getByRole("button", { name: /View the decision/ })).toHaveAccessibleName(/View the decision for PR #81 in Needs you$/);
  });

  it("leaves a ticketless gate unresolved when the same repository and number appear on two hosts", async () => {
    const mirror = pr(81, { url: "https://forge.example/acme/widgets/pull/81" });
    const tree = [ticket(12, { pr: pr(81) }), ticket(13, { pr: mirror })];
    const gate = (text: string) => card({ ticket: null, text });
    const { emit } = await mount({ tree, cards: [gate("Merge #81?")] });
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2$/);
    await emit(boardState({ rev: 2, tree, cards: [gate("Merge acme/widgets#81?")] }));
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2$/);
    await emit(boardState({ rev: 3, tree, cards: [gate("Merge forge.example/acme/widgets#81?")] }));
    expect(screen.getByRole("button", { name: /View the decision/ }).closest(".pr-row")).toHaveAttribute("data-key", `pr:${mirror.url}`);
  });

  it("counts only the merged pull requests in the summary while Merged is picked", async () => {
    const gate = card({ ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" });
    const { user } = await mount({ tree: tree(), cards: [gate] });
    await user.click(screen.getByRole("button", { name: /^Merged,/ }));
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1 Merged$/);
  });

  it("says CI passed only when the board saw the checks pass", async () => {
    const [seen, unseen] = [pr(81, { verdict: "ready", readiness: { checks: "passing" } }), pr(82, { verdict: "ready" })];
    await mount({ tree: [ticket(12, { pr: seen }), ticket(13, { pr: unseen })] });
    const stage = (n: number) => document.querySelector(`[data-key="${url(n)}"] .pr-stage`);
    expect(stage(81)).toHaveTextContent("CI passed");
    expect(stage(82)).toHaveTextContent("Ready");
  });

  it("keeps a www. host apart from its bare GitLab host", async () => {
    const lab = pr(81, { url: "https://gitlab.example/acme/widgets/-/merge_requests/81", verdict: "ready" });
    await mount({ tree: [ticket(12, { pr: lab })], cards: [card({ ticket: "th-12", text: "Merge https://www.gitlab.example/acme/widgets/-/merge_requests/81 at d4db97c?" })] });
    expect(within(group("repo:acme/widgets")).getByText("Ready", { selector: ".pr-stage" })).toBeInTheDocument();
  });

  it("treats www.github.com and github.com as one forge", async () => {
    const gate = card({ ticket: "th-12", text: "Merge https://www.github.com/acme/widgets/pull/81 at d4db97c?" });
    await mount({ tree: tree(), cards: [gate] });
    const gateRow = screen.getByRole("button", { name: /View the decision for PR #81 in Needs you$/ }).closest(".pr-row");
    expect(gateRow).toHaveAttribute("data-key", url(81));
    expect(gateRow).toHaveAttribute("data-priority", "repo:acme/widgets");
    expect(gateRow).toHaveTextContent("acme/widgets");
  });

  it("folds quiet groups in Active, names their members, and remembers a fold per filter", async () => {
    const { user } = await mount({ tree: tree() });
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "false");
    expect(head("repo:acme/ledger")).toHaveAccessibleName(/PR #95 \(ledger#40\)/);
    expect(head("repo:acme/ledger").querySelector(".pr-summary")).toHaveTextContent(/PR #95.*ledger#40.*Ticket 40/);
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
    await user.click(head("repo:acme/ledger"));
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("status")).toHaveTextContent("acme/ledger expanded.");
    await user.click(head("repo:acme/widgets"));
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-label", "acme/widgets, 1 PR · 1 worker · 1 ready · 1 building, collapsed: PR #81 (widgets#12), WIP (widgets#12)");
    await user.click(screen.getByRole("button", { name: /^All,/ }));
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "true");
    await user.click(screen.getByRole("button", { name: /^Active,/ }));
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "false");
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
  });

  it("lists merged pull requests only under Merged, newest first, with no footer under Active", async () => {
    const merged = Array.from({ length: 7 }, (_, i) =>
      worker(`w-m${i}`, { done: true, pr: pr(60 + i, { state: "merged", verdict: "merged" }), upAt: minsAgo(10 + i) }),
    );
    const { user } = await mount({ tree: [ticket(12, { workers: [...merged, worker("w-open", { pr: pr(81) })] })] });
    expect(screen.queryByText("Recently merged")).toBeNull();
    expect(rowKeys(document.querySelector(".pr-pane")!)).toEqual([url(81)]);
    await user.click(screen.getByRole("button", { name: "Merged, 7 pull requests" }));
    expect(rowKeys(document.querySelector(".pr-list")!)).toEqual([60, 61, 62, 63, 64, 65, 66].map(url));
  });

  it("groups under flow initiatives when the board has flow on", async () => {
    const flow = flowWith([rollup("run-1", { name: "Pane port" })], [node(12, "run-1")]);
    await mount({ flow: true, tree: tree() }, flow);
    expect(groupIds()).toContain("run-1");
    expect(within(group("run-1")).getByText("Pane port")).toBeInTheDocument();
    expect(within(group("run-1")).getByText("run-1 · epic widgets#100")).toBeInTheDocument();
  });

  it("inspects a pull request's ticket and worker from its title", async () => {
    const { user, inspected } = await mount({ tree: tree() });
    await user.click(screen.getByRole("button", { name: "Inspect PR #81: Port the pane" }));
    expect(inspected).toEqual([{ kind: "ticket", key: "th-12", worker: "w-12b", pr: "https://github.com/acme/widgets/pull/81" }]);
    expect(group("repo:acme/widgets").querySelector(`[data-key="${url(81)}"]`)).toHaveAttribute("data-inspected", "true");
    expect(group("repo:acme/widgets").querySelector('[data-key="w:w-12c"]')).not.toHaveAttribute("data-inspected");
  });

  it("opens a row menu with Inspect and Open PR", async () => {
    const { user, inspected } = await mount({ tree: tree() });
    const r = group("repo:acme/widgets").querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!;
    fireEvent.contextMenu(r.querySelector(".pr-p")!);
    const menu = screen.getByRole("menu", { name: "Actions for PR #81" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Inspect", "Unfold the story", "Open PR #81"]);
    expect(within(menu).getByRole("menuitem", { name: "Open PR #81" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    await user.click(within(menu).getByRole("menuitem", { name: "Inspect PR #81: Port the pane" }));
    expect(inspected).toEqual([{ kind: "ticket", key: "th-12", worker: "w-12b", pr: "https://github.com/acme/widgets/pull/81" }]);
    const t = r.querySelector<HTMLElement>(".pr-t")!;
    t.focus();
    fireEvent.keyDown(t, { key: "ContextMenu" });
    expect(screen.getByRole("menu", { name: "Actions for PR #81" })).toBeInTheDocument();
  });

  it("keeps the filter and folds when the pane unmounts for another phone tab", async () => {
    const { user } = await mount({ tree: tree() });
    await user.click(head("repo:acme/widgets"));
    await user.click(screen.getByRole("button", { name: /^Merged,/ }));
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1 Merged$/);
    expect(screen.getByRole("button", { name: /^Merged,/ }).querySelector(".pr-seg-n")).toBeNull();
    expect(screen.getByRole("button", { name: /^Active,/ }).querySelector(".pr-seg-n")).toHaveTextContent(/^3$/);
    expect(screen.getByRole("button", { name: /^All,/ }).querySelector(".pr-seg-n")).toHaveTextContent(/^4$/);
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    expect(document.querySelector(".pr-pane")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Switch tab" }));
    expect(screen.getByRole("button", { name: /^Merged,/ })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: /^Active,/ }));
    expect(head("repo:acme/widgets")).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 failing blocker$/);
  });

  it("keeps a group open while focus holds it, then folds it once focus leaves", async () => {
    const quiet = (prs: ReturnType<typeof pr>[]) => [ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", workers: prs.map((p, i) => worker(`w-${i}`, { pr: p })) })];
    const gate = card({ ticket: "th-40", text: "Merge https://github.com/acme/widgets/pull/95 at d4db97c?" });
    const { emit } = await mount({ tree: quiet([pr(95, { verdict: "ready" })]), cards: [gate] });
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    const title = screen.getByRole("button", { name: /^Inspect PR acme\/widgets#95/ });
    act(() => title.focus());
    await emit(boardState({ rev: 2, tree: quiet([pr(95, { verdict: "ready" })]), cards: [] }));
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    expect(title).toHaveFocus();
    act(() => title.blur());
    await idle();
    expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "false");
  });

  it("moves focus to the group header when the focused row leaves", async () => {
    const both = [worker("w-0", { pr: pr(95), upAt: minsAgo(5) }), worker("w-1", { pr: pr(96), upAt: minsAgo(10) })];
    const tree = (workers: ReturnType<typeof worker>[]) => [ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", workers })];
    const { emit } = await mount({ tree: tree(both) });
    act(() => screen.getByRole("button", { name: /^Inspect PR acme\/widgets#95/ }).focus());
    await emit(boardState({ rev: 2, tree: tree(both.slice(1)) }));
    expect(rowKeys(group("repo:acme/ledger"))).toEqual([url(96)]);
    expect(head("repo:acme/ledger")).toHaveFocus();
  });

  describe("live hold", () => {
    const list = () => screen.getByRole("list", { name: "Pull requests" });
    const ledger = (...prs: ReturnType<typeof pr>[]) => [
      ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", workers: prs.map((p, i) => worker(`w-${p.number}`, { pr: p, upAt: minsAgo(10 - i) })) }),
    ];
    const lines = () => [...group("repo:acme/ledger").querySelectorAll<HTMLElement>("[data-key]")].map((el) => (el.dataset.gone === undefined ? el.dataset.key : el.textContent));
    const newButton = () => screen.queryByRole("button", { name: /new in PRs in progress$/ });

    it("keeps group and row order while the pointer is over the list, updates rows in place, and holds a new pull request", async () => {
      const { emit } = await mount({ tree: ledger(pr(96), pr(95)) });
      expect(rowKeys(group("repo:acme/ledger"))).toEqual([url(95), url(96)]);
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(96, { verdict: "failing" }), pr(95), pr(97)) }));
      expect(rowKeys(group("repo:acme/ledger"))).toEqual([url(95), url(96)]);
      expect(group("repo:acme/ledger").querySelector(`[data-key="${url(96)}"]`)).toHaveAttribute("data-kind", "blocked");
      expect(newButton()).toHaveAccessibleName("Show 1 new in PRs in progress");
      fireEvent.pointerLeave(list());
      await idle();
      expect(rowKeys(group("repo:acme/ledger"))).toEqual([url(96), url(97), url(95)]);
      expect(newButton()).toBeNull();
    });

    it("keeps group order while held", async () => {
      const gizmo = ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90" }) });
      const tree = [...ledger(pr(95), pr(96)), gizmo];
      const { emit } = await mount({ tree });
      expect(groupIds()).toEqual(["repo:acme/gizmo", "repo:acme/ledger"]);
      const blocker = card({ kind: "blocker", label: "ledger#40", ticket: "th-40", text: "CI is red" });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree, cards: [blocker] }));
      expect(groupIds()).toEqual(["repo:acme/gizmo", "repo:acme/ledger"]);
      fireEvent.pointerLeave(list());
      await idle();
      expect(groupIds()).toEqual(["repo:acme/ledger", "repo:acme/gizmo"]);
    });

    it("shows held pull requests from N new and focuses the first", async () => {
      const { emit } = await mount({ tree: ledger(pr(95)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(95), pr(97)) }));
      expect(rowKeys(list())).toEqual([url(95)]);
      fireEvent.click(newButton()!);
      const row = list().querySelector<HTMLElement>(`[data-key="${url(97)}"]`);
      expect(row).not.toBeNull();
      expect(document.activeElement).toBe(row);
      expect(newButton()).toBeNull();
    });

    it("keeps the hold under the pointer when the focused row leaves, and moves focus to its group header", async () => {
      const { emit } = await mount({ tree: ledger(pr(96), pr(95)) });
      act(() => screen.getByRole("button", { name: /^Inspect PR acme\/widgets#95/ }).focus());
      fireEvent.pointerEnter(list());
      const focus = vi.spyOn(head("repo:acme/ledger"), "focus");
      await emit(boardState({ rev: 2, tree: ledger(pr(96), pr(97)) }));
      expect(rowKeys(list())).toEqual([url(96)]);
      expect(head("repo:acme/ledger")).toHaveFocus();
      expect(focus).toHaveBeenCalledWith({ preventScroll: true });
      expect(newButton()).toHaveAccessibleName("Show 1 new in PRs in progress");
    });

    it("keeps a group open while held even when a saved fold matches again", async () => {
      const { user, emit } = await mount({ tree: ledger(pr(96), pr(95)) });
      await user.click(head("repo:acme/ledger"));
      expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "false");
      act(() => head("repo:acme/ledger").blur());
      fireEvent.pointerLeave(list());
      await idle();
      await emit(boardState({ rev: 2, tree: ledger(pr(96, { verdict: "failing" }), pr(95)) }));
      expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
      act(() => screen.getByRole("button", { name: /^Inspect PR acme\/widgets#95/ }).focus());
      await emit(boardState({ rev: 3, tree: ledger(pr(96), pr(95)) }));
      expect(head("repo:acme/ledger")).toHaveAttribute("aria-expanded", "true");
    });

    it("lands on the first urgent arrival in display order, preserving removed rows while held", async () => {
      const gizmo = ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", pr: pr(90, { verdict: "checksFailing" }) });
      const third = ticket(41, { issue: "acme/ledger#41", label: "ledger#41", repo: "acme/ledger", pr: pr(97, { verdict: "failing" }) });
      const { emit } = await mount({ tree: ledger(pr(95), pr(96)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [...ledger(pr(95), pr(96)), third, gizmo] }));
      fireEvent.click(newButton()!);
      const first = document.querySelector(".pr-row[data-priority]")!;
      expect(first).toHaveFocus();
      expect(screen.getByText("2 more PRs by project")).toBeVisible();
      await emit(boardState({ rev: 3, tree: ledger(pr(95)) }));
      expect(list().querySelectorAll(".pr-gone")).toHaveLength(3);
      expect(screen.getByText("2 more PRs by project")).toBeVisible();
      expect(list().querySelector(".pr-gone")).toHaveAttribute("data-key", first.getAttribute("data-key"));
    });

    it("opens a folded group to show the first held pull request", async () => {
      const gizmo = ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90" }) });
      const { emit } = await mount({ tree: ledger(pr(96), pr(95)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [...ledger(pr(96), pr(95)), gizmo] }));
      fireEvent.click(newButton()!);
      expect(head("repo:acme/gizmo")).toHaveAttribute("aria-expanded", "true");
      expect(document.activeElement).toBe(group("repo:acme/gizmo").querySelector(".pr-row"));
    });

    it("focuses the first held pull request in display order", async () => {
      const gizmo = ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", upAt: minsAgo(60), pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90" }) });
      const { emit } = await mount({ tree: ledger(pr(95), pr(96)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: [...ledger(pr(95), pr(96), pr(97)), gizmo] }));
      fireEvent.click(newButton()!);
      expect(groupIds()).toEqual(["repo:acme/gizmo", "repo:acme/ledger"]);
      expect(document.activeElement).toBe(group("repo:acme/gizmo").querySelector(".pr-row"));
    });

    it("keeps stand-in lines until the hold ends", async () => {
      const { emit } = await mount({ tree: ledger(pr(95), pr(96), pr(97)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(96), pr(97)) }));
      await act(() => vi.advanceTimersByTimeAsync(1000));
      await emit(boardState({ rev: 3, tree: ledger(pr(97)) }));
      await act(() => vi.advanceTimersByTimeAsync(10000));
      expect(lines()).toEqual([url(97), expect.stringMatching(/#96 left PRs in progress$/), expect.stringMatching(/#95 left PRs in progress$/)]);
      fireEvent.pointerLeave(list());
      await idle();
      expect(lines()).toEqual([url(97)]);
    });

    it("keeps the stand-in lines while held when every pull request it showed has left", async () => {
      const { emit } = await mount({ tree: ledger(pr(95), pr(96)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(97)) }));
      await act(() => vi.advanceTimersByTimeAsync(5000));
      expect(lines()).toEqual([expect.stringMatching(/#96 left PRs in progress$/), expect.stringMatching(/#95 left PRs in progress$/)]);
      expect(newButton()).toHaveAccessibleName("Show 1 new in PRs in progress");
    });

    it("holds a pull request that comes back while held behind Show N new", async () => {
      const { emit } = await mount({ tree: ledger(pr(95), pr(96), pr(97)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(95), pr(96, { state: "closed", verdict: "closed" }), pr(97)) }));
      await emit(boardState({ rev: 3, tree: ledger(pr(95), pr(96), pr(97)) }));
      expect(lines()).toEqual([url(97), expect.stringMatching(/#96 closed$/), url(95)]);
      expect(newButton()).toHaveAccessibleName("Show 1 new in PRs in progress");
    });

    it("matches a held pull request by its identity when its URL spelling changes", async () => {
      const { emit } = await mount({ tree: ledger(pr(95), pr(96)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(95), pr(96, { url: "https://GitHub.com/acme/widgets/pull/96/" })) }));
      expect(lines()).toEqual(["pr:https://GitHub.com/acme/widgets/pull/96/", url(95)]);
      expect(newButton()).toBeNull();
    });

    it("keeps focus in a held row whose URL spelling changes", async () => {
      const { emit } = await mount({ tree: ledger(pr(95), pr(96)) });
      const title = screen.getByRole("button", { name: /^Inspect PR acme\/widgets#96/ });
      act(() => title.focus());
      await emit(boardState({ rev: 2, tree: ledger(pr(95), pr(96, { url: "https://GitHub.com/acme/widgets/pull/96/" })) }));
      expect(title).toHaveFocus();
    });

    it("keeps a stand-in line for a pull request that leaves or merges while held", async () => {
      const { emit } = await mount({ tree: ledger(pr(95), pr(96), pr(97)) });
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, tree: ledger(pr(95, { state: "merged", verdict: "merged" }), pr(97)) }));
      expect(lines()).toEqual([url(97), expect.stringMatching(/#96 left PRs in progress$/), expect.stringMatching(/#95 merged$/)]);
    });
  });

  it("lets focus move to another row when a live update lands mid-move", async () => {
    const tree = [ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger", workers: [worker("w-0", { pr: pr(95, { verdict: "ready" }) }), worker("w-1", { pr: pr(96) })] })];
    const cards = [card({ ticket: "th-40", text: "Merge https://github.com/acme/widgets/pull/95 at d4db97c?" })];
    const { push } = await mount({ tree, cards });
    const from = screen.getByRole("button", { name: /^Inspect PR acme\/widgets#95/ });
    const to = screen.getByRole("button", { name: /^Inspect PR acme\/widgets#96/ });
    act(() => from.focus());
    const landed: Element[] = [];
    const onIn = (e: FocusEvent) => landed.push(e.target as Element);
    const onOut = () => flushSync(() => push(boardState({ rev: 2, tree, cards })));
    document.addEventListener("focusin", onIn, true);
    window.addEventListener("focusout", onOut, { once: true });
    act(() => to.focus());
    document.removeEventListener("focusin", onIn, true);
    expect(landed).toEqual([to]);
    expect(to).toHaveFocus();
  });

  it("matches a merge card to the pull request on the same forge only", async () => {
    const lab = pr(81, { url: "https://gitlab.example/acme/widgets/-/merge_requests/81", verdict: "ready" });
    const hub = pr(81, { verdict: "ready" });
    const t = ticket(12, { workers: [worker("w-lab", { pr: lab }), worker("w-hub", { pr: hub })] });
    await mount({ tree: [t], cards: [card({ ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" })] });
    const rows = group("repo:acme/widgets");
    expect(within(rows.querySelector<HTMLElement>(`[data-key="${url(81)}"]`)!).getByRole("button", { name: /View the decision/ })).toBeInTheDocument();
    const other = rows.querySelector<HTMLElement>('[data-key="pr:https://gitlab.example/acme/widgets/-/merge_requests/81"]')!;
    expect(within(other).getByText("Ready", { selector: ".pr-stage" })).toBeInTheDocument();
    expect(within(other).queryByRole("button", { name: /View the decision/ })).toBeNull();
  });

  it("tells apart the states that share a glyph, and names a failure", async () => {
    const states = ["draft", "checksPending", "behind", "failing"];
    await mount({ tree: states.map((verdict, i) => ticket(20 + i, { status: "running", pr: { ...pr(90 + i), verdict } })) });
    const said = states.map((_, i) => document.querySelector(`[data-key="${url(90 + i)}"] .pr-stage`)?.textContent ?? null);
    expect(said).toEqual(["Draft", "CI running", "Behind", "Failing"]);
  });

  it("unfolds a pull request into its story and places it on the journey", async () => {
    const { user } = await mount({ tree: [ticket(12, { status: "running", pr: pr(81) })] });
    const r = document.querySelector<HTMLElement>(`.pr-row[data-key="${url(81)}"]`)!;
    const story = r.querySelector<HTMLElement>(".story")!;
    expect(r.querySelector(".jr")).toHaveTextContent(/stage, \d of 4/);
    expect(story).toHaveAttribute("inert");
    await user.click(within(r).getByRole("button", { name: /^Unfold PR #81/, hidden: true }));
    expect(story).not.toHaveAttribute("inert");
    fireEvent.keyDown(r, { key: "ArrowLeft" });
    expect(story).toHaveAttribute("inert");
  });

  it("reflows rows by container width", () => {
    const css = readFileSync(resolve(__dirname, "prs.css"), "utf8");
    const blocks = new Map([...css.matchAll(/@container pane \(([^)]+)\) \{([\s\S]*?)\n\}/g)].map((m) => [m[1], m[2] ?? ""]));
    expect(css).toMatch(/\.pr-t \{[^}]*white-space: nowrap/);
    expect(css).toMatch(/\.pr-list \{[^}]*overflow: auto/);
    expect(blocks.get("max-width: 260px")).toMatch(/\.pr-seg \{ flex-direction: column; \}/);
    expect(css).toMatch(/\.pr-list > \* \{ flex: none; \}/);
    expect(blocks.get("max-width: 420px")).toMatch(/\.pr-seg-btn \{[^}]*flex: 1 1 0/);
    expect(blocks.get("max-width: 260px")).toMatch(/\.jr \{ display: none; \}/);
  });
  describe("pull requests from threads inspan did not launch", () => {
    const loose = (n: number, overrides: Record<string, unknown> = {}) =>
      ({
        ...pr(n, { verdict: "conflict", readiness: { mergeStateStatus: "DIRTY" } }),
        thread: "solo",
        threadLink: "https://t3/solo",
        threadTitle: "Solo session",
        issue: "https://github.com/acme/widgets/issues/604",
        issueRef: "acme/widgets#604",
        issueTitle: "Board misses the PR",
        at: minsAgo(3),
        ...overrides,
      }) as unknown as JsonValue;

    it("resolves a short repository token to a unique standalone PR", async () => {
      await mount({ tree: [], loosePrs: [loose(605)], cards: [card({ ticket: null, text: "Merge [[pr:widgets#605]]?" })] });
      expect(screen.getByRole("button", { name: /View the decision/ })).toBeInTheDocument();
    });

    it("keeps a ticketless number-only gate off a standalone PR", async () => {
      await mount({ tree: [], loosePrs: [loose(605)], cards: [card({ ticket: null, text: "Merge #605?" })] });
      expect(screen.queryByRole("button", { name: /View the decision/ })).toBeNull();
      expect(screen.getByTestId("summary")).toHaveTextContent(/^1 1 in conflict blocker$/);
    });

    it("counts a loose PR joined to the ticket when checking a bare number", async () => {
      const t = ticket(604, { pr: pr(605, { url: "https://github.com/acme/gizmo/pull/605" }) });
      await mount({ tree: [t], loosePrs: [loose(605)], cards: [card({ ticket: "th-604", text: "Merge #605?" })] });
      expect(screen.getByTestId("summary")).toHaveTextContent(/^2 1 in conflict blocker$/);
    });

    it("shows one under Standalone with its conflict and no inspector", async () => {
      await mount({ tree: [], loosePrs: [loose(605)] });
      expect(groupIds()).toEqual(["ad_hoc"]);
      expect(head("ad_hoc")).toHaveTextContent("Standalone");
      const row = group("ad_hoc").querySelector<HTMLElement>(`[data-key="${url(605)}"]`)!;
      expect(within(row).getByRole("link", { name: "Open PR #605" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/605");
      expect(within(row).getByText("Board misses the PR")).toBeInTheDocument();
      expect(within(row).getByText("Conflict", { selector: ".pr-stage" })).toBeInTheDocument();
      expect(within(row).getByText("widgets#604")).toBeInTheDocument();
      expect(within(row).queryByRole("button", { name: /Inspect|inspector/, hidden: true })).toBeNull();
      expect(row).not.toHaveAttribute("data-thread");
      expect(screen.getByTestId("summary")).toHaveTextContent(/^1 1 in conflict blocker$/);
    });

    it("shows a standalone pull request with no issue or thread by its own title", async () => {
      const standalone = loose(638, { source: "standalone", thread: null, threadLink: null, threadTitle: null, issue: null, issueRef: null, issueTitle: null, title: "ci: split the gate by event", verdict: "checksFailing" });
      await mount({ tree: [ticket(604)], loosePrs: [standalone] });
      const row = group("ad_hoc").querySelector<HTMLElement>(`[data-key="${url(638)}"]`)!;
      expect(head("ad_hoc")).toHaveTextContent("Standalone");
      expect(within(row).getByRole("link", { name: "Open PR acme/widgets#638" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/638");
      expect(within(row).getByText("ci: split the gate by event")).toBeInTheDocument();
      expect(within(row).getByText("CI failing", { selector: ".pr-stage" })).toBeInTheDocument();
      expect(row).not.toHaveAttribute("data-thread");
    });

    it("keeps a standalone pull request out of a pending ticket that shares its label", async () => {
      const pending = ticket(77, { thread: null, label: "#638", issue: "acme/ledger#77", repo: "acme/ledger" });
      const standalone = loose(638, { source: "standalone", thread: null, threadLink: null, threadTitle: null, issue: null, issueRef: null, issueTitle: null, title: "ci: split the gate by event" });
      await mount({ tree: [pending, ticket(604)], loosePrs: [standalone] });
      const row = document.querySelector<HTMLElement>(`[data-key="${url(638)}"]`)!;
      expect(row.closest("[data-group]")).toHaveAttribute("data-group", "ad_hoc");
    });

    it("uses the board's ticket after a rename even when another ticket has the new address", async () => {
      await mount({
        tree: [ticket(604), ticket(610, { issue: "acme/old#1" })],
        loosePrs: [loose(605, { ticketThread: "th-610" }), loose(606, { ticketThread: null })],
      });
      expect(document.querySelector(`[data-key="${url(605)}"]`)).toHaveAttribute("data-thread", "th-610");
      expect(document.querySelector(`[data-key="${url(606)}"]`)).not.toHaveAttribute("data-thread");
    });

    it("joins the ticket that works the same issue", async () => {
      await mount({ tree: [ticket(604)], loosePrs: [loose(605, { verdict: "checksFailing" })] });
      const row = document.querySelector<HTMLElement>(`[data-key="${url(605)}"]`)!;
      expect(row.closest("[data-group]")).toHaveAttribute("data-group", "repo:acme/widgets");
      expect(row).toHaveAttribute("data-thread", "th-604");
      expect(within(row).getByText("CI failing", { selector: ".pr-stage" })).toBeInTheDocument();
    });

    it("joins a ticket with no issue that owns the row", async () => {
      await mount({ tree: [ticket(604, { issue: null })], loosePrs: [loose(605, { thread: "th-604" })] });
      const row = document.querySelector<HTMLElement>(`[data-key="${url(605)}"]`)!;
      expect(row).toHaveAttribute("data-thread", "th-604");
    });

    it("shows a pull request a worker already shows only once", async () => {
      await mount({ tree: [ticket(12, { pr: pr(605, { verdict: "ready" }) })], loosePrs: [loose(605)] });
      expect(rowKeys(document.querySelector(".pr-list")!)).toEqual([url(605)]);
      expect(groupIds()).toEqual(["repo:acme/widgets"]);
    });

    it("treats a repository spelled in another case as the same pull request", async () => {
      const shown = pr(605, { url: "https://github.com/Acme/Widgets/pull/605", verdict: "ready" });
      await mount({ tree: [ticket(12, { pr: shown })], loosePrs: [loose(605)] });
      expect(rowKeys(document.querySelector(".pr-list")!)).toEqual(["pr:https://github.com/Acme/Widgets/pull/605"]);
    });

    it("treats www and a trailing slash as the same pull request", async () => {
      await mount({ tree: [ticket(12, { pr: pr(605, { verdict: "ready" }) })], loosePrs: [loose(605, { url: "https://www.github.com/acme/widgets/pull/605/" })] });
      expect(rowKeys(document.querySelector(".pr-list")!)).toEqual([url(605)]);
    });

    it("distinguishes sibling pull requests of one ticket by part, keeps the ticket ref on both rows, and omits 0 on Merged", async () => {
      const multi = ticket(101, {
        title: "Split the sync engine's write path",
        workers: [
          worker("w-1", { label: "widgets#101 PR 1/2", upAt: minsAgo(3), pr: pr(150, { verdict: "open" }) }),
          worker("w-2", { label: "widgets#101 PR 2/2", upAt: minsAgo(5), pr: pr(153, { verdict: "draft" }) }),
        ],
      });
      await mount({ tree: [multi] });
      const r1 = document.querySelector<HTMLElement>(`[data-key="${url(150)}"]`)!;
      const r2 = document.querySelector<HTMLElement>(`[data-key="${url(153)}"]`)!;
      expect(r1.querySelector(".pr-part")).toHaveTextContent("PR 1/2");
      expect(r1.querySelector(".pr-p")).toHaveTextContent("widgets#101");
      expect(r1.querySelector(".pr-p")).not.toHaveAttribute("data-said");
      expect(r1).not.toHaveAttribute("data-sibling");
      expect(r2).toHaveAttribute("data-sibling");
      expect(r2.querySelector(".pr-part")).toHaveTextContent("PR 2/2");
      expect(r2.querySelector(".pr-p")).toHaveTextContent("widgets#101");
      expect(r2.querySelector(".pr-p")).not.toHaveAttribute("data-said");
      const mergedBtn = screen.getByRole("button", { name: "Merged, 0 pull requests" });
      expect(mergedBtn).toHaveTextContent(/^Merged$/);
    });

    it("says the shared part and the number once each when two pull requests of one ticket share a step", async () => {
      const step = { n: 1, of: 2 };
      const split = ticket(101, {
        title: "Split the write path",
        progress: { of: 2 },
        workers: [worker("w-1", { step, upAt: minsAgo(9), pr: pr(150, { verdict: "open" }), otherPrs: [pr(151, { verdict: "open" })] }), worker("w-2", { step: { n: 2, of: 2 }, upAt: minsAgo(5), pr: pr(153, { verdict: "open" }) })],
      });
      await mount({ tree: [split] });
      const parts = [150, 151, 153].map((n) => document.querySelector(`[data-key="${url(n)}"] .pr-part`)?.textContent?.replace("\u2514", "").trim());
      expect(parts).toEqual(["Step 1/2", "Step 1/2", "Step 2/2"]);
      const second = document.querySelector<HTMLElement>(`[data-key="${url(151)}"]`)!;
      expect(second.querySelector(".pr-b")).toHaveTextContent("#151");
      expect(second.querySelector(".pr-p")).toHaveTextContent(/^widgets#101$/);
    });

    it("never joins two standalone pull requests that share a number and a title", async () => {
      const alone = { source: "standalone", thread: null, threadLink: null, threadTitle: null, issue: null, issueRef: null, issueTitle: null, title: "Bump dependencies", verdict: "draft", readiness: undefined };
      await mount({ tree: [], loosePrs: [loose(9, alone), loose(9, { ...alone, url: "https://github.com/acme/gizmo/pull/9" })] });
      expect(document.querySelectorAll(".pr-row")).toHaveLength(2);
      expect(document.querySelector(".pr-row[data-sibling], .pr-row .pr-part")).toBeNull();
    });

    it("keeps one ticket's pull requests next to each other among the ones that need you", async () => {
      const split = ticket(101, {
        title: "Split the write path",
        workers: [
          worker("w-1", { label: "widgets#101 PR 1/2", upAt: minsAgo(9), pr: pr(150, { verdict: "ready" }) }),
          worker("w-2", { label: "widgets#101 PR 2/2", upAt: minsAgo(5), pr: pr(153, { verdict: "checksFailing" }) }),
        ],
      });
      const other = ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", title: "Gizmo fix", pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90", verdict: "checksFailing" }) });
      await mount({ tree: [split, other], cards: [card({ kind: "gate", ticket: "th-101", text: "Merge [[pr:widgets#150]]?" })] });
      const keys = [...document.querySelectorAll<HTMLElement>(".pr-row[data-priority]")].map((r) => r.dataset.key);
      expect(keys).toEqual([url(150), url(153), "pr:https://github.com/acme/gizmo/pull/90"]);
    });

    it("brings a ticket's other pull requests along when one of them moves to the top, but not its workers without one", async () => {
      const split = ticket(101, {
        title: "Split the write path",
        workers: [
          worker("w-1", { label: "widgets#101 PR 1/3", upAt: minsAgo(9), pr: pr(150, { verdict: "checksFailing" }) }),
          worker("w-2", { label: "widgets#101 PR 2/3", upAt: minsAgo(5), pr: pr(153, { verdict: "draft" }) }),
          worker("w-3", { label: "widgets#101 PR 3/3", status: "running", upAt: minsAgo(2) }),
        ],
      });
      const calm = ticket(102, { title: "Batch conflicts", workers: [worker("w-4", { upAt: minsAgo(1), pr: pr(151, { verdict: "open" }) })] });
      const gizmo = ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo", title: "Gizmo fix", pr: pr(90, { url: "https://github.com/acme/gizmo/pull/90", verdict: "checksFailing" }) });
      await mount({ tree: [split, calm, gizmo] });
      expect([...document.querySelectorAll<HTMLElement>(".pr-row[data-priority]")].map((r) => r.dataset.key)).toEqual([url(150), url(153), "pr:https://github.com/acme/gizmo/pull/90"]);
      expect(document.querySelector(".pr-rest")).toHaveTextContent("By project · 1 PR · 1 worker");
      expect(document.querySelectorAll(`[data-key="${url(153)}"]`)).toHaveLength(1);
    });

    it("keeps the pull requests of one ticket together across states and says its step once", async () => {
      const split = ticket(101, {
        title: "Split the write path",
        progress: { of: 2 },
        workers: [
          worker("w-1", { step: { n: 1, of: 2 }, upAt: minsAgo(9), pr: pr(150, { verdict: "ready" }) }),
          worker("w-2", { step: { n: 2, of: 2 }, upAt: minsAgo(5), pr: pr(153, { verdict: "draft" }) }),
        ],
      });
      const other = ticket(102, { title: "Batch conflicts", workers: [worker("w-3", { upAt: minsAgo(1), pr: pr(151, { verdict: "open" }) })] });
      await mount({ tree: [split, other] });
      expect([...document.querySelectorAll<HTMLElement>(".pr-row")].map((r) => r.dataset.key)).toEqual([url(150), url(153), url(151)]);
      const second = document.querySelector<HTMLElement>(`[data-key="${url(153)}"]`)!;
      expect(second.querySelector(".pr-part")).toHaveTextContent("Step 2/2");
      expect(second.querySelector(".pr-p")).toHaveTextContent(/^widgets#101$/);
    });
  });
});
