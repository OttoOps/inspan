import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { SettingsView } from "../api/generated/SettingsView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { renderWithStore } from "../shell/harness";
import { useBoard } from "../store/react";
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

const WORKFLOW: JsonValue = {
  configPath: VIEW.path,
  slots: {
    review: { set: true, value: "code-review", line: "review: code-review [user]" },
    passes: { set: false, value: [], line: "passes: none" },
    credentials: { set: false, value: [], line: "credentials: none" },
    delivery: { set: false, value: "merge", line: "delivery: merge" },
  },
  skills: [{ name: "code-review" }, { name: "sol-loop" }],
  repoOverrides: [],
};

function Opener() {
  const s = useSettings();
  return (
    <button type="button" onClick={(e) => s.show(null, e.currentTarget)}>
      Open settings
    </button>
  );
}

function Board() {
  const auth = useBoard((s) => s.auth);
  if (auth) return <h1>Session expired or revoked</h1>;
  return (
    <>
      <Opener />
      <SettingsDialog />
    </>
  );
}

function load(api: Partial<BoardApi> = {}) {
  return renderWithStore(
    <SettingsProvider loopback>
      <Board />
    </SettingsProvider>,
    { api: { models: vi.fn(async () => MODELS), settings: vi.fn(async () => VIEW), workflow: vi.fn(async () => WORKFLOW), ...api } },
  );
}

const dialog = () => screen.getByRole("dialog", { name: "Settings", hidden: true });
const region = (name: string) => within(dialog()).getByRole("region", { name });
const refused = () => new ApiError("auth", "pairing session required", 401, { error: "pairing session required", auth: { kind: "pairing", reason: "expired", pairingUrl: "/pair" } });

async function signOut(store: ReturnType<typeof load>["store"]) {
  vi.mocked(store.layoutClient.list).mockRejectedValueOnce(refused());
  await act(async () => store.refreshLayouts());
  expect(screen.getByRole("heading", { level: 1, name: "Session expired or revoked" })).toBeInTheDocument();
  cleanup();
}

describe("Settings drafts across a refused session", () => {
  afterEach(() => sessionStorage.clear());

  it("brings back service, workflow and model edits after the sign-in round trip", async () => {
    const user = userEvent.setup();
    const first = load();
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    const effort = await within(region("Ticket launches")).findByRole("combobox", { name: "Effort" });
    await waitFor(() => expect(effort).not.toBeDisabled());
    await user.selectOptions(effort, "low");
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    await user.selectOptions(await within(region("Review")).findByRole("combobox", { name: "Reviewer" }), "sol-loop");
    await user.click(within(dialog()).getByRole("tab", { name: "Board" }));
    const feed = await within(dialog()).findByRole("spinbutton", { name: "Activity feed" });
    await user.clear(feed);
    await user.type(feed, "90");
    await user.tab();
    await signOut(first.store);

    const again = load();
    await again.emit();
    await waitFor(() => expect(within(dialog()).getByRole("spinbutton", { name: "Activity feed" })).toHaveValue(90));
    expect(within(dialog()).getByRole("tab", { name: "Board" })).toHaveAttribute("aria-selected", "true");
    expect(document.getElementById("settings-status")).toHaveTextContent("Your unsaved changes from before you signed in are back.");
    await user.click(within(dialog()).getByRole("tab", { name: "Launches" }));
    expect(within(region("Ticket launches")).getByRole("combobox", { name: "Effort" })).toHaveValue("low");
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    expect(await within(region("Review")).findByRole("combobox", { name: "Reviewer" })).toHaveValue("sol-loop");
    expect(Object.keys(sessionStorage)).toEqual([]);

    await user.click(within(dialog()).getByRole("button", { name: "Discard changes" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Board" }));
    expect(within(dialog()).getByRole("spinbutton", { name: "Activity feed" })).toHaveValue(150);
  });

  it("brings back an open repository override editor after the sign-in round trip", async () => {
    const user = userEvent.setup();
    const workflow = vi.fn(async () => ({ ...(WORKFLOW as object), modelsRev: 1, modelsSession: "s1", repoChoices: [{ key: "acme/gadgets", title: null, kind: "ticket" }] }) as JsonValue);
    const first = load({ workflow });
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const fold = () => within(region("Passes")).getByText(/^Per-repo overrides/).closest("details") as HTMLElement;
    await user.click(within(fold()).getByRole("button", { name: "Add override" }));
    const editor = within(fold()).getByRole("group", { name: "Add a repository override" });
    await user.selectOptions(within(editor).getByRole("combobox", { name: "Pass to add" }), "sol-loop");
    await user.click(within(editor).getByRole("button", { name: "Add pass" }));
    await signOut(first.store);

    const again = load({ workflow });
    await again.emit();
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const back = await within(fold()).findByRole("group", { name: "Add a repository override" });
    expect(within(back).getByRole("combobox", { name: "Repository" })).toHaveValue("acme/gadgets");
    expect(within(back).getByText("sol-loop")).toBeInTheDocument();
  });

  it("keeps no repository override editor from a closed dialog", async () => {
    const user = userEvent.setup();
    const workflow = vi.fn(async () => ({ ...(WORKFLOW as object), modelsRev: 1, modelsSession: "s1", repoChoices: [{ key: "acme/gadgets", title: null, kind: "ticket" }] }) as JsonValue);
    const first = load({ workflow });
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const fold = within(region("Passes")).getByText(/^Per-repo overrides/).closest("details") as HTMLElement;
    await user.click(within(fold).getByRole("button", { name: "Add override" }));
    await user.click(within(dialog()).getByRole("button", { name: "Close" }));
    await signOut(first.store);
    expect(Object.keys(sessionStorage).filter((k) => k.includes("workflow-rov"))).toEqual([]);
  });

  it("reopens a clean dialog with nothing to restore and keeps nothing for a closed one", async () => {
    const user = userEvent.setup();
    const first = load();
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(await within(dialog()).findByRole("tab", { name: "Board" }));
    await within(dialog()).findByRole("spinbutton", { name: "Activity feed" });
    await signOut(first.store);
    expect(Object.keys(sessionStorage)).toEqual(["inspan:v2:settings:dialog"]);

    const second = load();
    await second.emit();
    expect(document.getElementById("settings-dlg")).toHaveAttribute("open");
    const effort = await within(region("Ticket launches")).findByRole("combobox", { name: "Effort" });
    await waitFor(() => expect(effort).not.toBeDisabled());
    expect(document.getElementById("settings-status")).toBeEmptyDOMElement();
    await user.selectOptions(effort, "low");
    await user.click(within(dialog()).getByRole("button", { name: "Close" }));
    await signOut(second.store);
    expect(Object.keys(sessionStorage)).toEqual([]);

    const third = load();
    await third.emit();
    expect(document.getElementById("settings-dlg")).not.toHaveAttribute("open");
  });
});
