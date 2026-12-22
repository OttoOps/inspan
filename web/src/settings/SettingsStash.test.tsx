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
    await user.click(within(dialog()).getByRole("tab", { name: "Launches" }));
    await user.click(await within(region("Ticket launches")).findByRole("button", { name: "Change" }));
    const effort = await within(region("Ticket launches")).findByRole("combobox", { name: "Effort" });
    await waitFor(() => expect(effort).not.toBeDisabled());
    await user.selectOptions(effort, "low");
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    await user.selectOptions(await within(region("Review")).findByRole("combobox", { name: "Review skill" }), "sol-loop");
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
    expect(await within(region("Review")).findByRole("combobox", { name: "Review skill" })).toHaveValue("sol-loop");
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
    await user.click(within(dialog()).getByRole("tab", { name: "Launches" }));
    await user.click(await within(region("Ticket launches")).findByRole("button", { name: "Change" }));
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

  it("brings back open tier and role editors across sign-in and drops secret-looking drafts", async () => {
    const user = userEvent.setup();
    const withRoles = {
      ...(WORKFLOW as object),
      modelsRev: 2,
      modelsSession: "s1",
      tiers: [
        {
          name: "senior",
          builtin: true,
          set: false,
          editable: true,
          value: null,
          default: { model: "opus", effort: "high" },
          defaultLine: "opus effort high",
          source: "built-in tier",
          target: "opus effort high",
          line: "opus effort high",
          problems: [],
        },
      ],
      tiersProblems: [],
      roles: [
        {
          projectId: "p1",
          title: "Widgets",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "design",
              description: "Architect",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              binding: null,
              source: "built-in tier",
              via: "tiers.senior",
              target: "opus effort high",
              line: "",
              info: [],
              problems: [],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
      ],
    } as JsonValue;
    const workflow = vi.fn(async () => withRoles);
    const first = load({ workflow });
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));

    // Open a custom tier draft and a role binding draft.
    const tiers = await within(dialog()).findByRole("region", { name: "Tiers" });
    await user.click(within(tiers).getByRole("button", { name: "Add tier" }));
    const tierEd = within(tiers).getByRole("group", { name: "Add a custom tier" });
    await user.type(within(tierEd).getByRole("textbox", { name: "Tier name" }), "deep");

    const roles = within(dialog()).getByRole("region", { name: "Roles" });
    await user.click(within(roles).getByRole("button", { name: "Bind role design for acme/widgets" }));
    const roleEd = within(roles).getByRole("group", { name: "Edit role design for acme/widgets" });
    await user.click(within(roleEd).getByRole("button", { name: "Tier" }));

    await signOut(first.store);

    const again = load({ workflow });
    await again.emit();
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const tierBack = await within(within(dialog()).getByRole("region", { name: "Tiers" })).findByRole("group", { name: "Add a custom tier" });
    expect(within(tierBack).getByRole("textbox", { name: "Tier name" })).toHaveValue("deep");
    expect(tierBack).toHaveTextContent("Unsaved. Kept from before you signed in.");

    const roleBack = within(within(dialog()).getByRole("region", { name: "Roles" })).getByRole("group", { name: "Edit role design for acme/widgets" });
    expect(within(roleBack).getByRole("button", { name: "Tier" })).toHaveAttribute("aria-pressed", "true");
    expect(roleBack).toHaveTextContent("Unsaved. Kept from before you signed in.");

    // A secret-looking tier name is not stashed across sign-in.
    await user.clear(within(tierBack).getByRole("textbox", { name: "Tier name" }));
    await user.type(within(tierBack).getByRole("textbox", { name: "Tier name" }), "ghp_abcdefghijklmnop");
    await signOut(again.store);
    expect(sessionStorage.getItem("inspan:v2:settings:workflow-tiers")).toBe('{"held":true}');

    const third = load({ workflow });
    await third.emit();
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    expect(await within(within(dialog()).getByRole("region", { name: "Tiers" })).findByText(/not kept: it may hold a secret/)).toBeInTheDocument();

    // A restored role draft whose row disappeared before sign-in stays visible for recovery with Save disabled.
    sessionStorage.setItem(
      "inspan:v2:settings:workflow-roles",
      JSON.stringify({
        ed: {
          projectId: "p-gone",
          isUnused: false,
          repo: "acme/gone",
          role: "design",
          draft: { mode: "tier", single: { mode: "model", provider: "", model: "", effort: "", pool: "" }, tier: "senior", list: [] },
          msg: null,
          rowErr: {},
          busy: false,
          rev: 2,
          session: "s1",
          touched: true,
        },
      }),
    );
    cleanup();
    const fourth = load({ workflow });
    await fourth.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const detached = await within(within(dialog()).getByRole("region", { name: "Roles" })).findByRole("group", { name: "Edit role design for acme/gone" });
    expect(detached).toHaveTextContent(/no longer listed in the current projects/);
    expect(within(detached).getByRole("button", { name: "Save role binding" })).toBeDisabled();
  });

  it("prompts before discarding open tier or role drafts on Escape and keeps declared-role drafts detached under projectsError", async () => {
    const user = userEvent.setup();
    const withRoles = {
      ...(WORKFLOW as object),
      modelsRev: 2,
      modelsSession: "s1",
      tiers: [
        {
          name: "senior",
          builtin: true,
          set: false,
          editable: true,
          value: null,
          default: { model: "opus", effort: "high" },
          defaultLine: "opus effort high",
          source: "built-in tier",
          target: "opus effort high",
          line: "opus effort high",
          problems: [],
        },
      ],
      tiersProblems: [],
      roles: [
        {
          projectId: "p1",
          title: "Widgets",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "design",
              description: "Architect",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              set: true,
              binding: { tier: "senior" },
              source: "built-in tier",
              via: "tiers.senior",
              target: "opus effort high",
              line: "",
              info: [],
              problems: [],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
      ],
    } as JsonValue;
    const workflow = vi.fn(async () => withRoles);
    const first = load({ workflow });
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));

    // S3: Typing a tier draft and pressing Escape prompts before discarding.
    const tiers = await within(dialog()).findByRole("region", { name: "Tiers" });
    await user.click(within(tiers).getByRole("button", { name: "Add tier" }));
    const tierEd = within(tiers).getByRole("group", { name: "Add a custom tier" });
    await user.type(within(tierEd).getByRole("textbox", { name: "Tier name" }), "deep");

    await user.keyboard("{Escape}");
    expect(within(dialog()).getByText("Discard your unsaved changes?")).toBeVisible();
    await user.click(within(dialog()).getByRole("button", { name: "Keep editing" }));
    expect(within(tierEd).getByRole("textbox", { name: "Tier name" })).toHaveValue("deep");

    await user.keyboard("{Escape}");
    await user.click(within(dialog()).getByRole("button", { name: "Discard and close" }));
    expect(document.getElementById("settings-dlg")).not.toHaveAttribute("open");

    // Reopening starts clean with no leftover tier editor.
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    expect(within(within(dialog()).getByRole("region", { name: "Tiers" })).queryByRole("group", { name: "Add a custom tier" })).toBeNull();

    // S4: A declared-role draft restored when projectsError is set stays detached even when a saved-only row matches.
    const roles = within(dialog()).getByRole("region", { name: "Roles" });
    await user.click(within(roles).getByRole("button", { name: "Edit role design for acme/widgets" }));
    await signOut(first.store);

    const savedOnlyWithError = {
      ...(WORKFLOW as object),
      modelsRev: 2,
      modelsSession: "s1",
      projectsError: "T3 offline",
      tiers: [],
      tiersProblems: [],
      roles: [
        {
          projectId: null,
          title: null,
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: null,
          roles: [],
          unusedBindings: [{ role: "design", editable: true, unused: false, binding: { tier: "senior" }, warning: null, problems: [] }],
          problems: [],
        },
      ],
    } as JsonValue;
    const second = load({ workflow: vi.fn(async () => savedOnlyWithError) });
    await second.emit();
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));
    const detached = await within(within(dialog()).getByRole("region", { name: "Roles" })).findByRole("group", {
      name: "Edit role design for acme/widgets",
    });
    expect(detached).toHaveTextContent(/T3 projects could not load/);
    expect(within(detached).getByRole("button", { name: "Save role binding" })).toBeDisabled();
  });

  it("defers closing Settings while a tier save is in flight (S14)", async () => {
    const user = userEvent.setup();
    let resolvePut!: (v: JsonValue) => void;
    const pendingPut = new Promise<JsonValue>((res) => {
      resolvePut = res;
    });
    const withTiers = {
      ...(WORKFLOW as object),
      modelsRev: 2,
      modelsSession: "s1",
      tiers: [
        {
          name: "senior",
          builtin: true,
          set: false,
          editable: true,
          value: null,
          default: { model: "opus", effort: "high" },
          defaultLine: "opus effort high",
          source: "built-in tier",
          target: "opus effort high",
          line: "opus effort high",
          problems: [],
        },
      ],
      tiersProblems: [],
      roles: [],
    } as JsonValue;
    const putWorkflowTier = vi.fn(() => pendingPut);
    const first = load({ workflow: vi.fn(async () => withTiers), putWorkflowTier });
    await first.emit();
    await user.click(screen.getByRole("button", { name: "Open settings" }));
    await user.click(within(dialog()).getByRole("tab", { name: "Workflow" }));

    const tiers = await within(dialog()).findByRole("region", { name: "Tiers" });
    await user.click(within(tiers).getByRole("button", { name: "Override tier senior" }));
    const ed = within(tiers).getByRole("group", { name: "Override tier senior" });
    await user.click(within(ed).getByRole("button", { name: "Save tier" }));
    expect(putWorkflowTier).toHaveBeenCalledTimes(1);

    // While the tier PUT is in flight, Escape and Close do not close Settings or open Discard.
    await user.keyboard("{Escape}");
    expect(document.getElementById("settings-dlg")).toHaveAttribute("open");
    expect(within(dialog()).queryByText("Discard your unsaved changes?")).not.toBeVisible();
    await user.click(within(dialog()).getByRole("button", { name: "Close" }));
    expect(document.getElementById("settings-dlg")).toHaveAttribute("open");

    // Once the save finishes, Settings can close normally.
    await act(async () => {
      resolvePut({ ...(withTiers as object), modelsRev: 3 });
    });
    await waitFor(() => expect(within(tiers).queryByRole("group", { name: "Override tier senior" })).toBeNull());
    await user.keyboard("{Escape}");
    expect(document.getElementById("settings-dlg")).not.toHaveAttribute("open");
  });
});
