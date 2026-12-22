import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import type { SettingsView } from "../api/generated/SettingsView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { renderWithStore } from "../shell/harness";
import { boardState } from "../test/fixtures";
import { SettingsDialog } from "./SettingsDialog";
import { SettingsProvider, useSettings } from "./SettingsProvider";

const MODELS = {
  modelsRev: 1,
  modelsSession: "s1",
  instanceLabels: { "claude-1": "Claude" },
  providers: [{ id: "claude-1", models: [{ id: "opus", efforts: ["low", "high"] }] }],
  pools: [],
  ticket: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
  worker: null,
  ask: { mode: "model", instanceId: "claude-1", model: "opus", effort: "high", source: "default" },
};

const VIEW: SettingsView = {
  path: "/home/me/.config/inspan/config.json",
  revision: "r1",
  file: { board: { feed: 150 } },
  values: {},
  defaults: { board: { feed: 200 } },
  running: {},
  restart: [],
  errors: [],
};

function workflow(review: string): JsonValue {
  return {
    configPath: VIEW.path,
    slots: {
      review: { set: true, value: review, line: `review: ${review} [user]` },
      passes: { set: false, value: [], line: "passes: none" },
      credentials: { set: false, value: [], line: "credentials: none" },
      delivery: { set: false, value: "merge", line: "delivery: merge" },
    },
    skills: [{ name: "code-review" }, { name: "sol-loop" }],
    repoOverrides: [],
  };
}

function Opener() {
  const s = useSettings();
  return (
    <button type="button" onClick={(e) => s.show(null, e.currentTarget)}>
      Open settings
    </button>
  );
}

function setup(api: Partial<BoardApi>, loopback = true) {
  const out = renderWithStore(
    <SettingsProvider loopback={loopback}>
      <Opener />
      <SettingsDialog />
    </SettingsProvider>,
    { api: { models: vi.fn(async () => MODELS), settings: vi.fn(async () => VIEW), workflow: vi.fn(async () => workflow("code-review")), ...api } },
  );
  return out;
}

const dialog = () => screen.getByRole("dialog", { name: "Settings", hidden: true });
const region = (name: string) => within(dialog()).getByRole("region", { name });

async function reopen(user: ReturnType<typeof userEvent.setup>) {
  await user.click(within(dialog()).getByRole("button", { name: "Close" }));
  await user.click(screen.getByRole("button", { name: "Open settings" }));
}

