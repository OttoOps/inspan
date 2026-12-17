import { act, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BulkFlowArgs } from "../api/generated/BulkFlowArgs";
import type { FlowView } from "../api/generated/FlowView";
import { boardState, flowView } from "../test/fixtures";
import { stubShowModal } from "../test/dialog";
import { blocked, issue, ref } from "../test/flow";
import { mountPane, node, NOW } from "../test/tickets";
import { PlanProvider, usePlan } from "./PlanWork";

const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

function Opener() {
  const plan = usePlan();
  return (
    <button type="button" onClick={(e) => plan?.show(e.currentTarget)}>
      Plan work
    </button>
  );
}

const open = (n: number, over: Parameters<typeof node>[2] = {}) => node(n, null, { ticket: null, optIn: { on: false, inFlow: false }, ...over });

function view(over: Partial<FlowView> = {}): FlowView {
  return flowView({
    launch: "ask",
    queue: [issue(1)],
    blocked: [blocked(3, { blockers: [ref(9)] })],
    graph: {
      nodes: [open(1, { optIn: { on: true, inFlow: true } }), open(3, { optIn: { on: true, inFlow: true } }), open(5, { title: "Fix the gizmo" }), open(6, { title: "Tidy the widget" }), open(9)],
      edges: [],
      warnings: [],
    },
    ...over,
  });
}

async function mount(bulkFlow = vi.fn(async (a: BulkFlowArgs) => ({ ok: true, action: a.action, results: a.issues.map((issue) => ({ issue, ok: true, status: a.action === "launch" ? "launched" : "added", permission: false })), flow: null }))) {
  const m = await mountPane(
    <PlanProvider>
      <Opener />
    </PlanProvider>,
    boardState({ flow: true }),
    { flow: view(), api: { bulkFlow } },
  );
  await settle();
  await m.user.click(screen.getByRole("button", { name: "Plan work" }));
  await settle();
  return { ...m, bulkFlow, dlg: screen.getByRole("dialog", { name: "Plan work" }) };
}

