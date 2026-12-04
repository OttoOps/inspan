import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import { boardState, card } from "../test/fixtures";
import { flowWith, minsAgo, mountPane, node, NOW, rollup, ticket, worker } from "../test/tickets";
import { Initiatives, useInitiativesSummary } from "./Initiatives";

function Summary() {
  const s = useInitiativesSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text} ${s.urgency ?? ""}`}</p>;
}

const mount = (...args: Parameters<typeof boardState>) => (opts: { flow?: FlowView } = {}) =>
  mountPane(
    <>
      <Summary />
      <Initiatives />
    </>,
    boardState(...args),
    opts,
  );

const row = (id: string) => document.querySelector<HTMLElement>(`tr[data-init="${id}"]`)!;
const cells = (id: string) => [...row(id).querySelectorAll("td")].map((td) => td.textContent);

describe("Initiatives pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("says so when no initiative is active", async () => {
    await mount()();
    expect(screen.getByText("No active initiatives")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None active");
  });

  it("rolls flow initiatives up with health, progress, keys, slots and attention", async () => {
    const tree = [
      ticket(12, { status: "running", workers: [worker("w-12", { status: "running" })] }),
      ticket(13, { status: "idle", lastProgressAt: minsAgo(50) }),
      ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger" }),
    ];
    const flow = flowWith([rollup("run-1")], [node(12, "run-1"), node(13, "run-1")]);
    await mount({ flow: true, tree })({ flow });
    expect(cells("run-1")).toEqual([
      "Initiative run-1run-1 · epic widgets#100",
      "Advancing",
      "2/5 done · 1 running · 2 ready",
      "widgets#12#13",
      "2",
      "widgets#13 idle 50m",
      "›",
    ]);
    const bar = row("run-1").querySelector(".ini-bar")!;
    expect([...bar.children].map((s) => [s.className, (s as HTMLElement).style.flexGrow])).toEqual([
      ["g-done", "2"],
      ["g-run", "1"],
      ["g-wait", "2"],
    ]);
    expect(cells("repo:acme/ledger").slice(0, 3)).toEqual(["acme/ledgerrepo", "Idle", "1 open · 1 idle"]);
    expect(screen.getByTestId("summary")).toHaveTextContent("2 2 active");
  });

  it("counts a run's skipped members apart from its waiting ones", async () => {
    const progress = { done: 10, total: 11, running: 0, blocked: 0, needsYou: 0, idle: 0, paused: 0, waiting: 0, ready: 0, skipped: 1 };
    const flow = flowWith([rollup("run-1", { progress })], [node(12, "run-1")]);
    await mount({ flow: true, tree: [ticket(12)] })({ flow });
    expect(cells("run-1")[2]).toBe("10/11 done · 1 skipped");
    const bar = row("run-1").querySelector(".ini-bar")!;
    expect([...bar.children].map((s) => [s.className, (s as HTMLElement).style.flexGrow])).toEqual([
      ["g-done", "10"],
      ["g-skip", "1"],
    ]);
  });

  it("flags a blocked initiative first and raises a blocker in the summary bar", async () => {
    const tree = [ticket(12), ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo" })];
    const cards = [card({ id: "c1", kind: "blocker", text: "Sign in again", ticket: "th-30", label: "gizmo#30" })];
    await mount({ tree, cards })();
    const ids = [...document.querySelectorAll<HTMLElement>("tbody tr[data-init]")].map((r) => r.dataset.init);
    expect(ids).toEqual(["repo:acme/gizmo", "repo:acme/widgets"]);
    expect(within(row("repo:acme/gizmo")).getByText("Blocked on you")).toBeInTheDocument();
    expect(row("repo:acme/gizmo").querySelector(".ini-c-att")).toHaveClass("a-blk");
    expect(row("repo:acme/gizmo").querySelector(".ini-c-att")).toHaveTextContent("gizmo#30 blocked");
    expect(screen.getByTestId("summary")).toHaveTextContent("2 1 needs you blocker");
  });

  it("shows a stall badge once every ticket has been silent past the threshold", async () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(300) }), ticket(13, { lastProgressAt: minsAgo(320), parentIssue: "acme/widgets#12" })];
    await mount({ tree })();
    const r = row("epic:acme/widgets#12");
    expect(within(r).getByText("Stalled 5h")).toBeInTheDocument();
    expect(r.querySelector(".ini-c-att")).toHaveTextContent("Silent 5h (widgets#12/#13) · no card");
    expect(r.querySelector(".ini-c-att")).toHaveClass("a-stall");
    expect(screen.getByTestId("summary")).toHaveTextContent("1 1 active · 1 stalled");
  });

  it.each([
    ["a waiting worker", { workers: [worker("w-12", { status: "waiting" })] }, "1 open · 1 waiting"],
    ["a waiting ticket thread", { status: "waiting" }, "1 open · 1 waiting"],
    ["a launching ticket thread", { status: "launching" }, "1 open · 1 running"],
  ])("keeps %s advancing past the stall threshold", async (_, live, progress) => {
    await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(300), ...live })] })();
    expect(cells("repo:acme/widgets").slice(1, 3)).toEqual(["Advancing", progress]);
  });

  it("puts standalone work in the footer and leaves it out of the active count", async () => {
    const tree = [ticket(5, { repo: null, issue: null, label: "chore", title: "Tidy up" })];
    await mount({ tree })();
    const foot = document.querySelector("tfoot")!;
    expect(within(foot).getByText("Standalone")).toBeInTheDocument();
    expect(within(foot).getByText("non-initiative · 1 ticket")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None active");
  });

  it("names a launch offer for the initiative as needing you", async () => {
    const tree = [ticket(12)];
    const offer = card({ id: "c9", ticket: null, label: null, text: "Launch widgets#14?", options: ["launch"], flow: { repo: "acme/widgets", number: 14, label: "widgets#14", url: "", title: "", key: "acme/widgets#14" } });
    const flow = flowWith([rollup("run-1", { health: { state: "queued", reason: "" } })], [node(12, "run-1"), node(14, "run-1", { ticket: null })]);
    await mount({ flow: true, tree, cards: [offer] })({ flow });
    expect(within(row("run-1")).getByText("Needs you")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("1 1 needs you gate");
  });

  it("notes a stale GitHub sync above the table", async () => {
    const flow = flowWith([rollup("run-1")], [node(12, "run-1")], { stale: true });
    await mount({ flow: true, tree: [ticket(12)] })({ flow });
    expect(screen.getByText("GitHub sync 5m ago")).toBeInTheDocument();
  });

  it("inspects an initiative from its button or a row click and marks the row", async () => {
    const { user, inspected } = await mount({ tree: [ticket(12), ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30" })] })();
    await user.click(screen.getByRole("button", { name: "Inspect acme/widgets" }));
    expect(inspected).toEqual([{ kind: "init", key: "repo:acme/widgets" }]);
    expect(row("repo:acme/widgets")).toHaveAttribute("data-inspected", "true");
    expect(screen.getByRole("button", { name: "Inspect acme/widgets" })).toHaveAttribute("aria-pressed", "true");
    await user.click(row("repo:acme/gizmo").querySelector(".ini-txt")!);
    expect(inspected.at(-1)).toEqual({ kind: "init", key: "repo:acme/gizmo" });
    expect(row("repo:acme/widgets")).not.toHaveAttribute("data-inspected");
  });

  it("ignores flow initiatives while the board has flow off", async () => {
    await mount({ tree: [ticket(12)] })({ flow: flowWith([rollup("run-1")], [node(12, "run-1")]) });
    expect(row("repo:acme/widgets")).toBeInTheDocument();
    expect(document.querySelector('tr[data-init="run-1"]')).toBeNull();
  });

  it("reflows by container width, hiding columns and then stacking rows", () => {
    const css = readFileSync(resolve(__dirname, "initiatives.css"), "utf8");
    const blocks = new Map([...css.matchAll(/@container pane \(([^)]+)\) \{([\s\S]*?)\n\}/g)].map((m) => [m[1], m[2] ?? ""]));
    expect(blocks.get("max-width: 960px")).toMatch(/\.ini-tab :is\(\.ini-c-open, \.ini-c-slots\) \{ display: none; \}/);
    expect(blocks.get("max-width: 640px")).toMatch(/\.ini-tab tr\[data-init\] \{[^}]*display: grid/);
    expect(blocks.get("max-width: 640px")).toMatch(/\.ini-tab tr\[data-init\] > td:is\(\.ini-c-open, \.ini-c-slots\) \{ display: none; \}/);
  });
});