describe("Settings across opens and access changes", () => {
  it("moves focus to a search hit when the workflow finishes loading", async () => {
    const user = userEvent.setup();
    let grant!: (v: JsonValue) => void;
    const get = vi.fn(() => new Promise<JsonValue>((r) => (grant = r)));
    setup({ workflow: get });
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.type(screen.getByRole("combobox", { name: "Search settings" }), "delivery{Enter}");
    expect(get).toHaveBeenCalledTimes(1);
    await act(async () => grant(workflow("code-review")));
    await waitFor(() => expect(within(region("Delivery")).getByRole("heading", { name: "Delivery" })).toHaveFocus());
  });

  it("keeps a model picker edit when a remote owner's access check lands", async () => {
    const user = userEvent.setup();
    let grant!: (v: SettingsView) => void;
    const settings = vi.fn(() => new Promise<SettingsView>((r) => (grant = r)));
    const { sources } = setup({ settings }, false);
    await act(async () => sources.last().emit("state", boardState()));
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    expect(dialog()).toHaveClass("models-only");
    await user.click(await within(region("Ticket launches")).findByRole("button", { name: "Change" }));
    const effort = await within(region("Ticket launches")).findByRole("combobox", { name: "Effort" });
    await waitFor(() => expect(effort).not.toBeDisabled());
    await user.selectOptions(effort, "low");
    await act(async () => grant(VIEW));
    await waitFor(() => expect(dialog()).not.toHaveClass("models-only"));
    expect(within(region("Ticket launches")).getByRole("combobox", { name: "Effort" })).toHaveValue("low");
  });

  it("keeps the service settings locked for an ask save that began before full access", async () => {
    const user = userEvent.setup();
    let grant!: (v: SettingsView) => void;
    const settings = vi.fn().mockImplementationOnce(() => new Promise<SettingsView>((r) => (grant = r))).mockResolvedValue(VIEW);
    let done!: (v: JsonValue) => void;
    const putModel = vi.fn(() => new Promise<JsonValue>((r) => (done = r)));
    const { sources } = setup({ settings, putModel }, false);
    await act(async () => sources.last().emit("state", boardState()));
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(await within(region("Ask box")).findByRole("button", { name: "Change" }));
    const save = await within(region("Ask box")).findByRole("button", { name: "Save ask model" });
    await waitFor(() => expect(save).toBeEnabled());
    await user.click(save);
    await act(async () => grant(VIEW));
    await waitFor(() => expect(dialog()).not.toHaveClass("models-only"));
    await user.click(within(dialog()).getByRole("tab", { name: "Board" }));
    const feed = () => within(dialog()).getByRole("spinbutton", { name: "Activity feed", hidden: true });
    await waitFor(() => expect(feed().closest("[inert]")).not.toBeNull());
    expect(within(dialog()).getByText("Saving the ask model. You can edit the other settings when it finishes.")).toBeInTheDocument();
    await act(async () => done({ ...MODELS, ask: { ...MODELS.ask, source: "user" } }));
    await waitFor(() => expect(feed().closest("[inert]")).toBeNull());
  });

  it("keeps a model save in flight across close and reopen", async () => {
    const user = userEvent.setup();
    let done!: (v: JsonValue) => void;
    const putModel = vi.fn(() => new Promise<JsonValue>((r) => (done = r)));
    setup({ putModel });
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Launches" }));
    await user.click(await within(region("Ticket launches")).findByRole("button", { name: "Change" }));
    const save = await within(region("Ticket launches")).findByRole("button", { name: "Save ticket model" });
    await waitFor(() => expect(save).toBeEnabled());
    await user.click(save);
    await reopen(user);
    expect(within(region("Ticket launches")).getByRole("button", { name: "Save ticket model" })).toBeDisabled();
    await act(async () => done({ ...MODELS, ticket: { ...MODELS.ticket, source: "user" } }));
    expect(within(region("Ticket launches")).getByRole("button", { name: "Save ticket model" })).toBeEnabled();
    expect(putModel).toHaveBeenCalledTimes(1);
  });

  it("shows a workflow save that finished while Settings was closed", async () => {
    const user = userEvent.setup();
    let done!: (v: JsonValue) => void;
    const putWorkflowSlot = vi.fn(() => new Promise<JsonValue>((r) => (done = r)));
    const reads = [workflow("code-review")];
    const read = vi.fn(async () => reads.shift() ?? workflow("sol-loop"));
    setup({ putWorkflowSlot, workflow: read });
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const reviewer = await within(region("Review")).findByRole("combobox", { name: "Review skill" });
    await user.selectOptions(reviewer, "sol-loop");
    await user.click(within(region("Review")).getByRole("button", { name: "Save review" }));
    await reopen(user);
    expect(within(region("Review")).getByRole("button", { name: "Save review" })).toBeDisabled();
    await act(async () => done(workflow("sol-loop")));
    await waitFor(() => expect(within(region("Review")).getByText("Saved.")).toBeInTheDocument());
    expect(within(region("Review")).getByRole("combobox", { name: "Review skill" })).toHaveValue("sol-loop");
    expect(within(region("Review")).getByText("sol-loop · user config")).toBeInTheDocument();
    expect(putWorkflowSlot).toHaveBeenCalledTimes(1);
  });

  it("asks before the page unloads with unsaved service settings", async () => {
    const user = userEvent.setup();
    setup({});
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(await within(dialog()).findByRole("tab", { name: "Board" }));
    const clean = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(clean);
    expect(clean.defaultPrevented).toBe(false);
    const feed = await within(dialog()).findByRole("spinbutton", { name: "Activity feed" });
    await user.clear(feed);
    await user.type(feed, "90");
    const dirty = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(dirty);
    expect(dirty.defaultPrevented).toBe(true);
  });
});