describe("Plan work", () => {
  let unstub: () => void;
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    unstub = stubShowModal();
  });
  afterEach(() => {
    unstub();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("explains the launch policy and picks a typed reference without writing anything", async () => {
    const { user, dlg, bulkFlow } = await mount();
    const policy = within(dlg).getByRole("region", { name: "How work starts" });
    expect(policy).toHaveTextContent(/Launch is ask: .*launch card in Needs you/);
    expect(policy).toHaveTextContent(/The order you pick issues in here changes nothing\./);
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    expect(box).toHaveFocus();
    await user.type(box, "acme/widgets#5{Enter}");
    const item = dlg.querySelector<HTMLElement>('.pl-item[data-issue="acme/widgets#5"]')!;
    expect(item).toHaveAttribute("data-state", "optedOut");
    expect(within(item).getByText("Can be added to the queue.")).toBeInTheDocument();
    expect(within(dlg).getByRole("region", { name: "What each action does" })).toHaveTextContent(/Adds the flow's opt-in label to 1 issue on GitHub\./);
    expect(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" })).toBeInTheDocument();
    expect(bulkFlow).not.toHaveBeenCalled();
  });

  it("picks from the searchable list and shows what an issue in the queue waits on", async () => {
    const { user, dlg } = await mount();
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    await user.type(box, "gizmo");
    const list = within(dlg).getByRole("list", { name: "Issues in the flow" });
    const pick = within(list).getByRole("button", { name: /widgets#5/ });
    await user.click(pick);
    expect(pick).toHaveAttribute("aria-pressed", "true");
    await user.clear(box);
    await user.click(within(list).getByRole("button", { name: /widgets#3/ }));
    const waiting = dlg.querySelector<HTMLElement>('.pl-item[data-issue="acme/widgets#3"]')!;
    expect(within(waiting).getByText("Blocked by acme/widgets#9.")).toBeInTheDocument();
    expect(within(waiting).getByText("Add to the queue: no. Already in the queue.")).toBeInTheDocument();
    expect(within(dlg).getByText(/These issues are not an epic or a run/)).toBeInTheDocument();
    expect(within(dlg).getByRole("button", { name: "Launch 2 issues now" })).toBeInTheDocument();
    expect(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" })).toBeInTheDocument();
  });

  it("shows each issue's result and retries only the failed ones", async () => {
    const bulkFlow = vi.fn(async (a: BulkFlowArgs) => ({
      ok: false,
      action: a.action,
      flow: null,
      results: a.issues.map((issue) => (issue === "acme/widgets#6" && bulkFlow.mock.calls.length === 1 ? { issue, ok: false, status: "error", error: "GitHub said no", permission: false } : { issue, ok: true, status: "added", permission: false })),
    }));
    const { user, dlg } = await mount(bulkFlow);
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    await user.type(box, "acme/widgets#5 acme/widgets#6");
    await user.click(within(dlg).getByRole("button", { name: "Pick 2 typed issues" }));
    await user.click(within(dlg).getByRole("button", { name: "Add 2 issues to the queue" }));
    await settle();
    expect(bulkFlow).toHaveBeenLastCalledWith({ action: "addToFlow", issues: ["acme/widgets#5", "acme/widgets#6"] });
    const res = (k: string) => dlg.querySelector(`.pl-item[data-issue="${k}"] [data-part="result"]`);
    expect(res("acme/widgets#5")).toHaveTextContent("Added the opt-in label.");
    expect(res("acme/widgets#6")).toHaveTextContent("GitHub said no");
    expect(within(dlg).getByText(/Added 1 of 2 issues to the flow; 1 failed: acme\/widgets#6\./)).toBeInTheDocument();
    await user.click(within(dlg).getByRole("button", { name: "Retry 1 failed" }));
    await settle();
    expect(bulkFlow).toHaveBeenLastCalledWith({ action: "addToFlow", issues: ["acme/widgets#6"] });
    expect(res("acme/widgets#6")).toHaveTextContent("Added the opt-in label.");
    expect(within(dlg).queryByRole("button", { name: /Retry/ })).toBeNull();
  });

  it("launches the picked issues through the bulk action", async () => {
    const { user, dlg, bulkFlow } = await mount();
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "https://github.com/acme/widgets/issues/1{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Launch 1 issue now" }));
    await settle();
    expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: ["acme/widgets#1"] });
    expect(dlg.querySelector('[data-part="result"]')).toHaveTextContent("Launched.");
  });

  it("marks every issue unknown when no reply comes back, and offers no retry", async () => {
    const bulkFlow = vi.fn(async () => {
      throw new Error("connection lost");
    });
    const { user, dlg } = await mount(bulkFlow as never);
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Launch 1 issue now" }));
    await settle();
    expect(dlg.querySelector('[data-part="result"]')).toHaveTextContent(/may or may not have applied/);
    expect(within(dlg).getByText(/Could not tell whether the change applied: connection lost/)).toBeInTheDocument();
    expect(within(dlg).queryByRole("button", { name: /Retry/ })).toBeNull();
    expect(within(dlg).getByRole("button", { name: "Launch now" })).toHaveAttribute("aria-disabled", "true");
    expect(within(dlg).getByText(/Launch now: no\. Its last launch is not confirmed yet\./)).toBeInTheDocument();
    await user.click(within(dlg).getByRole("button", { name: "Remove acme/widgets#5 from the plan" }));
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    expect(within(dlg).getByRole("button", { name: "Launch 1 issue now" })).toBeInTheDocument();
  });

  it("keeps an unconfirmed launch held after the same issue is added to the queue", async () => {
    const bulkFlow = vi.fn(async (a: BulkFlowArgs) => {
      if (a.action === "launch") throw new Error("connection lost");
      return { ok: true, action: a.action, flow: null, results: a.issues.map((issue) => ({ issue, ok: true, status: "added", permission: false })) };
    });
    const { user, dlg } = await mount(bulkFlow as never);
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Launch 1 issue now" }));
    await settle();
    await user.click(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" }));
    await settle();
    expect(dlg.querySelector('[data-part="result"]')).toHaveTextContent("Added the opt-in label.");
    expect(within(dlg).getByRole("button", { name: "Launch now" })).toHaveAttribute("aria-disabled", "true");
    expect(bulkFlow).toHaveBeenCalledTimes(2);
  });

  it("holds adds while the flow is read again, and reports the read after a close and reopen", async () => {
    const { user, dlg, api } = await mount();
    let finish: (v: FlowView) => void = () => {};
    vi.mocked(api.flow).mockImplementation(() => new Promise((r) => (finish = r)));
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5 acme/widgets#77{Enter}");
    expect(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" })).toBeInTheDocument();
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    await settle();
    expect(within(dlg).getByRole("button", { name: "Add to the queue" })).toHaveAttribute("aria-disabled", "true");
    expect(within(dlg).getByText(/its launch policy may change/)).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await settle();
    await act(async () => finish({ ...view(), stale: true }));
    await settle();
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const again = screen.getByRole("dialog", { name: "Plan work" });
    expect(again.querySelector(".rd-msg")).toHaveTextContent("Could not read the flow from GitHub, so the planner still shows the last read.");
    expect(within(again).getByRole("button", { name: "Add to the queue" })).toHaveAttribute("aria-disabled", "true");
    expect(within(again).getByText(/Add to the queue: no\. The last flow read failed/)).toBeInTheDocument();
    vi.mocked(api.flow).mockResolvedValue(view());
    await user.click(within(within(again).getByRole("region", { name: "How work starts" })).getByRole("button", { name: "Read the flow again" }));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(within(again).getByRole("button", { name: "Add 1 issue to the queue" })).toBeInTheDocument();
  });

  it("keeps a failed launch retryable after the same issue is added to the queue", async () => {
    const bulkFlow = vi.fn(async (a: BulkFlowArgs) => ({
      ok: a.action !== "launch",
      action: a.action,
      flow: null,
      results: a.issues.map((issue) => (a.action === "launch" ? { issue, ok: false, status: "error", error: "No ticket slot is free", permission: false } : { issue, ok: true, status: "added", permission: false })),
    }));
    const { user, dlg } = await mount(bulkFlow as never);
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Launch 1 issue now" }));
    await settle();
    await user.click(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" }));
    await settle();
    await user.click(within(dlg).getByRole("button", { name: "Retry 1 failed" }));
    await settle();
    expect(bulkFlow).toHaveBeenLastCalledWith({ action: "launch", issues: ["acme/widgets#5"] });
  });

  it("keeps the picks and results when closed during a write and opened again", async () => {
    let finish: (v: unknown) => void = () => {};
    const bulkFlow = vi.fn(() => new Promise((r) => (finish = r)));
    const { user, dlg } = await mount(bulkFlow as never);
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" }));
    await user.keyboard("{Escape}");
    await settle();
    expect(screen.queryByRole("dialog", { name: "Plan work" })).toBeNull();
    await act(async () => finish({ ok: true, action: "addToFlow", flow: null, results: [{ issue: "acme/widgets#5", ok: true, status: "added", permission: false }] }));
    await settle();
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const again = screen.getByRole("dialog", { name: "Plan work" });
    expect(again.querySelector('.pl-item[data-issue="acme/widgets#5"] [data-part="result"]')).toHaveTextContent("Added the opt-in label.");
  });

  it("reports a read asked for twice once it finishes", async () => {
    const { user, dlg, api } = await mount();
    let finish: (v: FlowView) => void = () => {};
    vi.mocked(api.flow).mockImplementation(() => new Promise((r) => (finish = r)));
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#77{Enter}");
    const again = within(dlg.querySelector('.pl-item[data-issue="acme/widgets#77"]') as HTMLElement).getByRole("button", { name: "Read the flow again" });
    await user.click(again);
    await user.click(again);
    await settle();
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Reading the flow again...");
    await act(async () => finish(view()));
    await settle();
    expect(api.flow).toHaveBeenCalledTimes(2);
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Read the flow again.");
  });

  it("says when a fresh read only brought back the last read", async () => {
    const { user, dlg, api } = await mount();
    vi.mocked(api.flow).mockResolvedValue({ ...view(), stale: true });
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#77{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(api.flow).toHaveBeenLastCalledWith(undefined, true);
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Could not read the flow from GitHub, so the planner still shows the last read.");
  });

  it("says why text is not an issue reference", async () => {
    const { user, dlg } = await mount();
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "nothing like this{Enter}");
    expect(within(dlg).getByText("No issue in the flow matches. Type or paste an issue reference.")).toBeInTheDocument();
    expect(within(dlg).getByText("Pick an issue from the list, or type owner/repo#41 or paste an issue URL.")).toBeInTheDocument();
  });

  it("closes on Escape and puts focus back on Plan work", async () => {
    const { user, dlg } = await mount();
    await user.keyboard("{Escape}");
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(dlg).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Plan work" })).toHaveFocus();
  });
});
