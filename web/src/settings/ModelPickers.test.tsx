import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi, ModelsView } from "../api/board";
import { ApiError } from "../api/errors";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { renderWithStore } from "../shell/harness";
import { BoardStoreProvider } from "../store/react";
import { choice, role, target } from "../test/launchOverrides";
import { stashPut } from "./stash";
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
    worker: { mode: "pool", pool: "fast", source: "user", members: [{ instanceId: "claude-1", model: "opus", effort: "high", status: "ready" }, { instanceId: "claude-1", model: "opus", effort: "high", status: "ready" }] },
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
  await screen.findByText("Claude · opus · high");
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

const openPicker = async (user: ReturnType<typeof userEvent.setup>, s: string) => {
  const toggle = within(sec(s)).getByRole("button", { name: "Change" });
  await user.click(toggle);
};

describe("ModelPickers", () => {
  it("leads with answers and readiness at rest, and opens the picker in place on Change", async () => {
    const user = userEvent.setup();
    const { modelsFn } = await setup();
    expect(modelsFn).toHaveBeenCalled();
    expect(screen.getByText("Everyone’s next launch or question uses these. Each one saves on its own.")).toBeVisible();
    expect(within(sec("Ticket launches")).queryByLabelText("Instance")).toBeNull();
    expect(within(sec("Ticket launches")).getByText("widgets (acme/widgets): repo sets Codex · gpt")).toBeInTheDocument();
    expect(within(sec("Worker launches")).getByText("pool fast")).toBeInTheDocument();
    expect(within(sec("Ask box")).getByText("Codex · gpt")).toBeInTheDocument();

    await openPicker(user, "Ticket launches");
    expect(btn("Ticket launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
    expect(within(sec("Ticket launches")).getByRole("group", { name: "Ticket launch mode" })).toBeInTheDocument();
    expect(sel("Ticket launches", "Instance").value).toBe("claude-1");
    expect(labels(sel("Ticket launches", "Instance"))).toEqual(["Claude", "Codex", "Bare"]);
    expect(sel("Ticket launches", "Model").value).toBe("opus");
    expect(labels(sel("Ticket launches", "Effort"))).toEqual(["Default (high)", "low", "high"]);
    expect(sel("Ticket launches", "Effort").value).toBe("high");
    expect(btn("Ticket launches", "Save ticket model")).toBeEnabled();

    await openPicker(user, "Worker launches");
    expect(btn("Worker launches", "Pool")).toHaveAttribute("aria-pressed", "true");
    expect(sel("Worker launches", "Pool").value).toBe("fast");
    expect(within(sec("Worker launches")).getByText("claudeAgent · opus · high · round-robin (2 members)")).toBeVisible();
    expect(btn("Worker launches", "Save worker model")).toBeEnabled();
    expect(btn("Worker launches", "Use workflow default")).toBeEnabled();
    expect(within(sec("Worker launches")).getByText("Works on pull requests. Project and repo overrides still win. Source: user config.")).toBeVisible();

    await openPicker(user, "Ask box");
    expect(within(sec("Ask box")).getByText("Answers new questions that start a thread. Source: board setting.")).toBeVisible();
    expect(within(sec("Ask box")).queryByRole("button", { name: "Use workflow default" })).toBeNull();
  });

  it("turns Change off while there is nothing to pick from", async () => {
    renderWithStore(<ModelPickers focus={null} askHeld={false} />, { api: { models: async () => ({ providers: [], pools: [] }) as ModelsView } });
    expect(await screen.findByText("No T3 instance is enabled. Turn on a provider in T3 to pick models.")).toBeVisible();
    expect(btn("Ticket launches", "Change")).toBeDisabled();
    expect(within(sec("Ticket launches")).getByText("Not set")).toBeVisible();
  });

  it("shows a clear before-and-after diff with Discard and Save when editing", async () => {
    const user = userEvent.setup();
    await setup();
    await openPicker(user, "Ticket launches");
    await user.selectOptions(sel("Ticket launches", "Instance"), "codex-1");
    const diff = within(sec("Ticket launches")).getByRole("region", { name: "Unsaved change" });
    expect(diff).toHaveTextContent("Claude · opus · high");
    expect(diff).toHaveTextContent("Codex · gpt");
    await user.click(within(diff).getByRole("button", { name: "Discard" }));
    expect(within(sec("Ticket launches")).queryByRole("region", { name: "Unsaved change" })).toBeNull();
    expect(sel("Ticket launches", "Instance").value).toBe("claude-1");
    expect(btn("Ticket launches", "Done")).toHaveFocus();
  });

  it("keeps keyboard focus in the row after a save, and Done puts a failed save away", async () => {
    const user = userEvent.setup();
    const putModel = vi.fn(async () => json(models({ modelsRev: 2 })));
    await setup({}, { putModel });
    await openPicker(user, "Ticket launches");
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    act(() => btn("Ticket launches", "Save ticket model").focus());
    await user.keyboard("{Enter}");
    await waitFor(() => expect(btn("Ticket launches", "Done")).toHaveFocus());

    putModel.mockRejectedValueOnce(new Error("refused"));
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(await within(sec("Ticket launches")).findByText("refused")).toBeVisible();
    await user.click(btn("Ticket launches", "Done"));
    expect(btn("Ticket launches", "Change")).toHaveAttribute("aria-expanded", "false");
    expect(within(sec("Ticket launches")).queryByText("refused")).toBeNull();
  });

  it("puts keyboard focus back on Save when a save with edits is refused", async () => {
    const user = userEvent.setup();
    const putModel = vi.fn(async () => {
      (document.activeElement as HTMLElement).blur();
      throw new Error("refused");
    });
    await setup({}, { putModel });
    await openPicker(user, "Ticket launches");
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(await within(sec("Ticket launches")).findByText("refused")).toBeVisible();
    expect(sel("Ticket launches", "Effort").value).toBe("low");
    expect(btn("Ticket launches", "Save ticket model")).toHaveFocus();
  });

  it("cascades the instance to its models and the model to its efforts", async () => {
    const user = userEvent.setup();
    await setup();
    await openPicker(user, "Ticket launches");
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
    await openPicker(user, "Ticket launches");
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
    expect(within(sec("Ticket launches")).getByText("pool mix (mixed)")).toBeInTheDocument();
    expect(within(sec("Ticket launches")).getByText(/Source: user config\.$/)).toBeInTheDocument();
    await waitFor(() => expect(modelsFn.mock.calls.length).toBeGreaterThan(calls));
  });

  it("saves a specific model with its effort, and leaves the effort out for Default", async () => {
    const user = userEvent.setup();
    const putModel = vi.fn(async () => ({}));
    await setup({}, { putModel });
    await openPicker(user, "Ticket launches");
    await user.selectOptions(sel("Ticket launches", "Effort"), "low");
    await user.click(btn("Ticket launches", "Save ticket model"));
    expect(putModel).toHaveBeenLastCalledWith("ticket", { mode: "model", provider: "claude-1", model: "opus", effort: "low" });
    await waitFor(() => expect(msg("Ticket launches")).toHaveTextContent("Saved."));

    await openPicker(user, "Worker launches");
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
    await openPicker(user, "Ticket launches");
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
    await openPicker(user, "Ticket launches");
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
    await openPicker(user, "Worker launches");
    await user.click(btn("Worker launches", "Use workflow default"));
    expect(clearModel).toHaveBeenCalledWith("worker");
    await waitFor(() => expect(msg("Worker launches")).toHaveTextContent("Cleared."));
    expect(screen.getByRole("status")).toHaveTextContent("Worker launch model cleared: Claude · opus.");
    expect(btn("Worker launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
    expect(btn("Worker launches", "Use workflow default")).toBeDisabled();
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
    await openPicker(user, "Ask box");
    await user.selectOptions(sel("Ask box", "Instance"), "claude-1");
    expect(btn("Ask box", "Save ask model")).toBeDisabled();
    await openPicker(user, "Ticket launches");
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
    await openPicker(user, "Worker launches");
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
    await openPicker(user, "Ticket launches");
    await user.selectOptions(sel("Ticket launches", "Instance"), "codex-1");
    serve(
      models({
        modelsRev: 2,
        ticket: { mode: "pool", pool: "fast", source: "user" },
        ask: { mode: "model", instanceId: "claude-1", model: "sonnet", source: "board" },
      }),
    );
    await act(() => store.refreshModels());
    expect(within(sec("Ticket launches")).getByRole("region", { name: "Unsaved change" })).toHaveTextContent("pool fast→Codex · gpt");
    expect(btn("Ticket launches", "Specific model")).toHaveAttribute("aria-pressed", "true");
    expect(sel("Ticket launches", "Instance").value).toBe("codex-1");
    expect(sel("Ticket launches", "Model").value).toBe("gpt");
    await openPicker(user, "Ask box");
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

describe("launch overrides", () => {
  const checked = choice({ mode: "model", instanceId: "claude-1", model: "sonnet", source: ".inspan.json" });
  const entry = target("project", "p2", {
    label: "widgets · p2",
    ticket: { ...role(checked), checkedIn: checked, profiles: [{ name: "docs", source: "user", choice: choice() }] },
  });
  const view = models({ launchOverrides: { targets: [entry, target("repo", "acme/widgets")], problems: [] } });
  const expand = async (user: ReturnType<typeof userEvent.setup>) => {
    await user.click(screen.getByText("Repository and project overrides"));
    await user.click(screen.getByRole("button", { name: /widgets · p2/ }));
  };
  const ticket = () => within(screen.getByRole("group", { name: "Ticket" }));

  it("flags a target problem before either level of overrides is expanded", async () => {
    const user = userEvent.setup();
    const project = { ...entry, problems: ["Invalid project choice"] };
    await setup({}, {}, models({ launchOverrides: { targets: [project], problems: [] } }));
    const summary = screen.getByText("Repository and project overrides").closest("summary")!;
    expect(summary).toHaveTextContent("Needs attention");
    await user.click(summary);
    const row = screen.getByRole("button", { name: /widgets · p2/ });
    expect(row).toHaveTextContent("Needs attention");
    await user.click(row);
    expect(screen.getByText("Invalid project choice")).toBeVisible();
  });

  it("flags an unavailable profile choice even when the default is valid", async () => {
    const user = userEvent.setup();
    const profiles = [{ name: "docs", source: "user", choice: choice({ error: "Profile model unavailable" }) }];
    const project = { ...entry, worker: { ...entry.worker, profiles } };
    await setup({}, {}, models({ launchOverrides: { targets: [project], problems: [] } }));
    const summary = screen.getByText("Repository and project overrides").closest("summary")!;
    expect(summary).toHaveTextContent("Needs attention");
    await user.click(summary);
    const row = screen.getByRole("button", { name: /widgets · p2/ });
    expect(row).toHaveTextContent("Needs attention");
    await user.click(row);
    expect(screen.getByText(/Profile model unavailable/)).toBeVisible();
  });

  it("keeps invalid drafts visible at both levels until the choice is complete", async () => {
    const user = userEvent.setup();
    await setup({}, {}, view);
    await expand(user);
    await user.selectOptions(ticket().getByLabelText("Instance"), "codex-1");
    const summary = screen.getByText("Repository and project overrides").closest("summary")!;
    const row = screen.getByRole("button", { name: /widgets · p2/ });
    await user.click(row);
    expect(row).toHaveTextContent("Needs attention");
    expect(screen.getByRole("button", { name: /^acme\/widgets/ })).not.toHaveTextContent("Needs attention");
    await user.click(summary);
    expect(summary).toHaveTextContent("Needs attention");
    await user.click(summary);
    await user.click(row);
    await user.selectOptions(ticket().getByLabelText("Effort"), "medium");
    expect(row).not.toHaveTextContent("Needs attention");
    expect(summary).not.toHaveTextContent("Needs attention");
    expect(summary).toHaveTextContent("Unsaved");
  });

  it("opens the matching override from a global picker without losing the global draft", async () => {
    const user = userEvent.setup();
    const other = target("project", "p3", { label: "Sandbox", worker: role(choice(), checked) });
    const putModel = vi.fn(async () => ({}));
    await setup({}, { putModel }, models({ launchOverrides: { targets: [entry, other], problems: [] } }));
    expect(screen.getByText("1 of 2 configured")).toBeVisible();
    await openPicker(user, "Worker launches");
    await user.click(btn("Worker launches", "Specific model"));
    await user.selectOptions(sel("Worker launches", "Instance"), "codex-1");
    await user.click(within(sec("Worker launches")).getByRole("link", { name: "Override for Sandbox" }));
    expect(screen.getByRole("button", { name: /^Sandbox Project/ })).toHaveFocus();
    expect(sel("Worker launches", "Instance")).toHaveValue("codex-1");
    expect(putModel).not.toHaveBeenCalled();
  });

  it("keeps checked-in and profile choices read-only and validates required effort", async () => {
    const user = userEvent.setup();
    const putProjectModel = vi.fn(async () => view);
    await setup({}, { putProjectModel }, view);
    await expand(user);
    expect(ticket().getByText(/Checked in .*sonnet · .inspan.json/)).toBeVisible();
    expect(ticket().getByText(/Profile docs .*provider default/)).toBeVisible();
    expect(ticket().queryByText("Clear ticket")).toBeNull();
    await user.selectOptions(ticket().getByLabelText("Instance"), "codex-1");
    expect(ticket().getByText("Save ticket")).toBeDisabled();
    await user.selectOptions(ticket().getByLabelText("Effort"), "medium");
    await user.click(ticket().getByText("Save ticket"));
    expect(putProjectModel).toHaveBeenCalledWith("ticket", "p2", { mode: "model", provider: "codex-1", model: "gpt", effort: "medium" }, 1, "s1");
  });

  it("names the preview project and keeps a Worker draft when clearing Ticket changes repository casing", async () => {
    const user = userEvent.setup();
    const projects = [{ id: "p2", title: "widgets" }, { id: "p3", title: "widgets" }];
    const other = target("project", "p3", { label: "widgets · p3" });
    const ticketChoice = role(checked, choice({ mode: "pool", pool: "fast", source: "user repo override" }));
    const saved = target("repo", "Acme/Widgets", { projects, ticket: ticketChoice });
    const cleared = target("repo", "acme/widgets", { projects, ticket: role(checked) });
    const before = models({ launchOverrides: { targets: [entry, other, saved], problems: [] } });
    const after = models({ modelsRev: 2, launchOverrides: { targets: [entry, other, cleared], problems: [] } });
    const clearRepoModel = vi.fn(async () => after);
    const putRepoModel = vi.fn(async () => after);
    const { serve } = await setup({}, { clearRepoModel, putRepoModel }, before);
    await user.click(screen.getByText("Repository and project overrides"));
    const repo = screen.getByRole("button", { name: /^Acme\/Widgets/ });
    expect(repo).toHaveTextContent("Repository · Preview for widgets · p2");
    expect(screen.getByText(/Repository previews exclude project choices/)).toBeVisible();
    await user.click(repo);
    expect(screen.getByText(/Other worktrees can inherit different choices/)).toBeVisible();
    expect(ticket().getByText(/After clearing .*sonnet · .inspan.json/)).toBeVisible();
    const worker = () => within(screen.getByRole("group", { name: "Worker" }));
    await user.click(worker().getByRole("button", { name: "Pool" }));
    await user.selectOptions(worker().getByLabelText("Pool"), "mix");
    serve(after);
    await user.click(ticket().getByText("Clear ticket"));
    expect(clearRepoModel).toHaveBeenCalledExactlyOnceWith("ticket", "Acme/Widgets", 1, "s1");
    expect(worker().getByLabelText("Pool")).toHaveValue("mix");
    await user.click(worker().getByText("Save worker"));
    expect(putRepoModel).toHaveBeenCalledExactlyOnceWith("worker", "acme/widgets", { mode: "pool", pool: "mix" }, 2, "s1");
  });

  it("folds ASCII case only so an invalid repository key cannot share a valid row's state", async () => {
    const user = userEvent.setup();
    const targets = [target("repo", "acme/Kite"), target("repo", "acme/\u212Aite", { editable: false })];
    await setup({}, {}, models({ launchOverrides: { targets, problems: [] } }));
    await user.click(screen.getByText("Repository and project overrides"));
    const valid = screen.getByRole("button", { name: /^acme\/Kite/ });
    const invalid = screen.getByRole("button", { name: /^acme\/\u212Aite/ });
    await user.click(valid);
    expect(invalid).toHaveAttribute("aria-expanded", "false");
    await user.click(invalid);
    expect(valid).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByText("This target is read-only.")).toBeVisible();
  });

  it("keeps a draft on its original revision through refresh and requires a retry after 409", async () => {
    const user = userEvent.setup();
    const fresh = { ...view, modelsRev: 4, modelsSession: "s2" };
    const putProjectModel = vi.fn(async () => fresh).mockRejectedValueOnce(new ApiError("http", "stale", 409));
    const { store, serve } = await setup({}, { putProjectModel }, view);
    await expand(user);
    await user.click(ticket().getByRole("button", { name: "Pool" }));
    await user.selectOptions(ticket().getByLabelText("Pool"), "mix");
    serve(fresh);
    await act(() => store.refreshModels());
    await user.click(ticket().getByText("Save ticket"));
    expect(await screen.findByText(/changed since Settings loaded it/)).toBeVisible();
    expect(putProjectModel).toHaveBeenCalledExactlyOnceWith("ticket", "p2", { mode: "pool", pool: "mix" }, 1, "s1");
    await user.click(ticket().getByText("Save ticket"));
    expect(putProjectModel).toHaveBeenLastCalledWith("ticket", "p2", { mode: "pool", pool: "mix" }, 4, "s2");
  });

  it("restores the exact target and role after signing in and blocks an unavailable draft", async () => {
    stashPut("models:overrides", { open: entry.id, drafts: { "project:p2:ticket": { rev: 1, session: "s1", form: { mode: "pool", pool: "removed" } } } });
    await setup({ keep: true }, {}, view);
    expect(ticket().getByLabelText("Pool")).toHaveValue("removed");
    expect(ticket().getByText("Save ticket")).toBeDisabled();
    expect(screen.getByText(/Kept from before you signed in/)).toBeVisible();
  });

  it("stashes the unsaved role when authentication expires on write", async () => {
    const user = userEvent.setup();
    const putProjectModel = vi.fn(async () => { throw new ApiError("auth", "Sign in again", 401); });
    const first = await setup({ keep: true }, { putProjectModel }, view);
    await expand(user);
    await user.click(ticket().getByRole("button", { name: "Pool" }));
    await user.selectOptions(ticket().getByLabelText("Pool"), "mix");
    await user.click(ticket().getByText("Save ticket"));
    await waitFor(() => expect(first.store.getState().auth?.status).toBe(401));
    first.view.unmount();
    const retry = vi.fn(async () => view);
    await setup({ keep: true }, { putProjectModel: retry }, view);
    expect(ticket().getByLabelText("Pool")).toHaveValue("mix");
    expect(retry).not.toHaveBeenCalled();
    await user.click(ticket().getByText("Save ticket"));
    expect(retry).toHaveBeenCalledExactlyOnceWith("ticket", "p2", { mode: "pool", pool: "mix" }, 1, "s1");
  });

  it.each([false, true])("carries another draft forward only if its saved value was unchanged (changed=%s)", async (changed) => {
    const user = userEvent.setup();
    const other = choice({ mode: "pool", pool: "mix", source: "user project override" });
    const updated = { ...entry, worker: role(choice(), changed ? other : undefined) };
    const reply = models({ modelsRev: 2, launchOverrides: { targets: [updated], problems: [] } });
    const putProjectModel = vi.fn(async () => reply);
    const { serve } = await setup({}, { putProjectModel }, view);
    await expand(user);
    const worker = within(screen.getByRole("group", { name: "Worker" }));
    await user.click(worker.getByRole("button", { name: "Pool" }));
    serve(reply);
    await user.click(ticket().getByText("Save ticket"));
    await user.click(worker.getByText("Save worker"));
    expect(putProjectModel).toHaveBeenLastCalledWith("worker", "p2", { mode: "pool", pool: "fast" }, changed ? 1 : 2, "s1");
  });

  it("requires a deliberate replacement for a saved model list and never clears inherited choices", async () => {
    const list = { ...entry.ticket, saved: true, personal: [{ pool: "fast" }, { pool: "mix" }] };
    const user = userEvent.setup();
    await setup({}, {}, models({ launchOverrides: { targets: [{ ...entry, ticket: list }, target("repo", "acme/widgets")], problems: [] } }));
    await expand(user);
    expect(ticket().getByText("Replace ticket list")).toBeDisabled();
    await user.click(ticket().getByRole("button", { name: "Pool" }));
    expect(ticket().getByText("Replace ticket list")).toBeEnabled();
    expect(ticket().getByText("Clear ticket list")).toBeEnabled();
    expect(screen.queryByText("Clear worker")).toBeNull();
  });

  it("shows direct reserve warnings on the row and in the editor without blocking saves", async () => {
    const user = userEvent.setup();
    const low = choice({ ...checked, source: "user project override", status: "reserve", reserve: 10, usageLeft: 6, reason: "inside its 10% reserve with 6% left" });
    const pool = choice({ ...low, mode: "pool", pool: "fast" });
    const project = target("project", "p2", { label: entry.label, ticket: role(choice(), low), worker: role(choice(), pool) });
    const repo = target("repo", "acme/widgets", { ticket: role(choice({ ...low, error: "Model unavailable" })) });
    await setup({}, {}, models({
      launchOverrides: { targets: [project, repo], problems: [] },
    }));
    await user.click(screen.getByText("Repository and project overrides"));
    const row = screen.getByRole("button", { name: /widgets · p2/ });
    expect(within(row).getByText("At reserve")).toBeVisible();
    expect(screen.getByRole("button", { name: /^acme\/widgets/ })).not.toHaveTextContent("At reserve");
    await user.click(row);
    const warning = ticket().getByText("At reserve: 6% left, 10% reserve");
    expect(warning.querySelector('[data-status="reserve"]')).toBeInTheDocument();
    expect(ticket().getByText("Save ticket")).toBeEnabled();
    expect(screen.getByRole("group", { name: "Worker" })).not.toHaveTextContent("At reserve");
    expect(sec("Ticket launches")).not.toHaveTextContent("user project override");
  });

  it("uses the server's reserve reason when the instance has no usage entry in the global pickers", async () => {
    const user = userEvent.setup();
    const low = choice({ ...checked, status: "reserve", reason: "inside its 10% reserve with 5% left" });
    const repo = target("repo", "acme/widgets", { ticket: role(low) });
    await setup({}, {}, models({ launchOverrides: { targets: [repo], problems: [] } }));
    expect(screen.getByText("Repository and project overrides").closest("summary")).not.toHaveTextContent("Needs attention");
    await user.click(screen.getByText("Repository and project overrides"));
    await user.click(screen.getByRole("button", { name: /^acme\/widgets/ }));
    expect(ticket().getByText(/inside its 10% reserve with 5% left/)).toBeVisible();
  });

  it("keeps both override lists read-only in the models-only dialog", async () => {
    const worker = { projectId: "p2", title: "Tools", source: "user project override", mode: "pool", pool: "mix" };
    await setup({ full: false }, {}, { ...view, workerRepoOverrides: [worker] });
    expect(screen.queryByText(/Repository and project overrides/)).toBeNull();
    expect(sec("Ticket launches")).toHaveTextContent("widgets (acme/widgets): repo sets Codex · gpt");
    expect(sec("Worker launches")).toHaveTextContent("Tools: user project override sets pool mix");
    expect(screen.queryByRole("button", { name: "Save ticket" })).toBeNull();
  });
});
