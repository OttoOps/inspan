import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi, ModelsView } from "../api/board";
import { ApiError } from "../api/errors";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { renderWithStore } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { ModelPickers, type ModelPickersProps } from "./ModelPickers";
import type { ModelsData } from "./models";

function models(over: Partial<ModelsData> = {}): ModelsData {
  return {
    modelsRev: 1,
    modelsSession: "s1",
    instanceLabels: { "claude-1": "Claude", "codex-1": "Codex", "bare-1": "Bare" },
    providers: [
      {
        id: "claude-1",
        models: [
          { id: "opus", efforts: ["low", "high"], defaultEffort: "high" },
          { id: "sonnet", efforts: [] },
        ],
      },
      { id: "codex-1", models: [{ id: "gpt", efforts: ["medium"] }] },
      { id: "bare-1", models: [] },
    ],
    pools: [
      { name: "fast", mixed: false, driver: "claudeAgent", model: "opus", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-1" }, { instanceId: "claude-1" }] },
      { name: "mix", mixed: true, strategy: "least-used", members: [{ instanceId: "claude-1", model: "opus", effort: "high" }, { instanceId: "codex-1", model: "gpt" }] },
    ],
    ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
    worker: { mode: "pool", pool: "fast", source: "user" },
    ask: { mode: "model", instanceId: "codex-1", model: "gpt", source: "board" },
    repoOverrides: [{ projectId: "p1", title: "widgets", repo: "acme/widgets", mode: "model", instanceId: "codex-1", model: "gpt", source: "repo" }],
    workerRepoOverrides: [],
    ...over,
  };
}

const json = (d: ModelsData): JsonValue => JSON.parse(JSON.stringify(d));

async function setup(props: Partial<ModelPickersProps> = {}, api: Partial<BoardApi> = {}, first: ModelsData = models(), preload = false) {
  let current: ModelsView = first;
  const modelsFn = vi.fn(async () => current);
  const pickers = (p: Partial<ModelPickersProps>) => <ModelPickers focus={null} askHeld={false} {...p} />;
  const r = renderWithStore(preload ? null : pickers(props), { api: { models: modelsFn, ...api } });
  const rerender = (p: Partial<ModelPickersProps>) => r.view.rerender(<BoardStoreProvider store={r.store}>{pickers(p)}</BoardStoreProvider>);
  if (preload) {
    await act(() => r.store.refreshModels());
    rerender(props);
  }
  await screen.findByText("Claude · opus · high · default");
  return {
    ...r,
    modelsFn,
    rerender,
    serve(next: ModelsView) {
      current = next;
    },
  };
}

const sec = (name: string) => screen.getByRole("region", { name });
const sel = (s: string, label: string) => within(sec(s)).getByLabelText(label) as HTMLSelectElement;
const btn = (s: string, name: string) => within(sec(s)).getByRole("button", { name });
const labels = (el: HTMLSelectElement) => [...el.options].map((o) => o.textContent);
const msg = (s: string) => sec(s).querySelector(".md-msg")!;

describe("ModelPickers", () => {
  it("paints each section from the models snapshot with Save on for a valid form", async () => {
    const { modelsFn } = await setup();
    expect(modelsFn).toHaveBeenCalled();
    expect(btn("Ticket launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
    expect(within(sec("Ticket launches")).getByRole("group", { name: "Ticket launch mode" })).toBeInTheDocument();
    expect(sel("Ticket launches", "Instance").value).toBe("claude-1");
    expect(labels(sel("Ticket launches", "Instance"))).toEqual(["Claude", "Codex", "Bare"]);
    expect(sel("Ticket launches", "Model").value).toBe("opus");
    expect(labels(sel("Ticket launches", "Effort"))).toEqual(["Default (high)", "low", "high"]);
    expect(sel("Ticket launches", "Effort").value).toBe("high");
    expect(within(sec("Ticket launches")).getByText("widgets (acme/widgets): repo sets Codex · gpt")).toBeInTheDocument();
    expect(btn("Ticket launches", "Save ticket model")).toBeEnabled();

    expect(btn("Worker launches", "Pool")).toHaveAttribute("aria-pressed", "true");
    expect(sel("Worker launches", "Pool").value).toBe("fast");
    expect(within(sec("Worker launches")).getByText("claudeAgent · opus · high · round-robin (2 members)")).toBeVisible();
    expect(within(sec("Worker launches")).getByText("pool fast · user config")).toBeInTheDocument();
    expect(btn("Worker launches", "Save worker model")).toBeEnabled();
    expect(btn("Worker launches", "Clear")).toBeEnabled();

    expect(within(sec("Ask box")).getByText("Codex · gpt · board setting")).toBeInTheDocument();
    expect(within(sec("Ask box")).queryByRole("button", { name: "Clear" })).toBeNull();
  });

  it("cascades the instance to its models and the model to its efforts", async () => {
    const user = userEvent.setup();
    await setup();
    await user.selectOptions(sel("Ticket launches", "Instance"), "codex-1");
    expect(sel("Ticket launches", "Model").value).toBe("gpt");
    expect(labels(sel("Ticket launches", "Effort"))).toEqual(["Default", "medium"]);
    expect(sel("Ticket launches", "Effort").value).toBe("");
    expect(btn("Ticket launches", "Save ticket model")).toBeEnabled();

    await user.selectOptions(sel("Ticket launches", "Instance"), "bare-1");
    expect(labels(sel("Ticket launches", "Model"))).toEqual(["No models listed"]);
    expect(sel("Ticket launches", "Model")).toBeDisabled();
    expect(labels(sel("Ticket launches", "Effort"))).toEqual(["No effort options"]);
    expect(sel("Ticket launches", "Effort")).toBeDisabled();
    expect(btn("Ticket launches", "Save ticket model")).toBeDisabled();

    await user.selectOptions(sel("Ticket launches", "Instance"), "claude-1");
    await user.selectOptions(sel("Ticket launches", "Model"), "sonnet");
    expect(sel("Ticket launches", "Effort")).toBeDisabled();
    await user.selectOptions(sel("Ticket launches", "Model"), "opus");
    expect(sel("Ticket launches", "Effort")).toBeEnabled();
    expect(btn("Ticket launches", "Save ticket model")).toBeEnabled();
  });

  it("switches modes and saves a pool, then refreshes the models snapshot", async () => {
    const user = userEvent.setup();
    const putModel = vi.fn(async () => json(models({ modelsRev: 2, ticket: { mode: "pool", pool: "mix", mixed: true, source: "user" } })));
    const { modelsFn } = await setup({}, { putModel });
    const fields = sel("Ticket launches", "Instance").closest(".md-fields")!;
    await user.click(btn("Ticket launches", "Pool"));
    expect(btn("Ticket launches", "Pool")).toHaveAttribute("aria-pressed", "true");
    expect(btn("Ticket launches", "Specific model")).toHaveAttribute("aria-pressed", "false");
    expect(fields).not.toBeVisible();
    expect(sel("Ticket launches", "Pool")).toBeVisible();
    await user.selectOptions(sel("Ticket launches", "Pool"), "mix");
    expect(within(sec("Ticket launches")).getByText("Mixed pool · least-used (2 members): Claude: opus high, Codex: gpt")).toBeVisible();
    const calls = modelsFn.mock.calls.length;
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(putModel).toHaveBeenCalledWith("ticket", { mode: "pool", pool: "mix" });
    await waitFor(() => expect(msg("Ticket launches")).toHaveTextContent("Saved."));
    expect(msg("Ticket launches")).toHaveClass("md-msg", "good");
    expect(msg("Ticket launches")).toHaveAttribute("aria-live", "polite");
    expect(screen.getByRole("status")).toHaveTextContent("Ticket launch model saved: pool mix (mixed).");
    expect(within(sec("Ticket launches")).getByText("pool mix (mixed) · user config")).toBeInTheDocument();
    await waitFor(() => expect(modelsFn.mock.calls.length).toBeGreaterThan(calls));
  });

  it("saves a specific model with its effort, and leaves the effort out for Default", async () => {
    const user = userEvent.setup();
    const putModel = vi.fn(async () => ({}));
    await setup({}, { putModel });
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(putModel).toHaveBeenLastCalledWith("ticket", { mode: "model", provider: "claude-1", model: "opus", effort: "low" });
    await waitFor(() => expect(msg("Ticket launches")).toHaveTextContent("Saved."));

    await user.click(btn("Worker launches", "Specific model"));
    await user.selectOptions(sel("Worker launches", "Instance"), "codex-1");
    await user.click(btn("Worker launches", "Save worker model"));
    expect(putModel).toHaveBeenLastCalledWith("worker", { mode: "model", provider: "codex-1", model: "gpt" });
  });

  it("disables Save while saving", async () => {
    const user = userEvent.setup();
    let done!: (v: JsonValue) => void;
    const putModel = vi.fn(() => new Promise<JsonValue>((r) => (done = r)));
    await setup({}, { putModel });
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(msg("Ticket launches")).toHaveTextContent("Saving...");
    expect(btn("Ticket launches", "Save ticket model")).toBeDisabled();
    await act(async () => done(json(models({ modelsRev: 2, ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "low", source: "user" } }))));
    expect(msg("Ticket launches")).toHaveTextContent("Saved.");
    expect(sel("Ticket launches", "Effort").value).toBe("low");
    expect(btn("Ticket launches", "Save ticket model")).toBeEnabled();
  });

  it("keeps an edit made while a save is in flight", async () => {
    const user = userEvent.setup();
    let done!: (v: JsonValue) => void;
    const putModel = vi.fn(() => new Promise<JsonValue>((r) => (done = r)));
    await setup({}, { putModel });
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    await user.click(btn("Ticket launches", "Save ticket model"));
    await user.selectOptions(sel("Ticket launches", "Effort"), "high");
    await act(async () => done(json(models({ modelsRev: 2, ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "low", source: "user" } }))));
    expect(msg("Ticket launches")).toHaveTextContent("Saved.");
    expect(sel("Ticket launches", "Effort").value).toBe("high");
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(putModel).toHaveBeenLastCalledWith("ticket", { mode: "model", provider: "claude-1", model: "opus", effort: "high" });
  });

  it("clears the worker model", async () => {
    const user = userEvent.setup();
    const cleared = models({ modelsRev: 2, worker: { mode: "model", instanceId: "claude-1", model: "opus", source: "default" } });
    const clearModel = vi.fn(async () => json(cleared));
    const { serve } = await setup({}, { clearModel });
    serve(cleared);
    await user.click(btn("Worker launches", "Clear"));
    expect(clearModel).toHaveBeenCalledWith("worker");
    await waitFor(() => expect(msg("Worker launches")).toHaveTextContent("Cleared."));
    expect(screen.getByRole("status")).toHaveTextContent("Worker launch model cleared: Claude · opus.");
    expect(btn("Worker launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
    expect(btn("Worker launches", "Clear")).toBeDisabled();
  });

  it("holds the ask Save while the settings form is busy and brackets an ask save", async () => {
    const user = userEvent.setup();
    const order: string[] = [];
    const putModel = vi.fn(async () => {
      order.push("put");
      return {};
    });
    const onAskSaving = vi.fn(() => void order.push("saving"));
    const onAskSaved = vi.fn(async () => void order.push("saved"));
    const { rerender } = await setup({ askHeld: true, onAskSaving, onAskSaved }, { putModel });
    await user.selectOptions(sel("Ask box", "Instance"), "claude-1");
    expect(btn("Ask box", "Save ask model")).toBeDisabled();
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    expect(btn("Ticket launches", "Save ticket model")).toBeEnabled();

    rerender({ askHeld: false, onAskSaving, onAskSaved });
    expect(btn("Ask box", "Save ask model")).toBeEnabled();
    await user.click(btn("Ask box", "Save ask model"));
    await waitFor(() => expect(onAskSaved).toHaveBeenCalled());
    expect(order).toEqual(["saving", "put", "saved"]);
    expect(putModel).toHaveBeenCalledWith("ask", { mode: "model", provider: "claude-1", model: "opus" });

    await user.click(btn("Ticket launches", "Save ticket model"));
    await waitFor(() => expect(msg("Ticket launches")).toHaveTextContent("Saved."));
    expect(onAskSaving).toHaveBeenCalledTimes(1);
  });

  it.each([
    [422, "pool \"nope\" is not configured"],
    [500, "HTTP 500"],
  ])("shows a %i save failure and allows a retry", async (status, text) => {
    const user = userEvent.setup();
    const putModel = vi.fn(async () => {
      throw new ApiError("http", text, status, status === 422 ? { error: text } : null);
    });
    await setup({}, { putModel });
    await user.click(btn("Worker launches", "Specific model"));
    await user.click(btn("Worker launches", "Save worker model"));
    await waitFor(() => expect(msg("Worker launches")).toHaveTextContent(text));
    expect(msg("Worker launches")).toHaveClass("md-msg", "bad");
    expect(btn("Worker launches", "Save worker model")).toBeEnabled();
    expect(btn("Worker launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
  });

  it("keeps an unsaved edit through a background refresh and repaints clean sections", async () => {
    const user = userEvent.setup();
    const { store, serve } = await setup();
    await user.selectOptions(sel("Ticket launches", "Instance"), "codex-1");
    serve(
      models({
        modelsRev: 2,
        ticket: { mode: "pool", pool: "fast", source: "user" },
        ask: { mode: "model", instanceId: "claude-1", model: "sonnet", source: "board" },
      }),
    );
    await act(() => store.refreshModels());
    expect(within(sec("Ticket launches")).getByText("pool fast · user config")).toBeInTheDocument();
    expect(btn("Ticket launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
    expect(sel("Ticket launches", "Instance").value).toBe("codex-1");
    expect(sel("Ticket launches", "Model").value).toBe("gpt");
    expect(sel("Ask box", "Instance").value).toBe("claude-1");
    expect(sel("Ask box", "Model").value).toBe("sonnet");
  });

  it("shows the refresh, capabilities and projects errors", async () => {
    await setup({}, {}, models({ capabilitiesError: "T3 is down", projectsError: "no projects" }));
    expect(screen.getByText("T3 capabilities: T3 is down · Projects: no projects")).toHaveClass("md-msg", "bad");
  });

  it("focuses the active mode of the picker it was opened for", async () => {
    await setup({ focus: "worker" }, {}, models(), true);
    await waitFor(() => expect(btn("Worker launches", "Pool")).toHaveFocus());
  });

  it("focuses the default mode when the snapshot is not in yet", async () => {
    await setup({ focus: "ask" });
    await waitFor(() => expect(btn("Ask box", "Specific model")).toHaveFocus());
  });

  it("leaves focus alone without a picker", async () => {
    await setup();
    await act(async () => {});
    expect(document.body).toHaveFocus();
  });
});
