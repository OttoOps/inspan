import { act, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BulkFlowArgs } from "../api/generated/BulkFlowArgs";
import type { FlowView } from "../api/generated/FlowView";
import { boardState, flowView } from "../test/fixtures";
import { stubShowModal } from "../test/dialog";
import { blocked, issue, ref } from "../test/flow";
import { mountPane, node, NOW } from "../test/tickets";
import type { RunPreview, RunStartReply } from "../api/board";
import { ApiError } from "../api/errors";
import type { RunEntry } from "../api/generated/RunEntry";
import { RunProvider } from "../graph/RunDialog";
import { run } from "../test/flow";
import { FlowRuns } from "./FlowRuns";
import { PlanProvider, usePlan } from "./PlanWork";

const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

function Opener() {
  const plan = usePlan();
  return (
    <button type="button" data-drafted={plan?.drafted ? "" : undefined} onClick={(e) => plan?.show(e.currentTarget)}>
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
      nodes: [open(1, { node: "I_one", optIn: { on: true, inFlow: true } }), open(3, { optIn: { on: true, inFlow: true } }), open(5, { title: "Fix the gizmo", node: "I_five", createdAt: "2026-10-05T12:00:00Z" }), open(6, { title: "Tidy the widget" }), open(9)],
      edges: [],
      warnings: [],
    },
    ...over,
  });
}

const issueRefs = (a: BulkFlowArgs) => a.issues.map((i) => (typeof i === "string" ? i : i.issue));

async function mount(bulkFlow = vi.fn(async (a: BulkFlowArgs) => ({ ok: true, action: a.action, results: issueRefs(a).map((issue) => ({ issue, ok: true, status: a.action === "launch" ? "launched" : "added", permission: false })), flow: null }))) {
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

  it("explains the launch policy behind the rules disclosure and picks a typed reference without writing anything", async () => {
    const { user, dlg, bulkFlow } = await mount();
    expect(within(dlg).queryByRole("region", { name: "How work starts" })).toBeNull();
    const rulesBtn = within(dlg).getByRole("button", { name: /Ask to launch.*Rules/ });
    expect(rulesBtn).toHaveAttribute("aria-expanded", "false");
    await user.click(rulesBtn);
    expect(rulesBtn).toHaveAttribute("aria-expanded", "true");
    const policy = within(dlg).getByRole("region", { name: "How work starts" });
    expect(policy).toHaveTextContent(/Launch is ask: .*launch card in Needs you/);
    expect(policy).toHaveTextContent(/The order you pick issues in here changes nothing\./);
    await user.click(rulesBtn);
    expect(within(dlg).queryByRole("region", { name: "How work starts" })).toBeNull();
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    await user.click(box);
    expect(box).toHaveFocus();
    await user.type(box, "acme/widgets#5{Enter}");
    const item = dlg.querySelector<HTMLElement>('.pl-item[data-issue="acme/widgets#5"]')!;
    expect(item).toHaveAttribute("data-state", "optedOut");
    expect(item).toHaveTextContent("opened 2026-10-05");
    expect(item.querySelector(".mf-g")).toHaveClass("s-idle");
    expect(item).toHaveTextContent("Joins #1");
    expect(within(item).getByText("Can be added to the queue.")).toBeInTheDocument();
    expect(within(dlg).getByRole("region", { name: "What each action does" })).toHaveTextContent(/Adds opt-in label \(joins at #1\) · asks in Needs you/);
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
    const held = waiting.querySelector<HTMLElement>('[data-part="state"]')!;
    expect(held).toHaveTextContent("In the queue, but held: blocked by widgets#9.");
    expect(held).not.toHaveClass("sr");
    expect(within(held).getByRole("link", { name: /widgets#9/ })).toHaveAttribute("href", expect.stringMatching(/acme\/widgets\/issues\/9$/));
    expect(waiting.querySelector('[data-part="order"]')).toHaveTextContent("opened 2026-12-01");
    expect(within(waiting).getByText("Add to the queue: no. Already in the queue.")).toBeInTheDocument();
    expect(within(dlg).getByText(/These issues are not an epic or a run/)).toBeInTheDocument();
    expect(within(dlg).getByRole("button", { name: "Launch 2 issues now" })).toBeInTheDocument();
    expect(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" })).toBeInTheDocument();
  });

  it("renders clickable open PR links with draft state and author for held issues", async () => {
    const withPr = view({
      blocked: [
        blocked(3, {
          openPrs: [{ repo: "acme/widgets", number: 64, url: "https://github.com/acme/widgets/pull/64", draft: true, author: "forker", title: "WIP" }],
        }),
      ],
    });
    const { user } = await mountPane(
      <PlanProvider>
        <Opener />
      </PlanProvider>,
      boardState({ flow: true }),
      { flow: withPr },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const dlg = screen.getByRole("dialog", { name: "Plan work" });
    const list = within(dlg).getByRole("list", { name: "Issues in the flow" });
    await user.click(within(list).getByRole("button", { name: /widgets#3/ }));
    const item = dlg.querySelector<HTMLElement>('.pl-item[data-issue="acme/widgets#3"]')!;
    const stateLine = item.querySelector<HTMLElement>('[data-part="state"]')!;
    expect(stateLine).toHaveTextContent("In the queue, but held: open PR #64 (draft by @forker).");
    expect(within(stateLine).getByRole("link", { name: "PR #64" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/64");
  });

  it("says when an unqueued issue has more blockers than GitHub lists", async () => {
    const nodes = [open(6, { title: "Tidy the widget", blockedBy: ["acme/widgets#9"], moreBlockers: true }), open(9)];
    const { user } = await mountPane(
      <PlanProvider>
        <Opener />
      </PlanProvider>,
      boardState({ flow: true }),
      { flow: view({ queue: [], blocked: [], graph: { nodes, edges: [], warnings: [] } }) },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const dlg = screen.getByRole("dialog", { name: "Plan work" });
    await user.click(within(dlg).getByRole("button", { name: /widgets#6/ }));
    expect(dlg.querySelector('.pl-item [data-part="blockers"]')).toHaveTextContent("Blocked by acme/widgets#9 and more.");
  });

  it("tells a screen reader what each button does or why it is off", async () => {
    const { user, dlg } = await mount();
    const button = (name: string) => within(dlg).getByRole("button", { name });
    expect(button("Add to the queue")).toHaveAccessibleDescription("Pick an unqueued issue to add");
    await user.click(within(dlg).getByRole("button", { name: /widgets#3/ }));
    expect(button("Launch 1 issue now")).toHaveAccessibleDescription(/^Skips ahead of #1 .*acme\/widgets#3 is on hold and launches anyway\.$/);
    expect(button("Add to the queue")).toHaveAccessibleDescription("Already in the queue");
    expect(button("Ask to launch, Rules")).toBeInTheDocument();
  });

  it("keeps running tickets from crowding out issues you can act on", async () => {
    const nodes = [
      ...Array.from({ length: 45 }, (_, n) => node(100 + n, null, { ticket: { thread: `th-${n}`, link: null, status: "running" }, optIn: { on: false, inFlow: false, locked: "A ticket is running for this issue" } })),
      ...Array.from({ length: 42 }, (_, n) => open(200 + n)),
    ];
    const { user } = await mountPane(
      <PlanProvider>
        <Opener />
      </PlanProvider>,
      boardState({ flow: true }),
      { flow: view({ blocked: [], graph: { nodes, edges: [], warnings: [] } }) },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const dlg = screen.getByRole("dialog", { name: "Plan work" });
    const list = within(dlg).getByRole("list", { name: "Issues in the flow" });
    expect(within(list).getAllByRole("button")).toHaveLength(40);
    expect(list).toHaveTextContent(/Ready in the queue 1.*Not queued 42/);
    expect(within(dlg).getByText("Showing 40 of 43. Type more to narrow the list.")).toBeInTheDocument();
    expect(within(dlg).getByRole("button", { name: /^Already on the board 45/ })).toHaveAttribute("aria-expanded", "false");
  });

  it("forgets the result of an issue dropped while its request was on the way", async () => {
    let reply = (_: unknown) => {};
    const bulkFlow = vi.fn((_: BulkFlowArgs) => new Promise((done) => (reply = done)));
    const { user, dlg } = await mount(bulkFlow as never);
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    await user.type(box, "acme/widgets#5 acme/widgets#6{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Add 2 issues to the queue" }));
    await user.click(within(dlg).getByRole("button", { name: "Remove acme/widgets#5 from the plan" }));
    reply({ ok: false, action: "addToFlow", flow: null, results: [{ issue: "acme/widgets#5", ok: true, status: "added", permission: false }, { issue: "acme/widgets#6", ok: false, status: "error", error: "no", permission: false }] });
    await settle();
    expect(dlg.querySelector('.pl-item[data-issue="acme/widgets#5"]')).toBeNull();
    await user.click(within(dlg).getByRole("button", { name: "Close" }));
    expect(screen.getByRole("button", { name: "Plan work" })).toHaveAttribute("data-drafted");
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await user.type(within(screen.getByRole("dialog", { name: "Plan work" })).getByRole("searchbox"), "acme/widgets#5{Enter}");
    expect(screen.getByRole("dialog", { name: "Plan work" }).querySelector('.pl-item[data-issue="acme/widgets#5"] [data-part="result"]')).toBeNull();
  });

  it("gives an issue picked again none of the reply to its first request", async () => {
    let fail = (_: Error) => {};
    const bulkFlow = vi.fn((_: BulkFlowArgs) => new Promise((_done, no) => (fail = no)));
    const { user, dlg } = await mount(bulkFlow as never);
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    await user.type(box, "acme/widgets#5 acme/widgets#6{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Add 2 issues to the queue" }));
    await user.click(within(dlg).getByRole("button", { name: "Remove acme/widgets#5 from the plan" }));
    await user.type(box, "acme/widgets#5{Enter}");
    fail(new Error("connection lost"));
    await settle();
    const result = (k: string) => dlg.querySelector(`.pl-item[data-issue="${k}"] [data-part="result"]`);
    expect(result("acme/widgets#6")).toHaveTextContent("No reply came back");
    expect(dlg.querySelector('.pl-item[data-issue="acme/widgets#5"]')).not.toBeNull();
    expect(result("acme/widgets#5")).toBeNull();
  });

  it("marks a pick waiting on a label or a pull request as waiting, not broken", async () => {
    const { user } = await mountPane(
      <PlanProvider>
        <Opener />
      </PlanProvider>,
      boardState({ flow: true }),
      { flow: view({ blocked: [blocked(3, { blockedLabel: true })] }) },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const dlg = screen.getByRole("dialog", { name: "Plan work" });
    await user.type(within(dlg).getByRole("searchbox"), "acme/widgets#3{Enter}");
    const row = dlg.querySelector<HTMLElement>('.pl-item[data-issue="acme/widgets#3"]')!;
    expect(row.querySelector(".mf-w")).toHaveTextContent("Waiting");
    expect(row.querySelector(".mf-w")).toHaveClass("s-wait");
  });

  it("shows each issue's result and retries only the failed ones", async () => {
    const bulkFlow = vi.fn(async (a: BulkFlowArgs) => ({
      ok: false,
      action: a.action,
      flow: null,
      results: issueRefs(a).map((issue) => (issue === "acme/widgets#6" && bulkFlow.mock.calls.length === 1 ? { issue, ok: false, status: "error", error: "GitHub said no", permission: false } : { issue, ok: true, status: "added", permission: false })),
    }));
    const { user, dlg } = await mount(bulkFlow);
    const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
    await user.type(box, "acme/widgets#5 acme/widgets#6");
    await user.click(within(dlg).getByRole("button", { name: "Pick 2 typed issues" }));
    await user.click(within(dlg).getByRole("button", { name: "Add 2 issues to the queue" }));
    await settle();
    expect(bulkFlow).toHaveBeenLastCalledWith({ action: "addToFlow", issues: [{ issue: "acme/widgets#5", node: "I_five" }, "acme/widgets#6"] });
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

  it.each(["addToFlow", "launch"] as const)("requires a new pick when %s returns a replacement after a refusal", async (action) => {
    const flow = view();
    flow.graph!.nodes.find((n) => n.number === 5)!.node = "I_new";
    const bulkFlow = vi.fn(async () => ({ ok: false, action, results: [{ issue: "acme/widgets#5", ok: false, status: "error", permission: false, error: "Another issue" }], flow }));
    const { user, dlg } = await mount(bulkFlow as never);
    const pick = () => user.type(within(dlg).getByRole("searchbox"), "acme/widgets#5{Enter}");
    const submit = () => user.click(within(dlg).getByRole("button", { name: action === "launch" ? "Launch 1 issue now" : "Add 1 issue to the queue" }));
    await pick();
    await submit();
    await settle();
    expect(bulkFlow).toHaveBeenCalledWith({ action, issues: [{ issue: "acme/widgets#5", node: "I_five" }] });
    expect(within(dlg).queryByRole("button", { name: /Retry/ })).toBeNull();
    expect(dlg).toHaveTextContent("Remove it and pick it again");
    expect(within(dlg).getByRole("button", { name: "Launch now" })).toHaveAttribute("aria-disabled", "true");
    expect(within(dlg).getByRole("button", { name: "Add to the queue" })).toHaveAttribute("aria-disabled", "true");
    await user.click(within(dlg).getByRole("button", { name: "Remove acme/widgets#5 from the plan" }));
    await pick();
    await submit();
    expect(bulkFlow).toHaveBeenLastCalledWith({ action, issues: [{ issue: "acme/widgets#5", node: "I_new" }] });
  });

  it("launches the picked issues through the bulk action", async () => {
    const { user, dlg, bulkFlow } = await mount();
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "https://github.com/acme/widgets/issues/1{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Launch 1 issue now" }));
    await settle();
    expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#1", node: "I_one" }] });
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
      return { ok: true, action: a.action, flow: null, results: issueRefs(a).map((issue) => ({ issue, ok: true, status: "added", permission: false })) };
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
    await user.click(within(within(again).getByRole("alert")).getByRole("button", { name: "Read the flow again" }));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(within(again).getByRole("button", { name: "Add 1 issue to the queue" })).toBeInTheDocument();
  });

  it("keeps a failed launch retryable after the same issue is added to the queue", async () => {
    const bulkFlow = vi.fn(async (a: BulkFlowArgs) => ({
      ok: a.action !== "launch",
      action: a.action,
      flow: null,
      results: issueRefs(a).map((issue) => (a.action === "launch" ? { issue, ok: false, status: "error", error: "No ticket slot is free", permission: false } : { issue, ok: true, status: "added", permission: false })),
    }));
    const { user, dlg } = await mount(bulkFlow as never);
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Launch 1 issue now" }));
    await settle();
    await user.click(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" }));
    await settle();
    await user.click(within(dlg).getByRole("button", { name: "Retry 1 failed" }));
    await settle();
    expect(bulkFlow).toHaveBeenLastCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#5", node: "I_five" }] });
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

  it("counts picks as a draft until each one is applied, closed or open", async () => {
    let finish: (v: unknown) => void = () => {};
    const bulkFlow = vi.fn(() => new Promise((r) => (finish = r)));
    const { user, dlg } = await mount(bulkFlow as never);
    const opener = () => screen.getByRole("button", { name: "Plan work" });
    expect(opener()).not.toHaveAttribute("data-drafted");
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#5{Enter}");
    await user.keyboard("{Escape}");
    await settle();
    expect(screen.queryByRole("dialog", { name: "Plan work" })).toBeNull();
    expect(opener()).toHaveAttribute("data-drafted");
    await user.click(opener());
    await settle();
    await user.click(within(screen.getByRole("dialog", { name: "Plan work" })).getByRole("button", { name: "Add 1 issue to the queue" }));
    expect(opener()).toHaveAttribute("data-drafted");
    await act(async () => finish({ ok: true, action: "addToFlow", flow: null, results: [{ issue: "acme/widgets#5", ok: true, status: "added", permission: false }] }));
    await settle();
    expect(opener()).not.toHaveAttribute("data-drafted");
  });

  it("replaces a pending planner retry on a second press and reports the latest read", async () => {
    const { user, dlg, api } = await mount();
    let finish: (v: FlowView) => void = () => {};
    vi.mocked(api.flow).mockImplementation(() => new Promise((r) => (finish = r)));
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#77{Enter}");
    const again = within(dlg.querySelector('.pl-item[data-issue="acme/widgets#77"]') as HTMLElement).getByRole("button", { name: "Read the flow again" });
    await user.click(again);
    const first = vi.mocked(api.flow).mock.lastCall?.[0]?.signal;
    await user.click(again);
    expect(first?.aborted).toBe(true);
    await settle();
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Reading the flow again...");
    await act(async () => finish(view()));
    await settle();
    expect(api.flow).toHaveBeenCalledTimes(3);
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Read the flow again.");
  });

  it("reports the replacement read when Read the flow again interrupts a background read", async () => {
    const { user, dlg, api, store } = await mount();
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#77{Enter}");
    vi.mocked(api.flow).mockImplementationOnce(() => new Promise(() => {})).mockRejectedValueOnce(new ApiError("network", "Timed out"));
    act(() => void store.refreshFlow());
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    await settle();
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Could not read the flow: Timed out");
  });

  it("lets the policy retry replace a stalled background read after a failure", async () => {
    const { user, dlg, api, store } = await mount();
    const flow = vi.mocked(api.flow);
    flow.mockRejectedValueOnce(new ApiError("network", "Offline")).mockImplementationOnce(() => new Promise(() => {}));
    await act(() => store.refreshFlow());
    act(() => void store.refreshFlow());
    const pending = flow.mock.lastCall?.[0]?.signal;
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    expect(pending?.aborted).toBe(true);
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Read the flow again.");
  });

  it("waits for a retry queued during a save even if a run action updates the snapshot", async () => {
    const { user, dlg, api, store } = await mount();
    const flow = vi.mocked(api.flow);
    flow.mockResolvedValueOnce(view({ runs: [run("r1", "active")] })).mockRejectedValueOnce(new ApiError("network", "Offline"));
    await act(() => store.refreshFlow());
    await act(() => store.refreshFlow());
    let finish!: () => void;
    vi.mocked(api.editEdge).mockImplementationOnce(() => new Promise((resolve) => (finish = () => resolve({ ok: true, flow: null }))));
    vi.mocked(api.runAction).mockResolvedValueOnce({ run: { id: "r1", state: "paused" } });
    act(() => void store.editEdge({ action: "remove", from: "acme/widgets#2", to: "acme/widgets#1", kind: "parent" }));
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    await act(async () => { await store.runAction("r1", "pause"); });
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Reading the flow again...");
    await act(async () => finish());
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Read the flow again.");
  });

  it("reports a failed retry even if another background read starts as it finishes", async () => {
    const { user, dlg, api, store } = await mount();
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#77{Enter}");
    let fail!: (e: Error) => void;
    vi.mocked(api.flow).mockImplementationOnce(() => new Promise((_, reject) => (fail = reject))).mockImplementation(() => new Promise(() => {}));
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    void store.refreshFlow();
    await act(async () => fail(new ApiError("network", "Timed out")));
    expect(store.getState().flow.loading).toBe(true);
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Could not read the flow: Timed out");
  });

  it("says when a fresh read only brought back the last read", async () => {
    const { user, dlg, api } = await mount();
    vi.mocked(api.flow).mockResolvedValue({ ...view(), stale: true });
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "acme/widgets#77{Enter}");
    await user.click(within(dlg).getByRole("button", { name: "Read the flow again" }));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(api.flow).toHaveBeenLastCalledWith({ signal: expect.any(AbortSignal) }, true);
    expect(dlg.querySelector(".rd-msg")).toHaveTextContent("Could not read the flow from GitHub, so the planner still shows the last read.");
  });

  it("says why text is not an issue reference", async () => {
    const { user, dlg } = await mount();
    await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "nothing like this{Enter}");
    expect(within(dlg).getByText("No issue in the flow matches. Type or paste an issue reference.")).toBeInTheDocument();
    expect(within(dlg).getByText("Pick an issue, epic or lane from the lists, or type owner/repo#41, an issue URL or a lane's name.")).toBeInTheDocument();
  });

  it("folds running issues with live states, hides empty runs section, and expands on search", async () => {
    const withRunning = view({
      graph: {
        nodes: [
          open(1, { optIn: { on: true, inFlow: true } }),
          open(11, { title: "Reindex search", ticket: { thread: "th-11", link: null, status: "idle" } }),
          open(12, { title: "Sync cursors", ticket: { thread: "th-12", link: null, status: "running" } }),
        ],
        edges: [],
        warnings: [],
      },
    });
    const m = await mountPane(
      <PlanProvider>
        <Opener />
      </PlanProvider>,
      boardState({
        flow: true,
        tree: [
          { thread: "th-11", label: "widgets#11", issue: "acme/widgets#11", repo: "acme/widgets", title: "Reindex search", status: "idle", done: false, workers: [], pr: null, upAt: null, lastProgressAt: null, activeSlots: 1 },
          { thread: "th-12", label: "widgets#12", issue: "acme/widgets#12", repo: "acme/widgets", title: "Sync cursors", status: "running", done: false, workers: [], pr: null, upAt: null, lastProgressAt: null, activeSlots: 1 },
        ] as never,
        cards: [{ id: "c1", kind: "blocker", label: "widgets#11", ticket: "th-11", repo: "acme/widgets", text: "Failed", options: ["retry"] }] as never,
      }),
      { flow: withRunning },
    );
    await settle();
    await m.user.click(screen.getByRole("button", { name: "Plan work" }));
    await settle();
    const dlg = screen.getByRole("dialog", { name: "Plan work" });
    expect(dlg.querySelector('[data-part="runs"]')).toBeNull();
    const fold = within(dlg).getByRole("button", { name: /Already on the board/ });
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(fold).toHaveTextContent("1 blocked");
    expect(fold).toHaveTextContent("1 active");
    await m.user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "reindex");
    expect(within(dlg).getByRole("button", { name: /widgets#11.*Blocked on you/ })).toBeInTheDocument();
  });

  it("closes on Escape and puts focus back on Plan work", async () => {
    const { user, dlg } = await mount();
    await user.keyboard("{Escape}");
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(dlg).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Plan work" })).toHaveFocus();
  });

  describe("runs", () => {
    const entry = (n: number, status: string, why = ""): RunEntry => ({ id: `acme/widgets#${n}`, repo: "acme/widgets", number: n, label: `widgets#${n}`, url: `https://github.com/acme/widgets/issues/${n}`, title: `Issue ${n}`, status, why });
    const preview = (over: Partial<RunPreview> = {}): RunPreview => ({ slots: 2, free: 1, optIn: [], start: [entry(5, "start")], wait: [entry(6, "waiting", "waits on widgets#5")], skipped: [], ...over });
    const runView = (over: Partial<FlowView> = {}) =>
      view({
        graph: {
          nodes: [open(1, { optIn: { on: true, inFlow: true } }), open(5, { track: "core", title: "Fix the gizmo" }), open(6, { track: "core" }), open(8, { title: "Gizmo epic", subIssues: ["acme/widgets#5", "acme/widgets#6"] })],
          edges: [],
          warnings: [],
        },
        ...over,
      });

    async function mountRuns(runStart: (a: unknown) => Promise<RunStartReply>, runPreview = vi.fn(async () => preview())) {
      let started = false;
      const flow = vi.fn(async () => (started ? runView({ runs: [run("run-4", "active", { target: { kind: "lane", lane: "core" } })] }) : runView()));
      const start = vi.fn(async (a: unknown) => {
        const r = await runStart(a);
        started = true;
        return r;
      });
      const m = await mountPane(
        <RunProvider>
          <PlanProvider>
            <Opener />
          </PlanProvider>
          <section data-pane="runs">
            <FlowRuns />
          </section>
        </RunProvider>,
        boardState({ flow: true }),
        { flow: runView(), api: { runPreview, runStart: start, flow } },
      );
      await settle();
      await m.user.click(screen.getByRole("button", { name: "Plan work" }));
      await settle();
      return { ...m, runPreview, runStart: start, dlg: screen.getByRole("dialog", { name: "Plan work" }) };
    }

    it("previews a lane typed by name and writes nothing on Close", async () => {
      const { user, dlg, runPreview, runStart } = await mountRuns(async () => ({}));
      const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
      await user.type(box, "core{Enter}");
      await settle();
      expect(runPreview).toHaveBeenCalledWith({ lane: "core", slots: 2 });
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      expect(rd).toHaveTextContent("Its issues are in acme/widgets.");
      expect(within(rd).getByRole("status")).toHaveTextContent("Starts 1 now and 1 as it frees.");
      await user.click(within(rd).getByRole("button", { name: "Close" }));
      await act(() => vi.advanceTimersByTimeAsync(50));
      expect(screen.queryByRole("dialog", { name: "Launch lane core" })).toBeNull();
      expect(screen.getByRole("dialog", { name: "Plan work" })).toBeInTheDocument();
      expect(box).toHaveFocus();
      expect(runStart).not.toHaveBeenCalled();
    });

    it("starts a lane run once and lands on it in Flow runs", async () => {
      const { user, dlg, runStart } = await mountRuns(async () => ({ run: { id: "run-4", members: [1, 2] }, optIn: [], preview: preview() }));
      await user.click(within(within(dlg).getByRole("list", { name: "Epics and lanes" })).getByRole("button", { name: /^Preview a run of lane core/ }));
      await settle();
      await user.click(within(screen.getByRole("dialog", { name: "Launch lane core" })).getByRole("button", { name: "Start run" }));
      for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(20));
      expect(runStart).toHaveBeenCalledTimes(1);
      expect(runStart).toHaveBeenCalledWith({ lane: "core", slots: 2 });
      expect(screen.queryByRole("dialog")).toBeNull();
      const row = document.querySelector<HTMLElement>('[data-run="run-4"]')!;
      expect(within(row).getByRole("button", { name: /issues of flow run run-4/ })).toHaveFocus();
      expect(within(row).getByRole("button", { name: /issues of flow run run-4/ })).toHaveAttribute("aria-expanded", "true");
      expect(document.body).toHaveTextContent("Started flow run run-4 for lane core with 2 issues.");
    });

    it("shows a partial start, with changed data and a failed opt-in, before landing on the run", async () => {
      const runPreview = vi.fn(async () => preview({ wait: [entry(6, "waiting", "waits on widgets#5"), entry(7, "waiting", "waits on widgets#5")] }));
      const got = preview({ wait: [entry(7, "waiting", "waits on widgets#5")], skipped: [entry(6, "skipped", "A ticket is already running for it.")] });
      const { user, dlg } = await mountRuns(async () => ({ run: { id: "run-4", members: [{ repo: "acme/widgets", number: 7 }] }, optIn: [{ issue: "acme/widgets#5", status: "error", error: "GitHub refused the label" }], preview: got }), runPreview);
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "https://github.com/acme/widgets/issues/8{Enter}");
      const item = dlg.querySelector<HTMLElement>('.pl-item[data-issue="acme/widgets#8"]')!;
      expect(item.querySelector('[data-part="epic"]')).toHaveTextContent("A flow run launches its open sub-issues instead.");
      await user.click(within(item).getByRole("button", { name: "Preview a run of epic acme/widgets#8" }));
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch epic widgets#8" });
      expect(rd).toHaveTextContent("acme/widgets#8: Gizmo epic.");
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await settle();
      const out = rd.querySelector('[data-part="outcome"]')!;
      expect(out).toHaveTextContent("The flow changed after the preview: acme/widgets#6 left the run (A ticket is already running for it).");
      expect(out).toHaveTextContent("acme/widgets#5 could not be opted in, so it stays out of the run: GitHub refused the label.");
      expect(within(rd).queryByRole("button", { name: "Start run" })).toBeNull();
      await user.click(within(rd).getByRole("button", { name: "Show run run-4" }));
      for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(20));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.querySelector('[data-run="run-4"] [data-act="members"]')).toHaveFocus();
    });

    it("lets a late start reply of a closed preview leave a newer preview open", async () => {
      let finish: (r: RunStartReply) => void = () => {};
      const { user, dlg, runStart } = await mountRuns(() => new Promise<RunStartReply>((r) => (finish = r)));
      const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
      await user.type(box, "core{Enter}");
      await settle();
      await user.click(within(screen.getByRole("dialog", { name: "Launch lane core" })).getByRole("button", { name: "Start run" }));
      await user.click(within(screen.getByRole("dialog", { name: "Launch lane core" })).getByRole("button", { name: "Close" }));
      await settle();
      await user.clear(box);
      await user.click(within(within(dlg).getByRole("list", { name: "Epics and lanes" })).getByRole("button", { name: /^Preview a run of epic acme\/widgets#8/ }));
      await settle();
      await act(async () => finish({ run: { id: "run-4", members: [1, 2] }, optIn: [], preview: preview() }));
      for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(20));
      expect(runStart).toHaveBeenCalledTimes(1);
      expect(screen.getByRole("dialog", { name: "Launch epic widgets#8" })).toBeInTheDocument();
      expect(screen.getByRole("dialog", { name: "Plan work" })).toBeInTheDocument();
      expect(document.body).toHaveTextContent("Started flow run run-4 for lane core with 2 issues.");
    });

    it("says so in the preview when Flow runs does not show the new run in time", async () => {
      const { user, dlg, api } = await mountRuns(async () => ({ run: { id: "run-9", members: [1, 2] }, optIn: [], preview: preview() }));
      vi.mocked(api.flow).mockResolvedValue(runView());
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await settle();
      expect(within(rd).getByRole("status")).toHaveTextContent("Started flow run run-9 for lane core with 2 issues. Opening it in Flow runs...");
      await act(() => vi.advanceTimersByTimeAsync(10_100));
      expect(within(rd).getByRole("status")).toHaveTextContent("Flow runs does not show it yet. This preview moves to the run as soon as it appears. Show run run-9 replaces any pending flow read with a new one.");
      expect(within(rd).getByRole("button", { name: "Show run run-9" })).toBeInTheDocument();
      expect(screen.getByRole("dialog", { name: "Plan work" })).toBeInTheDocument();
    });

    it("reads the flow again when Show run retries a run Flow runs does not show", async () => {
      const { user, dlg, api } = await mountRuns(async () => ({ run: { id: "run-9", members: [1, 2] }, optIn: [], preview: preview() }));
      vi.mocked(api.flow).mockImplementation(() => new Promise(() => {}));
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await act(() => vi.advanceTimersByTimeAsync(10_100));
      vi.mocked(api.flow).mockResolvedValue(runView({ runs: [run("run-9", "active", { target: { kind: "lane", lane: "core" } })] }));
      const pending = vi.mocked(api.flow).mock.lastCall?.[0]?.signal;
      expect(pending?.aborted).toBe(false);
      await user.click(within(rd).getByRole("button", { name: "Show run run-9" }));
      for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(20));
      expect(pending?.aborted).toBe(true);
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.querySelector('[data-run="run-9"] [data-act="members"]')).toHaveFocus();
    });

    it("keeps the warning that a lost start may have applied when the preview fails too", async () => {
      let previews = 0;
      const flaky = vi.fn(async () => {
        if (previews++ && previews < 4) throw new ApiError("network", "The board could not reach inspan.");
        return preview();
      });
      const { user, dlg } = await mountRuns(async () => {
        throw new ApiError("network", "The board could not reach inspan.");
      }, flaky);
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await settle();
      const status = within(rd).getByRole("status");
      expect(status).toHaveTextContent("It may have started anyway, so check Flow runs before you start it again.");
      expect(status).toHaveTextContent("Could not preview the run: The board could not reach inspan.");
      expect(within(rd).getByRole("button", { name: "Start run" })).toHaveAttribute("aria-disabled", "true");
      const slots = within(rd).getByRole("spinbutton", { name: "Run slots" });
      await user.clear(slots);
      await user.type(slots, "1");
      await act(() => vi.advanceTimersByTimeAsync(1_000));
      expect(status).toHaveTextContent("It may have started anyway, so check Flow runs before you start it again.");
      expect(status).toHaveTextContent("Could not preview the run: The board could not reach inspan.");
      await user.type(slots, "{Enter}");
      await settle();
      expect(status).toHaveTextContent("It may have started anyway, so check Flow runs before you start it again.");
      expect(status).not.toHaveTextContent("Could not preview the run");
    });

    it("moves to the run when a slow flow read shows it after the preview said it does not show yet", async () => {
      let release: () => void = () => {};
      const { user, dlg, api } = await mountRuns(async () => ({ run: { id: "run-9", members: [1, 2] }, optIn: [], preview: preview() }));
      vi.mocked(api.flow).mockImplementation(() => new Promise((ok) => {
        release = () => ok(runView({ runs: [run("run-9", "active", { target: { kind: "lane", lane: "core" } })] }));
      }));
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await settle();
      await act(() => vi.advanceTimersByTimeAsync(15_000));
      expect(within(rd).getByRole("status")).toHaveTextContent("Flow runs does not show it yet.");
      await act(async () => release());
      for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(20));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.querySelector('[data-run="run-9"] [data-act="members"]')).toHaveFocus();
    });

    it("moves to the run once a reread queued behind a planner write shows it", async () => {
      const { user, dlg, api } = await mountRuns(async () => ({ run: { id: "run-9", members: [{ repo: "acme/widgets", number: 5 }] }, optIn: [], preview: preview({ wait: [] }) }));
      let release: () => void = () => {};
      vi.mocked(api.bulkFlow).mockImplementationOnce(
        () =>
          new Promise((ok) => {
            release = () => ok({ ok: true, action: "addToFlow", results: [], flow: null });
          }),
      );
      vi.mocked(api.flow).mockResolvedValue(runView({ runs: [run("run-9", "active", { target: { kind: "lane", lane: "core" } })] }));
      const box = within(dlg).getByRole("searchbox", { name: "Issue, URL or search" });
      await user.type(box, "acme/widgets#8{Enter}");
      await user.click(within(dlg).getByRole("button", { name: "Add 1 issue to the queue" }));
      await user.type(box, "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await settle();
      await user.click(within(rd).getByRole("button", { name: "Show run run-9" }));
      await act(() => vi.advanceTimersByTimeAsync(10_100));
      expect(within(rd).getByRole("status")).toHaveTextContent("Flow runs does not show it yet.");
      await act(async () => release());
      for (let i = 0; i < 10; i++) await act(() => vi.advanceTimersByTimeAsync(20));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(document.querySelector('[data-run="run-9"] [data-act="members"]')).toHaveFocus();
    });

    it("says Flow runs does not show the run when the flow read never answers", async () => {
      const { user, dlg, api } = await mountRuns(async () => ({ run: { id: "run-9", members: [1, 2] }, optIn: [], preview: preview() }));
      vi.mocked(api.flow).mockImplementation(() => new Promise<FlowView>(() => {}));
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      await user.click(within(rd).getByRole("button", { name: "Start run" }));
      await settle();
      await act(() => vi.advanceTimersByTimeAsync(10_100));
      expect(within(rd).getByRole("status")).toHaveTextContent("Flow runs does not show it yet.");
      await user.click(within(rd).getByRole("button", { name: "Show run run-9" }));
      expect(within(rd).getByRole("status")).toHaveTextContent("Opening it in Flow runs...");
      await act(() => vi.advanceTimersByTimeAsync(10_100));
      expect(within(rd).getByRole("status")).toHaveTextContent("Flow runs does not show it yet.");
      await user.click(within(rd).getByRole("button", { name: "Close" }));
      await settle();
      expect(screen.queryByRole("dialog", { name: "Launch lane core" })).toBeNull();
    });

    it("keeps Start run off when nothing in the target can run", async () => {
      const none = vi.fn(async () => preview({ start: [], wait: [], skipped: [entry(5, "skipped", "A ticket is already running for it."), entry(6, "skipped", "Closed.")] }));
      const { user, dlg, runStart } = await mountRuns(async () => ({}), none);
      await user.type(within(dlg).getByRole("searchbox", { name: "Issue, URL or search" }), "core{Enter}");
      await settle();
      const rd = screen.getByRole("dialog", { name: "Launch lane core" });
      expect(within(rd).getByRole("status")).toHaveTextContent("Nothing here can run: every issue is skipped.");
      const go = within(rd).getByRole("button", { name: "Start run" });
      expect(go).toHaveAttribute("aria-disabled", "true");
      await user.click(go);
      await settle();
      expect(runStart).not.toHaveBeenCalled();
    });
  });
});
