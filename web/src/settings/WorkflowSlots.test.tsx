import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { renderWithStore } from "../shell/harness";
import { WorkflowSlots } from "./WorkflowSlots";

type Json = { [key in string]: JsonValue };

function view(over: Json = {}, slots: Json = {}): Json {
  return {
    configPath: "/cfg/inspan/config.json",
    configError: null,
    configProblems: [],
    slots: {
      review: { set: true, value: "code-review", line: "review: code-review [user]" },
      passes: { set: false, value: null, line: "passes: none [default]" },
      credentials: { set: false, value: null, line: "credentials: none [default]" },
      delivery: { set: false, value: null, line: "delivery: merge [default]", form: "mode" },
      ...slots,
    },
    skills: [{ name: "aws-sso-login" }, { name: "code-review" }, { name: "deploy" }, { name: "no-comments" }],
    repoOverrides: [{ slot: "review", source: ".inspan.json", title: "inspan", repo: "o/inspan", line: "review: sol-loop [.inspan.json]" }],
    projectsError: null,
    modelsRev: 1,
    modelsSession: "s1",
    ...over,
  };
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function Toggle({ start }: { start: boolean }) {
  const [on, setOn] = useState(start);
  const [opened, setOpened] = useState(0);
  return (
    <>
      <button type="button" onClick={() => setOn((v) => !v)}>
        Toggle workflow
      </button>
      <button type="button" onClick={() => setOpened((n) => n + 1)}>
        Reopen workflow
      </button>
      <WorkflowSlots active={on} opened={opened} />
    </>
  );
}

async function setup(api: Partial<BoardApi> = {}, start = true) {
  const user = userEvent.setup();
  const out = renderWithStore(<Toggle start={start} />, { api: { workflow: vi.fn(async () => view()), ...api } });
  if (start) await user.click(await screen.findByRole("button", { name: "Expand all" }));
  return { user, ...out };
}

const section = (name: string) => screen.getByRole("region", { name });

function readOnlyRow(li: HTMLElement): string[] {
  expect(within(li).queryByRole("button")).toBeNull();
  const text = (sel: string) => li.querySelector(sel)?.textContent?.trim() ?? "";
  const name = li.querySelector(".wf-name")?.firstChild?.textContent ?? "";
  return [name, text(".wf-rov-where"), text(".wf-rov-src"), text(".wf-rov-val")];
}

describe("WorkflowSlots", () => {
  it("loads and renders the four slots with current values, help and overrides", async () => {
    await setup();
    expect(screen.getByText("/cfg/inspan/config.json", { selector: "code" })).toBeInTheDocument();
    for (const name of ["Review", "Passes", "Credential renewal", "Delivery"]) expect(section(name)).toBeInTheDocument();
    const review = section("Review");
    expect(within(review).getByText("code-review · user config")).toBeInTheDocument();
    expect(within(review).getByText(/Changing or restoring the skill removes its saved arguments/)).toBeInTheDocument();
    expect(within(review).getByRole("combobox", { name: "Review skill" })).toHaveValue("code-review");
    expect(within(review).getByText("Per-repo overrides (1)")).toBeInTheDocument();
    expect(readOnlyRow(within(review).getByRole("listitem"))).toEqual(["inspan", "o/inspan", ".inspan.json (read-only)", "sol-loop [.inspan.json]"]);
    expect(within(section("Passes")).getByText("No passes. Save the empty list to turn them off.")).toBeInTheDocument();
    expect(within(section("Passes")).getByRole("button", { name: "Restore default" })).toBeDisabled();
    expect(within(section("Delivery")).getByRole("combobox", { name: "Mode" })).toHaveValue("merge");
  });

  it("saves the reviewer as none", async () => {
    const put = vi.fn(async () => view({}, { review: { set: true, value: null, line: "review: none [user]" } }));
    const { user } = await setup({ putWorkflowSlot: put });
    await user.selectOptions(screen.getByRole("combobox", { name: "Review skill" }), "None: no review before the PR opens");
    await user.click(screen.getByRole("button", { name: "Save review" }));
    expect(put).toHaveBeenCalledWith("review", null);
    const review = section("Review");
    expect(within(review).getByRole("status")).toHaveTextContent("Saved.");
    expect(within(review).getByText("Off · user config")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText("Review saved: none [user].")).toBeInTheDocument());
  });

  it("adds and orders passes, then saves the list", async () => {
    const put = vi.fn(async () => view());
    const { user } = await setup({ putWorkflowSlot: put });
    const passes = section("Passes");
    const add = within(passes).getByRole("button", { name: "Add pass" });
    expect(add).toBeDisabled();
    await user.selectOptions(within(passes).getByRole("combobox", { name: "Pass to add" }), "no-comments");
    await user.click(add);
    await user.selectOptions(within(passes).getByRole("combobox", { name: "Pass to add" }), "deploy");
    await user.click(add);
    await user.click(within(passes).getByRole("button", { name: "Move deploy up" }));
    expect(within(passes).getByRole("button", { name: "Move deploy up" })).toBeDisabled();
    await user.click(within(passes).getByRole("button", { name: "Save passes" }));
    expect(put).toHaveBeenCalledWith("passes", ["deploy", "no-comments"]);
  });

  it("saves credential rows only once each has a pattern and a skill", async () => {
    const put = vi.fn(async () => view());
    const { user } = await setup({ putWorkflowSlot: put });
    const creds = section("Credential renewal");
    await user.click(within(creds).getByRole("button", { name: "Add row" }));
    const save = within(creds).getByRole("button", { name: "Save credential renewal" });
    expect(save).toBeDisabled();
    await user.type(within(creds).getByRole("textbox", { name: "Pattern 1" }), "ExpiredToken");
    await user.selectOptions(within(creds).getByRole("combobox", { name: "Renewal skill 1" }), "aws-sso-login");
    expect(save).toBeEnabled();
    await user.click(save);
    expect(put).toHaveBeenCalledWith("credentials", [{ match: "ExpiredToken", skill: "aws-sso-login" }]);
  });

  it("saves tag-deploy delivery with its deploy skill", async () => {
    const put = vi.fn(async () => view());
    const { user } = await setup({ putWorkflowSlot: put });
    const del = section("Delivery");
    await user.selectOptions(within(del).getByRole("combobox", { name: "Mode" }), "tag-deploy");
    const save = within(del).getByRole("button", { name: "Save delivery" });
    expect(save).toBeDisabled();
    await user.selectOptions(within(del).getByRole("combobox", { name: "Deploy skill" }), "deploy");
    await user.click(save);
    expect(put).toHaveBeenCalledWith("delivery", { mode: "tag-deploy", skill: "deploy" });
  });

  it("blocks Save on invalid delivery JSON and saves the parsed block", async () => {
    const put = vi.fn(async () => view());
    const { user } = await setup({ putWorkflowSlot: put });
    const del = section("Delivery");
    await user.click(within(del).getByRole("button", { name: "Steps (JSON)" }));
    expect(within(del).getByRole("button", { name: "Steps (JSON)" })).toHaveAttribute("aria-pressed", "true");
    const box = within(del).getByRole("textbox", { name: "The delivery block" });
    expect(JSON.parse((box as HTMLTextAreaElement).value)).toEqual({ steps: [{ id: "merge", kind: "builtin", gate: "always", scope: "pr" }], closeAfter: "ticket" });
    await user.clear(box);
    await user.type(box, "{{");
    expect(box).toHaveAttribute("aria-invalid", "true");
    expect(box).toHaveAccessibleDescription(/^Not valid JSON: /);
    expect(within(del).getByRole("button", { name: "Save delivery" })).toBeDisabled();
    await user.clear(box);
    await user.type(box, "[[]");
    expect(box).toHaveAccessibleDescription("The delivery block must be a JSON object.");
    await user.clear(box);
    await user.type(box, '{{"steps":[[]}');
    expect(box).not.toHaveAttribute("aria-invalid");
    await user.click(within(del).getByRole("button", { name: "Save delivery" }));
    expect(put).toHaveBeenCalledWith("delivery", { steps: [] });
  });

  it("clears a slot back to the inherited value", async () => {
    const clear = vi.fn(async () => view({}, { review: { set: false, value: null, line: "review: code-review [default]" } }));
    const { user } = await setup({ clearWorkflowSlot: clear });
    const review = section("Review");
    await user.click(within(review).getByRole("button", { name: "Restore default" }));
    expect(clear).toHaveBeenCalledWith("review");
    expect(within(review).getByRole("status")).toHaveTextContent("Cleared.");
    expect(within(review).getByText("code-review · default")).toBeInTheDocument();
    expect(within(review).getByRole("button", { name: "Restore default" })).toBeDisabled();
    expect(within(review).getByRole("combobox", { name: "Review skill" })).toHaveValue("");
  });

  it("shows a credential field error on its row", async () => {
    const message = "workflow config invalid: config.json.credentials[1].match: regex parse error";
    const put = vi.fn(async () => {
      throw new ApiError("http", message, 422, { error: message });
    });
    const { user } = await setup(
      { putWorkflowSlot: put, workflow: vi.fn(async () => view({}, { credentials: { set: true, value: [{ match: "a", skill: "deploy" }, { match: "(", skill: "deploy" }], line: "" } })) },
    );
    const creds = section("Credential renewal");
    await user.click(within(creds).getByRole("button", { name: "Save credential renewal" }));
    const second = within(creds).getByRole("textbox", { name: "Pattern 2" });
    expect(second).toHaveAttribute("aria-invalid", "true");
    expect(second).toHaveAccessibleDescription("regex parse error");
    expect(within(creds).getByRole("textbox", { name: "Pattern 1" })).not.toHaveAttribute("aria-invalid");
    expect(within(creds).getByRole("status")).toHaveTextContent(message);
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(message));
    await user.type(second, "x");
    expect(second).not.toHaveAttribute("aria-invalid");
    expect(within(creds).getByRole("status")).toHaveTextContent("");
  });

  it("refreshes when the section turns active, and ignores a stale reply", async () => {
    const first = deferred<JsonValue>();
    const second = deferred<JsonValue>();
    const workflow = vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { user } = await setup({ workflow }, false);
    expect(workflow).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    expect(workflow).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Loading the workflow config...")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    expect(workflow).toHaveBeenCalledTimes(2);
    await act(async () => second.resolve(view({ configPath: "/cfg/new.json" })));
    expect(screen.getByText("/cfg/new.json", { selector: "code" })).toBeInTheDocument();
    await act(async () => first.resolve(view({ configPath: "/cfg/old.json" })));
    expect(screen.getByText("/cfg/new.json", { selector: "code" })).toBeInTheDocument();
  });

  it("keeps a dirty draft through a refresh", async () => {
    const workflow = vi.fn(async () => view());
    const { user } = await setup({ workflow });
    await user.selectOptions(screen.getByRole("combobox", { name: "Review skill" }), "deploy");
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    await waitFor(() => expect(workflow).toHaveBeenCalledTimes(2));
    expect(screen.getByRole("combobox", { name: "Review skill" })).toHaveValue("deploy");
  });

  it("keeps an edit made while a save is in flight", async () => {
    const reply = deferred<JsonValue>();
    const put = vi.fn(() => reply.promise);
    const { user } = await setup({ putWorkflowSlot: put });
    const reviewer = screen.getByRole("combobox", { name: "Review skill" });
    await user.selectOptions(reviewer, "deploy");
    await user.click(screen.getByRole("button", { name: "Save review" }));
    await user.selectOptions(reviewer, "no-comments");
    await act(async () => reply.resolve(view({}, { review: { set: true, value: "deploy", line: "review: deploy [user]" } })));
    expect(within(section("Review")).getByRole("status")).toHaveTextContent("Saved.");
    expect(screen.getByRole("combobox", { name: "Review skill" })).toHaveValue("no-comments");
    await user.click(screen.getByRole("button", { name: "Save review" }));
    expect(put).toHaveBeenLastCalledWith("review", "no-comments");
  });

  it("shows the load error", async () => {
    const workflow = vi.fn(async () => {
      throw new ApiError("network", "network down");
    });
    await setup({ workflow }, false);
    await userEvent.setup().click(screen.getByRole("button", { name: "Toggle workflow" }));
    expect(await screen.findByText("Could not load the workflow config: network down")).toBeInTheDocument();
    expect(screen.queryByText("Loading the workflow config...")).toBeNull();
  });

  it("aborts an in-flight load on unmount", async () => {
    let signal: AbortSignal | undefined;
    const workflow = vi.fn((opts?: { signal?: AbortSignal }) => {
      signal = opts?.signal;
      return new Promise<never>(() => {});
    });
    const { view: r } = await setup({ workflow }, false);
    await userEvent.setup().click(screen.getByRole("button", { name: "Toggle workflow" }));
    expect(signal?.aborted).toBe(false);
    r.unmount();
    expect(signal?.aborted).toBe(true);
  });

  describe("reviewer model", () => {
    const MODELS = {
      instanceLabels: {},
      providers: [
        { id: "codex", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["low", "high", "xhigh"], defaultEffort: "high" }] },
        { id: "antigravity", driver: "antigravity", models: [{ id: "gemini-4-neon", efforts: ["low", "medium", "high"] }] },
      ],
      pools: [{ name: "opus", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-2" }] }],
    };
    const UNSET = {
      set: false,
      value: null,
      line: "model reviewer: unset (the review skill's own default) [default]",
      skillDefault: "gpt-6.2-sol effort high on codex",
    };
    const reviewerView = (reviewer: Json = UNSET, over: Json = {}) => view(over, { reviewer });

    async function open(api: Partial<BoardApi> = {}, reviewer: Json = UNSET, over: Json = {}) {
      return setup({ workflow: vi.fn(async () => reviewerView(reviewer, over)), models: vi.fn(async () => MODELS), ...api });
    }

    const block = () => screen.getByRole("group", { name: "Reviewer model" });
    const row = (n: number) => within(block()).getByRole("group", { name: `Reviewer ${n}` });

    it("shows the resolved reviewer without mixing in defaults for a different skill", async () => {
      await open({}, UNSET, {
        repoOverrides: [{ slot: "reviewer", source: ".inspan.json", title: "inspan", repo: "o/inspan", line: "model reviewer: pool opus [.inspan.json]" }],
      });
      const review = section("Review");
      expect(within(review).getByText("Reviewer · Skill default")).toBeInTheDocument();
      expect(within(block()).queryByText(/gpt-6\.2-sol effort high on codex/)).toBeNull();
      expect(within(block()).getByText(/Independence depends on which worker runs/)).toBeVisible();
      expect(readOnlyRow(within(block()).getByRole("listitem"))).toEqual(["inspan", "o/inspan", ".inspan.json (read-only)", "pool opus [.inspan.json]"]);
      expect(within(block()).getByRole("button", { name: "Save reviewer model" })).toBeDisabled();
      expect(within(block()).getByRole("button", { name: "Use skill default" })).toBeDisabled();
    });

    it("shows the bundled review-loop default when that is the active skill", async () => {
      const review = { set: false, value: null, line: "review: review-loop [default]", effective: { skill: { name: "review-loop" } } };
      await open({ workflow: vi.fn(async () => view({}, { review, reviewer: UNSET })) });
      expect(within(block()).getByText(/The review-loop default is gpt-6\.2-sol effort high on codex\./)).toBeVisible();
      expect(within(section("Review")).getByText("Reviewer · Skill default")).toBeVisible();
    });

    it("saves one model, then a reordered list with a pool", async () => {
      const put = vi.fn(async () =>
        reviewerView({ ...UNSET, set: true, value: { provider: "antigravity", model: "gemini-4-neon", effort: "medium" }, line: "model reviewer: gemini-4-neon effort medium on antigravity [user]" }),
      );
      const { user } = await open({ putWorkflowSlot: put });
      await user.click(within(block()).getByRole("button", { name: "Add reviewer" }));
      await waitFor(() => expect(within(row(1)).getByRole("combobox", { name: "Instance" })).toHaveValue("codex"));
      await user.selectOptions(within(row(1)).getByRole("combobox", { name: "Instance" }), "antigravity");
      expect(within(row(1)).getByRole("combobox", { name: "Model" })).toHaveValue("gemini-4-neon");
      await user.selectOptions(within(row(1)).getByRole("combobox", { name: "Effort" }), "medium");
      await user.click(within(block()).getByRole("button", { name: "Save reviewer model" }));
      expect(put).toHaveBeenLastCalledWith("reviewer", [{ mode: "model", provider: "antigravity", model: "gemini-4-neon", effort: "medium" }]);
      expect(within(section("Review")).getByText("Reviewer · gemini-4-neon effort medium on antigravity · user config")).toBeInTheDocument();

      await user.click(within(block()).getByRole("button", { name: "Add reviewer" }));
      await user.click(within(row(2)).getByRole("button", { name: "Pool" }));
      expect(within(row(2)).getByRole("combobox", { name: "Pool" })).toHaveValue("opus");
      await user.click(within(block()).getByRole("button", { name: "Move reviewer 2 up" }));
      await user.click(within(block()).getByRole("button", { name: "Save reviewer model" }));
      expect(put).toHaveBeenLastCalledWith("reviewer", [
        { mode: "pool", pool: "opus" },
        { mode: "model", provider: "antigravity", model: "gemini-4-neon", effort: "medium" },
      ]);
    });

    it("opens a saved list, removes a row and shows an entry's error on its row", async () => {
      const entries: JsonValue[] = [{ provider: "codex", model: "gpt-6.2-sol", effort: "xhigh" }, { pool: "gone" }];
      const saved = { ...UNSET, set: true, value: entries };
      const put = vi.fn(async () => {
        throw new ApiError("http", 'reviewer 2: pool "gone" is not defined', 400);
      });
      const { user } = await open({ putWorkflowSlot: put }, saved);
      expect(within(row(1)).getByRole("combobox", { name: "Effort" })).toHaveValue("xhigh");
      expect(within(row(2)).getByRole("combobox", { name: "Pool" })).toHaveValue("gone");
      await user.click(within(block()).getByRole("button", { name: "Save reviewer model" }));
      expect(row(2)).toHaveAccessibleDescription('pool "gone" is not defined');
      await user.click(within(block()).getByRole("button", { name: "Remove reviewer 2" }));
      expect(within(block()).queryByRole("group", { name: "Reviewer 2" })).toBeNull();
      await user.click(within(block()).getByRole("button", { name: "Save reviewer model" }));
      expect(put).toHaveBeenLastCalledWith("reviewer", [{ mode: "model", provider: "codex", model: "gpt-6.2-sol", effort: "xhigh" }]);
    });

    it("keeps a provider-free entry provider-free through a reorder", async () => {
      const entries: JsonValue[] = [{ pool: "opus" }, { model: "gemini-4-neon", effort: "high" }];
      const put = vi.fn(async () => reviewerView({ ...UNSET, set: true, value: entries }));
      const { user } = await open({ putWorkflowSlot: put }, { ...UNSET, set: true, value: entries });
      expect(within(row(2)).getByRole("combobox", { name: "Instance" })).toHaveValue("");
      expect(within(row(2)).getByRole("combobox", { name: "Instance" })).toHaveDisplayValue("Any instance with the model");
      await user.click(within(block()).getByRole("button", { name: "Move reviewer 2 up" }));
      await user.click(within(block()).getByRole("button", { name: "Save reviewer model" }));
      expect(put).toHaveBeenLastCalledWith("reviewer", [
        { mode: "model", model: "gemini-4-neon", effort: "high" },
        { mode: "pool", pool: "opus" },
      ]);
    });

    it("clears models.reviewer", async () => {
      const clear = vi.fn(async () => reviewerView());
      const { user } = await open({ clearWorkflowSlot: clear }, { ...UNSET, set: true, value: { pool: "opus" } });
      await user.click(within(block()).getByRole("button", { name: "Use skill default" }));
      expect(clear).toHaveBeenCalledWith("reviewer");
      expect(within(block()).getByText("Cleared.")).toBeInTheDocument();
      expect(within(block()).queryByRole("group", { name: "Reviewer 1" })).toBeNull();
    });

    it("stays with any review skill and hides when the review is None", async () => {
      const { user } = await open();
      const skill = screen.getByRole("combobox", { name: "Review skill" });
      for (const name of ["deploy", "no-comments", "code-review"]) {
        await user.selectOptions(skill, name);
        expect(block()).toBeInTheDocument();
      }
      await user.selectOptions(skill, "None: no review before the PR opens");
      expect(screen.queryByRole("group", { name: "Reviewer model" })).toBeNull();
    });

    it("leaves the reviewer out of the header when the saved review is None", async () => {
      await open({}, UNSET, {});
      expect(screen.getByText("Reviewer · Skill default")).toBeInTheDocument();
      cleanup();
      await open({ workflow: vi.fn(async () => view({}, { review: { set: true, value: null, line: "review: none [user]", effective: { skill: null } }, reviewer: UNSET })) });
      expect(screen.queryByText("Reviewer · Skill default")).toBeNull();
      expect(screen.queryByRole("group", { name: "Reviewer model" })).toBeNull();
    });
  });

  describe("review arguments", () => {
    const ARGS = { set: false, value: null, line: "args: none [user]", skill: "review-loop" };
    const argsView = (args: Json = ARGS, review: JsonValue = "review-loop", over: Json = {}) =>
      view(over, { review: { set: true, value: review, line: "review: review-loop [user]" }, reviewArgs: args });
    const open = (api: Partial<BoardApi> = {}, args: Json = ARGS, review: JsonValue = "review-loop", over: Json = {}) =>
      setup({ workflow: vi.fn(async () => argsView(args, review, over)), ...api });
    const block = () => screen.getByRole("group", { name: "Review arguments" });
    const field = (name: string) => within(block()).getByRole("textbox", { name });

    it("explains the default rounds and the review loop's extension", async () => {
      const { user } = await open();
      const details = within(block()).getByText("How review-loop uses rounds and focus");
      const rules = within(block()).getByText(/The default is 3 rounds. The loop may add up to 2 more/);
      expect(rules).not.toBeVisible();
      await user.click(details);
      expect(rules).toBeVisible();
      expect(rules).toHaveTextContent("security, permissions, authentication, data loss, state or concurrency");
    });

    it("saves rounds and focus for review-loop and leaves the skill selection alone", async () => {
      const args = "rounds=5 focus=auth";
      const put = vi.fn(async () => argsView({ ...ARGS, set: true, value: args, line: "args: " + args + " [user]" }, { skill: "review-loop", args }));
      const { user } = await open({ putWorkflowSlot: put });
      expect(within(block()).getByRole("button", { name: "Save review arguments" })).toBeDisabled();
      expect(within(block()).getByRole("button", { name: "Remove arguments" })).toBeDisabled();
      await user.type(field("Rounds"), "0");
      expect(within(block()).getByRole("button", { name: "Save review arguments" })).toBeDisabled();
      await user.clear(field("Rounds"));
      await user.type(field("Rounds"), "5");
      await user.type(field("Focus"), "auth");
      await user.click(within(block()).getByRole("button", { name: "Save review arguments" }));
      expect(put).toHaveBeenCalledTimes(1);
      expect(put).toHaveBeenLastCalledWith("reviewArgs", { skill: "review-loop", args });
      expect(within(block()).getByText("Saved.")).toBeInTheDocument();
      expect(field("Rounds")).toHaveValue("5");
      expect(field("Focus")).toHaveValue("auth");
      expect(screen.getByRole("combobox", { name: "Review skill" })).toHaveValue("review-loop");
    });

    it("edits raw args for another skill and clears them", async () => {
      const saved = { ...ARGS, set: true, value: "--strict", skill: "code-review", line: "args: --strict [user]" };
      const put = vi.fn(async (_slot: string, value: JsonValue) =>
        value && typeof value === "object" && !Array.isArray(value) && value.args === null
          ? argsView({ ...ARGS, skill: "code-review" }, "code-review")
          : argsView({ ...saved, value: "--strict --deep" }, { skill: "code-review", args: "--strict --deep" }),
      );
      const clear = vi.fn();
      const { user } = await open({ putWorkflowSlot: put, clearWorkflowSlot: clear }, saved, { skill: "code-review", args: "--strict" });
      expect(screen.getByRole("combobox", { name: "Review skill" })).toHaveValue("code-review");
      expect(within(block()).queryByRole("textbox", { name: "Rounds" })).toBeNull();
      await user.type(field("Arguments"), " --deep");
      await user.click(within(block()).getByRole("button", { name: "Save review arguments" }));
      expect(put).toHaveBeenLastCalledWith("reviewArgs", { skill: "code-review", args: "--strict --deep" });
      await user.click(within(block()).getByRole("button", { name: "Remove arguments" }));
      expect(put).toHaveBeenLastCalledWith("reviewArgs", { skill: "code-review", args: null });
      expect(clear).not.toHaveBeenCalled();
      expect(field("Arguments")).toHaveValue("");
      expect(screen.getByRole("combobox", { name: "Review skill" })).toHaveValue("code-review");
    });

    it("shows the edit it will save after the saved review skill changes", async () => {
      const put = vi.fn(async (slot: string) => (slot === "review" ? argsView({ ...ARGS, skill: "code-review" }, "code-review") : argsView()));
      const { user } = await open({ putWorkflowSlot: put });
      await user.type(field("Rounds"), "5");
      await user.selectOptions(screen.getByRole("combobox", { name: "Review skill" }), "code-review");
      await user.click(within(section("Review")).getByRole("button", { name: "Save review" }));
      await waitFor(() => expect(field("Arguments")).toHaveValue("rounds=5"));
      await user.type(field("Arguments"), " --strict");
      await user.click(within(block()).getByRole("button", { name: "Save review arguments" }));
      expect(put).toHaveBeenLastCalledWith("reviewArgs", { skill: "code-review", args: "rounds=5 --strict" });
    });

    it("reloads the view when a save is refused, so a skill changed elsewhere shows", async () => {
      const workflow = vi.fn(async () => argsView());
      const put = vi.fn(async () => {
        throw new ApiError("http", "the review skill is now code-review, not review-loop; reload Settings and save the arguments again", 400);
      });
      const { user } = await setup({ workflow, putWorkflowSlot: put });
      const calls = workflow.mock.calls.length;
      await user.type(field("Rounds"), "4");
      await user.click(within(block()).getByRole("button", { name: "Save review arguments" }));
      expect(within(block()).getByText(/the review skill is now code-review/)).toBeInTheDocument();
      await waitFor(() => expect(workflow.mock.calls.length).toBeGreaterThan(calls));
    });

    it("keeps line breaks in raw arguments", async () => {
      const saved = { ...ARGS, set: true, value: "scope=tests\nformat=short", skill: "code-review" };
      const put = vi.fn(async () => argsView(saved, { skill: "code-review", args: "scope=tests\nformat=short" }));
      const { user } = await open({ putWorkflowSlot: put }, saved, { skill: "code-review", args: "scope=tests\nformat=short" });
      await user.type(field("Arguments"), "!");
      await user.click(within(block()).getByRole("button", { name: "Save review arguments" }));
      expect(put).toHaveBeenLastCalledWith("reviewArgs", { skill: "code-review", args: "scope=tests\nformat=short!" });
    });

    it("hides when the review is None, and asks for a saved review skill first", async () => {
      const ovr = { repoOverrides: [{ slot: "reviewArgs", source: ".inspan.json", title: "inspan", repo: "o/inspan", line: "args: rounds=2" }] };
      const noSkill = { ...ARGS, skill: null, line: "args: none [default]" };
      await open({}, noSkill, null, ovr);
      expect(screen.queryByRole("group", { name: "Review arguments" })).toBeNull();
      cleanup();
      const unset = view(ovr, { review: { set: false, value: null, line: "review: review-loop [default]" }, reviewArgs: noSkill });
      await setup({ workflow: vi.fn(async () => unset) });
      expect(within(block()).getByText(/Choose a review skill above and save it before setting arguments\./)).toBeInTheDocument();
      expect(field("Arguments")).toBeDisabled();
      expect(within(block()).getByRole("button", { name: "Save review arguments" })).toBeDisabled();
      expect(readOnlyRow(within(block()).getByRole("listitem"))).toEqual(["inspan", "o/inspan", ".inspan.json (read-only)", "rounds=2"]);
    });
  });

  describe("per-repo overrides", () => {
    const LAB = "gitlab.acme.example/team/tools";
    const ERR = 'workflow.json.repos["gitlab.acme.example/team/tools"].passes: must be a list of skill names';
    function ovView(userRepos: JsonValue[], over: Json = {}, slots: Json = {}): Json {
      return view(
        {
          repoOverrides: [
            { slot: "review", source: ".inspan.json", layer: "repo", title: "inspan", repo: "o/inspan", line: "review: sol-loop [.inspan.json]" },
            { slot: "passes", source: "user repo override", layer: "user", key: "Acme/Widgets", title: "widgets", repo: "acme/widgets", line: "passes: no-comments [user repo override]" },
          ],
          shadowedOverrides: [{ slot: "passes", source: ".inspan.json", layer: "repo", title: "widgets", repo: "acme/widgets", line: "passes: deploy [.inspan.json]", shadowed: true }],
          userRepos,
          repoChoices: [
            { key: "acme/gadgets", title: null, kind: "ticket" },
            { key: "acme/widgets", title: "widgets", kind: "project" },
          ],
          ...over,
        },
        slots,
      );
    }
    const REVIEW_SUBS = {
      reviewer: { set: false, value: null, line: "model reviewer: unset [default]", skillDefault: "" },
      reviewArgs: { set: false, value: null, line: "args: none [default]", skill: "" },
    };
    const SAVED: JsonValue[] = [
      { key: "Acme/Widgets", value: { passes: ["no-comments"] }, errors: [] },
      { key: LAB, value: { passes: "deploy" }, errors: [{ slot: "passes", error: ERR }] },
    ];
    const expander = (name: string) => within(section(name)).getByText(/^Per-repo overrides \(\d+\)$/).closest("details") as HTMLElement;
    const rowOf = (box: HTMLElement, text: string) => within(box).getAllByRole("listitem").find((li) => li.textContent?.includes(text)) as HTMLElement;

    it("lists each layer, marks the shadowed repo row, and offers Edit and Remove only on the user's rows", async () => {
      await setup({ workflow: vi.fn(async () => ovView(SAVED)) });
      const box = expander("Passes");
      expect(within(section("Passes")).getByText("Per-repo overrides (3)")).toBeInTheDocument();
      expect(within(section("Delivery")).getByText("Per-repo overrides (0)")).toBeInTheDocument();
      const mine = rowOf(box, "no-comments [user repo override]");
      expect(mine).toHaveTextContent("your repo override");
      expect(within(mine).getByRole("button", { name: "Edit the override for Acme/Widgets" })).toBeInTheDocument();
      expect(within(mine).getByRole("button", { name: "Remove the override for Acme/Widgets" })).toBeInTheDocument();
      const hidden = rowOf(box, "deploy [.inspan.json]");
      expect(hidden).toHaveTextContent(".inspan.json (read-only)");
      expect(hidden).toHaveTextContent("Overridden by your repo override");
      expect(within(hidden).queryByRole("button")).toBeNull();
      const broken = rowOf(box, LAB);
      expect(within(broken).getByText(ERR)).toHaveClass("wf-err");
      expect(within(broken).getByRole("button", { name: `Edit the override for ${LAB}` })).toBeInTheDocument();
    });

    it("adds an override for a repository picked from the board's tickets", async () => {
      const put = vi.fn(async () => ovView([...SAVED, { key: "acme/gadgets", value: { passes: ["deploy"] }, errors: [] }], { modelsRev: 2 }));
      const { user } = await setup({ workflow: vi.fn(async () => ovView(SAVED)), putRepoOverride: put });
      const box = expander("Passes");
      await user.click(within(box).getByRole("button", { name: "Add override" }));
      const editor = within(box).getByRole("group", { name: "Add a repository override" });
      expect(within(editor).getByRole("combobox", { name: "Setting" })).toHaveValue("passes");
      const repo = within(editor).getByRole("combobox", { name: "Repository" });
      expect(within(repo).getAllByRole("option").map((o) => o.textContent)).toEqual(["acme/gadgets (board tickets)", "widgets (Acme/Widgets)", `${LAB} (saved override)`]);
      await user.selectOptions(repo, "acme/gadgets");
      await user.selectOptions(within(editor).getByRole("combobox", { name: "Pass to add" }), "deploy");
      await user.click(within(editor).getByRole("button", { name: "Add pass" }));
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      expect(put).toHaveBeenCalledWith("passes", "acme/gadgets", ["deploy"], 1, "s1");
      await waitFor(() => expect(within(box).queryByRole("group", { name: "Add a repository override" })).toBeNull());
      expect(within(box).getByText("Saved the passes override for acme/gadgets.")).toBeInTheDocument();
      expect(rowOf(box, "acme/gadgets")).toHaveTextContent("deploy");
    });

    it("fixes a row with a validation error in place, showing a refusal inline", async () => {
      let calls = 0;
      const put = vi.fn(async () => {
        calls += 1;
        if (calls === 1) throw new ApiError("http", 'workflow config invalid: repos["gitlab.acme.example/team/tools"].passes[0]: skill ghost is not installed', 400);
        return ovView([SAVED[0]!, { key: LAB, value: { passes: ["deploy"] }, errors: [] }], { modelsRev: 2 });
      });
      const read = vi.fn(async () => ovView(SAVED));
      const { user } = await setup({ workflow: read, putRepoOverride: put });
      const box = expander("Passes");
      await user.click(within(rowOf(box, LAB)).getByRole("button", { name: `Edit the override for ${LAB}` }));
      const editor = within(box).getByRole("group", { name: `Edit passes for ${LAB}` });
      expect(within(editor).queryByRole("combobox", { name: "Repository" })).toBeNull();
      await user.selectOptions(within(editor).getByRole("combobox", { name: "Pass to add" }), "deploy");
      await user.click(within(editor).getByRole("button", { name: "Add pass" }));
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      expect(await within(editor).findByText(/skill ghost is not installed/)).toHaveAttribute("data-tone", "bad");
      expect(within(box).getByRole("group", { name: `Edit passes for ${LAB}` })).toBeInTheDocument();
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      expect(put).toHaveBeenLastCalledWith("passes", LAB, ["deploy"], 1, "s1");
      await waitFor(() => expect(within(box).queryByText(ERR)).toBeNull());
      expect(rowOf(box, LAB)).toHaveTextContent("deploy");
    });

    it("removes the user's override, and reloads after a stale revision", async () => {
      const clear = vi.fn(async () => {
        throw new ApiError("http", "the workflow config changed since Settings loaded it, so nothing was saved; check the reloaded settings and try again", 409);
      });
      const read = vi.fn(async () => ovView(SAVED));
      const { user } = await setup({ workflow: read, clearRepoOverride: clear });
      const box = expander("Passes");
      const before = read.mock.calls.length;
      await user.click(within(rowOf(box, "no-comments [user repo override]")).getByRole("button", { name: "Remove the override for Acme/Widgets" }));
      expect(clear).toHaveBeenCalledWith("passes", "Acme/Widgets", 1, "s1");
      expect(await within(box).findByText(/changed since Settings loaded it/)).toHaveAttribute("data-tone", "bad");
      await waitFor(() => expect(read.mock.calls.length).toBeGreaterThan(before));
    });

    it("shows a failed removal while an editor in the same fold is open", async () => {
      const clear = vi.fn(async () => {
        throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
      });
      const { user } = await setup({ workflow: vi.fn(async () => ovView(SAVED)), clearRepoOverride: clear });
      const box = expander("Passes");
      await user.click(within(box).getByRole("button", { name: "Add override" }));
      await user.click(within(rowOf(box, "no-comments [user repo override]")).getByRole("button", { name: "Remove the override for Acme/Widgets" }));
      expect(await within(box).findByText(/changed since Settings loaded it/)).toBeVisible();
    });

    it("edits the review arguments for one repository", async () => {
      const saved: JsonValue[] = [{ key: "Acme/Widgets", value: { review: { skill: "code-review", args: "--strict" }, models: { reviewer: { pool: "opus" } } }, errors: [] }];
      const args = { reviewArgs: { set: false, value: null, line: "args: none [user]", skill: "code-review" } };
      const put = vi.fn(async () => ovView(saved, {}, args));
      const { user } = await setup({ workflow: vi.fn(async () => ovView(saved, {}, args)), putRepoOverride: put });
      const box = section("Review").querySelector("#wf-reviewArgs-rov") as HTMLElement;
      await user.click(within(box).getByRole("button", { name: "Edit the override for Acme/Widgets" }));
      const editor = within(box).getByRole("group", { name: "Edit review arguments for Acme/Widgets" });
      const raw = within(editor).getByRole("textbox", { name: "Arguments" });
      expect(raw).toHaveValue("--strict");
      await user.clear(raw);
      await user.type(raw, "--fast");
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      expect(put).toHaveBeenCalledWith("reviewArgs", "Acme/Widgets", { skill: "code-review", args: "--fast" }, 1, "s1");
    });

    it("saves with the revision the editor opened on, so a newer value is not overwritten unseen", async () => {
      const put = vi.fn(async () => ovView(SAVED, { modelsRev: 2 }));
      const { user } = await setup({ workflow: vi.fn(async () => ovView(SAVED)), putRepoOverride: put });
      const passes = expander("Passes");
      await user.click(within(rowOf(passes, "no-comments [user repo override]")).getByRole("button", { name: "Edit the override for Acme/Widgets" }));
      const delivery = expander("Delivery");
      await user.click(within(delivery).getByRole("button", { name: "Add override" }));
      await user.click(within(delivery).getByRole("button", { name: "Save override" }));
      expect(put).toHaveBeenLastCalledWith("delivery", "acme/gadgets", { mode: "merge" }, 1, "s1");
      await waitFor(() => expect(within(delivery).queryByRole("group", { name: "Add a repository override" })).toBeNull());
      await user.click(within(passes).getByRole("button", { name: "Save override" }));
      expect(put).toHaveBeenLastCalledWith("passes", "Acme/Widgets", ["no-comments"], 1, "s1");
    });

    it("retries a conflicted save only against the revision it reloaded", async () => {
      let calls = 0;
      const put = vi.fn(async () => {
        calls += 1;
        if (calls === 1) throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
        return ovView(SAVED, { modelsRev: 4 });
      });
      let reads = 0;
      const read = vi.fn(async () => ovView(SAVED, { modelsRev: (reads += 1) > 1 ? 3 : 1 }));
      const { user } = await setup({ workflow: read, putRepoOverride: put });
      const box = expander("Passes");
      await user.click(within(rowOf(box, "no-comments [user repo override]")).getByRole("button", { name: "Edit the override for Acme/Widgets" }));
      const editor = within(box).getByRole("group", { name: "Edit passes for Acme/Widgets" });
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      expect(await within(editor).findByText(/changed since Settings loaded it/)).toHaveAttribute("data-tone", "bad");
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      expect(put).toHaveBeenLastCalledWith("passes", "Acme/Widgets", ["no-comments"], 3, "s1");
    });

    it("asks for the repository again when a conflict removed the saved key it was editing", async () => {
      const twins: JsonValue[] = [
        { key: "Acme/Widgets", value: { passes: ["deploy"] }, errors: [] },
        { key: "acme/widgets", value: { passes: ["no-comments"] }, errors: [] },
      ];
      const put = vi.fn(async () => {
        throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
      });
      let reads = 0;
      const read = vi.fn(async () => ((reads += 1) > 1 ? ovView([twins[0]!], { modelsRev: 3 }) : ovView(twins)));
      const { user } = await setup({ workflow: read, putRepoOverride: put });
      const box = expander("Passes");
      await user.click(within(box).getByRole("button", { name: "Edit the override for acme/widgets" }));
      const editor = within(box).getByRole("group", { name: "Edit passes for acme/widgets" });
      await user.click(within(editor).getByRole("button", { name: "Save override" }));
      const again = await within(box).findByRole("group", { name: "Add a repository override" });
      expect(within(again).getByText(/changed while you edited it/)).toBeInTheDocument();
      expect(within(again).getByRole("button", { name: "Save override" })).toBeDisabled();
      expect(within(again).getByRole("combobox", { name: "Repository" })).toHaveValue("");
      expect(put).toHaveBeenCalledTimes(1);
    });

    it("keeps an open repository editor when the global review crosses None", async () => {
      const saved: JsonValue[] = [{ key: "Acme/Widgets", value: { review: "code-review", models: { reviewer: { pool: "opus" } } }, errors: [] }];
      const { user } = await setup({ workflow: vi.fn(async () => ovView(saved, {}, REVIEW_SUBS)) });
      const box = () => section("Review").querySelector("#wf-reviewer-rov") as HTMLElement;
      await user.click(within(box()).getByRole("button", { name: "Edit the override for Acme/Widgets" }));
      await user.selectOptions(within(section("Review")).getByRole("combobox", { name: "Review skill" }), "None: no review before the PR opens");
      expect(within(box()).getByRole("group", { name: "Edit reviewer model for Acme/Widgets" })).toBeInTheDocument();
    });

    it("keeps the reviewer and argument overrides, and entry-wide errors, in view when review is off", async () => {
      const saved: JsonValue[] = [
        { key: "Acme/Widgets", value: { review: "code-review", models: { reviewer: { pool: "opus" } }, extra: 1 }, errors: [{ slot: null, error: "unknown keys ['extra']" }] },
      ];
      await setup({ workflow: vi.fn(async () => ovView(saved, {}, { review: { set: true, value: null, line: "review: none [user]" }, ...REVIEW_SUBS })) });
      const box = section("Review").querySelector("#wf-reviewer-rov") as HTMLElement;
      expect(within(box).getByText("Per-repo overrides (1)")).toBeInTheDocument();
      expect(within(box).getByText("unknown keys ['extra']")).toHaveClass("wf-err");
      expect(section("Review").querySelector("#wf-reviewArgs-rov")).not.toBeNull();
      expect(within(screen.getByRole("group", { name: "Review arguments per repository" })).getByText(/The loop may add up to 2 more/)).toBeInTheDocument();
    });
  });

  describe("tiers editor", () => {
    const MODELS = {
      instanceLabels: {},
      providers: [
        { id: "codex-a", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["low", "high"], defaultEffort: "high" }] },
        { id: "claude-a", driver: "claudeAgent", models: [{ id: "claude-opus-5-5", efforts: ["high"], defaultEffort: "high" }] },
      ],
      pools: [{ name: "opus", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-a" }] }],
    };

    const TIERS: JsonValue[] = [
      {
        name: "senior",
        builtin: true,
        set: false,
        editable: true,
        value: null,
        default: { model: "claude-opus-5-5", effort: "high" },
        defaultLine: "claude-opus-5-5 effort high",
        source: "built-in tier",
        target: "claude-opus-5-5 effort high",
        line: "claude-opus-5-5 effort high",
        problems: [],
      },
      {
        name: "mid",
        builtin: true,
        set: true,
        editable: true,
        value: { pool: "opus" },
        default: { model: "claude-sonnet-5-5" },
        defaultLine: "claude-sonnet-5-5",
        source: "user tier",
        target: "pool opus",
        line: "pool opus",
        problems: [],
      },
      {
        name: "fast",
        builtin: true,
        set: false,
        editable: true,
        value: null,
        default: { model: "claude-haiku-5-5" },
        defaultLine: "claude-haiku-5-5",
        source: "built-in tier",
        target: "claude-haiku-5-5",
        line: "claude-haiku-5-5",
        problems: [],
      },
      {
        name: "deep",
        builtin: false,
        set: true,
        editable: true,
        value: [{ pool: "opus" }, { provider: "codex-a", model: "gpt-6.2-sol", effort: "high" }],
        default: null,
        defaultLine: null,
        source: "user tier",
        target: "pool opus, gpt-6.2-sol effort high on codex-a",
        line: "pool opus, gpt-6.2-sol effort high on codex-a",
        problems: ["tier deep: pool opus is down"],
      },
    ];

    const tierView = (tiers: JsonValue[] = TIERS, over: Json = {}) => view({ tiers, tiersProblems: [], ...over });

    it("renders built-in and custom tiers with defaults, sources, and problems", async () => {
      await setup({
        workflow: vi.fn(async () =>
          tierView(
            [
              ...TIERS,
              {
                name: "bad tier",
                builtin: false,
                set: true,
                editable: false,
                value: { pool: "opus" },
                default: null,
                defaultLine: null,
                source: "inactive",
                target: "",
                line: "",
                problems: ['workflow.json.tiers["bad tier"]: invalid name'],
              },
            ],
            { tiersProblems: ["workflow.json.tiers: duplicate tier key"] },
          ),
        ),
        models: vi.fn(async () => MODELS),
      });
      const sec = section("Tiers");
      expect(within(sec).getByText("workflow.json.tiers: duplicate tier key")).toHaveClass("wf-err");
      const senior = sec.querySelector('[data-tier="senior"]') as HTMLElement;
      expect(senior).toHaveTextContent("built-in");
      expect(senior).toHaveTextContent("claude-opus-5-5 effort high");
      expect(within(senior).getByRole("button", { name: "Override tier senior" })).toBeInTheDocument();
      expect(within(senior).queryByRole("button", { name: /Reset|Clear/ })).toBeNull();

      const mid = sec.querySelector('[data-tier="mid"]') as HTMLElement;
      expect(mid).toHaveTextContent("built-in · overridden");
      expect(mid).toHaveTextContent("Built-in default: claude-sonnet-5-5");
      expect(within(mid).getByRole("button", { name: "Edit tier mid" })).toBeInTheDocument();
      expect(within(mid).getByRole("button", { name: "Reset tier mid" })).toBeInTheDocument();

      const deep = sec.querySelector('[data-tier="deep"]') as HTMLElement;
      expect(deep).toHaveTextContent("custom");
      expect(within(deep).getByText("tier deep: pool opus is down")).toHaveClass("wf-err");
      expect(within(deep).getByRole("button", { name: "Clear tier deep" })).toBeInTheDocument();

      const bad = sec.querySelector('[data-tier="bad tier"]') as HTMLElement;
      expect(bad).toHaveTextContent("(fix its name in the file)");
      expect(within(bad).queryByRole("button")).toBeNull();
    });

    it("overrides a built-in tier with a model and resets it", async () => {
      const put = vi.fn(async () => tierView(TIERS, { modelsRev: 2 }));
      const resetTiers = TIERS.map((t) =>
        typeof t === "object" && t && !Array.isArray(t) && t.name === "mid" ? { ...t, set: false, value: null, source: "built-in tier", target: "claude-sonnet-5-5", line: "claude-sonnet-5-5" } : t,
      );
      const clear = vi.fn(async () => tierView(resetTiers, { modelsRev: 3 }));
      const { user } = await setup({ workflow: vi.fn(async () => tierView()), models: vi.fn(async () => MODELS), putWorkflowTier: put, clearWorkflowTier: clear });
      const sec = section("Tiers");
      await user.click(within(sec).getByRole("button", { name: "Override tier senior" }));
      const ed = within(sec).getByRole("group", { name: "Override tier senior" });
      await user.selectOptions(within(ed).getByRole("combobox", { name: "Instance" }), "codex-a");
      await user.selectOptions(within(ed).getByRole("combobox", { name: "Effort" }), "low");
      await user.click(within(ed).getByRole("button", { name: "Save tier" }));
      expect(put).toHaveBeenCalledWith("senior", { mode: "model", provider: "codex-a", model: "gpt-6.2-sol", effort: "low" }, 1, "s1");
      expect(await within(sec).findByText("Saved tier senior.")).toBeInTheDocument();

      await user.click(within(sec).getByRole("button", { name: "Reset tier mid" }));
      expect(clear).toHaveBeenCalledWith("mid", 2, "s1");
      expect(await within(sec).findByText("Reset tier mid to its built-in default.")).toBeInTheDocument();
    });

    it("adds a custom tier with a fallback list, validates its name, and surfaces per-row errors", async () => {
      let calls = 0;
      const put = vi.fn(async () => {
        calls += 1;
        if (calls === 1) throw new ApiError("http", "tier audit 2: pool missing is not in inspan's config", 400);
        return tierView(TIERS, { modelsRev: 2 });
      });
      const { user } = await setup({ workflow: vi.fn(async () => tierView()), models: vi.fn(async () => MODELS), putWorkflowTier: put });
      const sec = section("Tiers");
      await user.click(within(sec).getByRole("button", { name: "Add tier" }));
      const ed = within(sec).getByRole("group", { name: "Add a custom tier" });
      const nameBox = within(ed).getByRole("textbox", { name: "Tier name" });
      await user.type(nameBox, "senior");
      expect(nameBox).toHaveAttribute("aria-invalid", "true");
      expect(within(ed).getByText("Tier senior already exists; edit it in the list.")).toBeInTheDocument();
      await user.clear(nameBox);
      await user.type(nameBox, "audit");
      expect(nameBox).not.toHaveAttribute("aria-invalid");

      await user.click(within(ed).getByRole("button", { name: "Fallback list" }));
      await user.click(within(ed).getByRole("button", { name: "Add entry" }));
      const entry2 = within(ed).getByRole("group", { name: "Entry 2" });
      await user.click(within(entry2).getByRole("button", { name: "Pool" }));
      await user.click(within(entry2).getByRole("button", { name: "Move entry 2 up" }));
      await user.click(within(ed).getByRole("button", { name: "Save tier" }));
      expect(put).toHaveBeenCalledWith(
        "audit",
        [
          { mode: "pool", pool: "opus" },
          { mode: "model", provider: "codex-a", model: "gpt-6.2-sol" },
        ],
        1,
        "s1",
      );
      expect(await within(ed).findByText("pool missing is not in inspan's config")).toHaveClass("wf-err");
      await user.click(within(ed).getByRole("button", { name: "Save tier" }));
      expect(await within(sec).findByText("Saved tier audit.")).toBeInTheDocument();
    });

    it("reloads on 409 conflict and retries with the reloaded revision, and shows delete refusal", async () => {
      let puts = 0;
      const put = vi.fn(async () => {
        puts += 1;
        if (puts === 1) throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
        return tierView(TIERS, { modelsRev: 4 });
      });
      const clear = vi.fn(async () => {
        throw new ApiError("http", 'tier "deep" is still used by acme/widgets role design; change or clear that role binding first', 400);
      });
      let reads = 0;
      const read = vi.fn(async () => tierView(TIERS, { modelsRev: (reads += 1) > 1 ? 3 : 1 }));
      const { user } = await setup({ workflow: read, models: vi.fn(async () => MODELS), putWorkflowTier: put, clearWorkflowTier: clear });
      const sec = section("Tiers");
      await user.click(within(sec).getByRole("button", { name: "Edit tier mid" }));
      const ed = within(sec).getByRole("group", { name: "Override tier mid" });
      await user.click(within(ed).getByRole("button", { name: "Save tier" }));
      expect(await within(ed).findByText(/changed since Settings loaded it/)).toHaveAttribute("data-tone", "bad");
      await user.click(within(ed).getByRole("button", { name: "Save tier" }));
      expect(put).toHaveBeenLastCalledWith("mid", { mode: "pool", pool: "opus" }, 3, "s1");

      await user.click(within(sec).getByRole("button", { name: "Clear tier deep" }));
      expect(await within(sec).findByText(/still used by acme\/widgets role design/)).toHaveAttribute("data-tone", "bad");
    });

    it("does not let a late save erase a newer draft opened after Settings reopens", async () => {
      const firstSave = deferred<JsonValue>();
      const put = vi.fn().mockReturnValueOnce(firstSave.promise).mockResolvedValueOnce(tierView(TIERS, { modelsRev: 2 }));
      const { user } = await setup({ workflow: vi.fn(async () => tierView()), models: vi.fn(async () => MODELS), putWorkflowTier: put });
      const sec = section("Tiers");
      await user.click(within(sec).getByRole("button", { name: "Override tier senior" }));
      await user.click(within(sec).getByRole("button", { name: "Save tier" }));
      await user.click(screen.getByRole("button", { name: "Reopen workflow" }));
      await user.click(within(sec).getByRole("button", { name: "Add tier" }));
      const addEd = within(sec).getByRole("group", { name: "Add a custom tier" });
      await user.type(within(addEd).getByRole("textbox", { name: "Tier name" }), "nightly");

      await act(async () => firstSave.resolve(tierView(TIERS, { modelsRev: 2 })));
      const stillOpen = within(sec).getByRole("group", { name: "Add a custom tier" });
      expect(within(stillOpen).getByRole("textbox", { name: "Tier name" })).toHaveValue("nightly");
    });

    it("reports a remaining case-duplicate override when resetting a built-in tier", async () => {
      const dupTiers: JsonValue[] = [
        {
          name: "senior",
          builtin: true,
          set: true,
          editable: true,
          value: { pool: "opus" },
          default: { model: "claude-opus-5-5", effort: "high" },
          defaultLine: "claude-opus-5-5 effort high",
          source: "user tier",
          target: "pool opus",
          line: "pool opus",
          problems: [],
        },
        {
          name: "Senior",
          builtin: true,
          set: true,
          editable: true,
          value: { provider: "codex-a", model: "gpt-6.2-sol" },
          default: { model: "claude-opus-5-5", effort: "high" },
          defaultLine: "claude-opus-5-5 effort high",
          source: "user tier",
          target: "gpt-6.2-sol on codex-a",
          line: "gpt-6.2-sol on codex-a",
          problems: [],
        },
      ];
      const clear = vi.fn(async () => tierView([dupTiers[1]!], { modelsRev: 2 }));
      const { user } = await setup({ workflow: vi.fn(async () => tierView(dupTiers)), models: vi.fn(async () => MODELS), clearWorkflowTier: clear });
      const sec = section("Tiers");
      await user.click(within(sec).getByRole("button", { name: "Reset tier senior" }));
      expect(await within(sec).findByText("Removed tier senior; Senior still overrides this tier.")).toBeInTheDocument();
    });
  });

  describe("roles section", () => {
    const MODELS = {
      instanceLabels: {},
      providers: [
        { id: "codex-a", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["low", "high"], defaultEffort: "high" }] },
        { id: "claude-a", driver: "claudeAgent", models: [{ id: "claude-opus-5-5", efforts: ["high"], defaultEffort: "high" }] },
      ],
      pools: [{ name: "opus", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-a" }] }],
    };

    const TIERS: JsonValue[] = [
      {
        name: "senior",
        builtin: true,
        set: false,
        editable: true,
        value: null,
        default: { model: "claude-opus-5-5", effort: "high" },
        defaultLine: "claude-opus-5-5 effort high",
        source: "built-in tier",
        target: "claude-opus-5-5 effort high",
        line: "claude-opus-5-5 effort high",
        problems: [],
      },
      {
        name: "deep",
        builtin: false,
        set: true,
        editable: true,
        value: { pool: "opus" },
        default: null,
        defaultLine: null,
        source: "user tier",
        target: "pool opus",
        line: "pool opus",
        problems: [],
      },
    ];

    const ROLES: JsonValue[] = [
      {
        projectId: "p-widgets",
        title: "Widgets",
        repo: "acme/widgets",
        key: "acme/widgets",
        editable: true,
        catalog: ".inspan.json",
        roles: [
          {
            role: "design",
            description: "System architect",
            side: "worker",
            needs: ["long-context", "reasoning"],
            tier: "senior",
            seats: 2,
            minFamilies: 2,
            binding: null,
            source: "default",
            via: "models.worker",
            target: "claude-opus-5-5 effort high",
            line: "role design: worker side, tier senior; models.worker: claude-opus-5-5 effort high [default]",
            info: ["role design: the built-in default for tier senior cannot run, so it resolves through models.worker"],
            problems: ["role design: needs 2 families"],
            warnings: ["role design: single family only"],
          },
          {
            role: "security",
            description: "Security reviewer",
            side: "reviewer",
            needs: [],
            tier: null,
            seats: 1,
            minFamilies: 1,
            binding: { pool: "opus" },
            source: "role binding",
            via: "roles.security",
            target: "pool opus",
            line: "role security: reviewer side; roles.security: pool opus [role binding]",
            info: [],
            problems: [],
            warnings: [],
          },
        ],
        unusedBindings: [
          {
            role: "legacy",
            binding: { tier: "senior" },
            editable: true,
            unused: true,
            warning: 'workflow.json.repos["acme/widgets"].roles.legacy: .inspan.json declares no role \'legacy\', so this binding is unused',
            problems: [],
          },
          {
            role: "bad role",
            binding: { tier: "ghost" },
            editable: false,
            unused: true,
            warning: null,
            problems: ['workflow.json.repos["acme/widgets"].roles["bad role"]: invalid role name'],
          },
        ],
        problems: [],
      },
      {
        projectId: "p-bad",
        title: "Broken",
        repo: null,
        key: null,
        editable: false,
        catalog: ".inspan.json",
        roles: [],
        unusedBindings: [],
        problems: [".inspan.json: expected value at line 1"],
      },
      {
        projectId: null,
        title: null,
        repo: "Acme/Widgets",
        key: "Acme/Widgets",
        editable: true,
        catalog: null,
        roles: [],
        unusedBindings: [
          {
            role: "design",
            binding: { provider: "codex-a", model: "gpt-6.2-sol" },
            editable: true,
            unused: false,
            warning: null,
            problems: [],
          },
        ],
        problems: [],
      },
    ];

    const roleView = (roles: JsonValue[] = ROLES, over: Json = {}) => view({ tiers: TIERS, tiersProblems: [], roles, ...over });

    it("displays declared roles with metadata, fallback info, doctor problems, catalog problems and unused bindings", async () => {
      await setup({ workflow: vi.fn(async () => roleView()), models: vi.fn(async () => MODELS) });
      const sec = section("Roles");
      const widgets = within(sec).getByRole("group", { name: /Widgets acme\/widgets/ });
      const design = widgets.querySelector('[data-role="design"]') as HTMLElement;
      expect(design).toHaveTextContent("System architect");
      expect(design).toHaveTextContent("worker side");
      expect(design).toHaveTextContent("tier senior");
      expect(design).toHaveTextContent("Needs: long-context, reasoning");
      expect(design).toHaveTextContent("2 seats · 2 families");
      expect(design).toHaveTextContent("Fallback to models.worker");
      expect(design).toHaveTextContent("default · via models.worker");
      expect(design).toHaveTextContent("the built-in default for tier senior cannot run");
      expect(within(design).getByText("role design: needs 2 families")).toHaveClass("wf-err");
      expect(within(design).getByText("role design: single family only")).toHaveClass("wf-warn");
      expect(within(design).getByRole("button", { name: "Bind role design for acme/widgets" })).toBeInTheDocument();
      expect(within(design).queryByRole("button", { name: /Clear role design/ })).toBeNull();

      const security = widgets.querySelector('[data-role="security"]') as HTMLElement;
      expect(security).toHaveTextContent("pool opus");
      expect(security).toHaveTextContent("role binding · via roles.security");
      expect(within(security).getByRole("button", { name: "Edit role security for acme/widgets" })).toBeInTheDocument();
      expect(within(security).getByRole("button", { name: "Clear role security for acme/widgets" })).toBeInTheDocument();

      const legacy = widgets.querySelector('[data-unused-role="legacy"]') as HTMLElement;
      expect(legacy).toHaveTextContent("unused binding");
      expect(legacy).toHaveTextContent("declares no role 'legacy'");
      expect(within(legacy).getByRole("button", { name: "Clear binding legacy for acme/widgets" })).toBeInTheDocument();

      const badRole = widgets.querySelector('[data-unused-role="bad role"]') as HTMLElement;
      expect(badRole).toHaveTextContent("(fix its name in the file)");
      expect(within(badRole).queryByRole("button")).toBeNull();

      const broken = within(sec).getByRole("group", { name: "Broken" });
      expect(within(broken).getByText(".inspan.json: expected value at line 1")).toHaveClass("wf-err");
      expect(broken).toHaveTextContent("No git origin remote");

      const dup = within(sec).getByRole("group", { name: "Acme/Widgets" });
      expect(dup).toHaveTextContent("saved only");
      expect(within(dup).getByRole("button", { name: "Clear binding design for Acme/Widgets" })).toBeInTheDocument();
    });

    it("binds a role to a tier, edits via fallback list, and clears bindings", async () => {
      const put = vi.fn(async () => roleView(ROLES, { modelsRev: 2 }));
      const clear = vi.fn(async () => roleView(ROLES, { modelsRev: 3 }));
      const { user } = await setup({ workflow: vi.fn(async () => roleView()), models: vi.fn(async () => MODELS), putRepoRole: put, clearRepoRole: clear });
      const sec = section("Roles");

      // Bind unbound role to custom tier "deep"
      await user.click(within(sec).getByRole("button", { name: "Bind role design for acme/widgets" }));
      const ed = within(sec).getByRole("group", { name: "Edit role design for acme/widgets" });
      await user.click(within(ed).getByRole("button", { name: "Tier" }));
      await user.selectOptions(within(ed).getByRole("combobox", { name: "Tier" }), "deep");
      expect(ed).toHaveTextContent("Resolves to pool opus (user tier).");
      await user.click(within(ed).getByRole("button", { name: "Save role binding" }));
      expect(put).toHaveBeenCalledWith("acme/widgets", "design", { tier: "deep" }, 1, "s1");
      expect(await within(sec).findByText("Saved role design for acme/widgets.")).toBeInTheDocument();

      // Edit bound pool role into a 2-entry fallback list
      await user.click(within(sec).getByRole("button", { name: "Edit role security for acme/widgets" }));
      const secEd = within(sec).getByRole("group", { name: "Edit role security for acme/widgets" });
      await user.click(within(secEd).getByRole("button", { name: "Fallback list" }));
      await user.click(within(secEd).getByRole("button", { name: "Add entry" }));
      await user.click(within(secEd).getByRole("button", { name: "Save role binding" }));
      expect(put).toHaveBeenLastCalledWith(
        "acme/widgets",
        "security",
        [
          { mode: "pool", pool: "opus" },
          { mode: "model", provider: "codex-a", model: "gpt-6.2-sol" },
        ],
        2,
        "s1",
      );

      // Clear unused binding on duplicate saved-only repo
      await user.click(within(sec).getByRole("button", { name: "Clear binding design for Acme/Widgets" }));
      expect(clear).toHaveBeenCalledWith("Acme/Widgets", "design", 2, "s1");
      expect(await within(sec).findByText("Cleared role design for Acme/Widgets.")).toBeInTheDocument();
    });

    it("reloads on 409 conflict and retries with the reloaded revision", async () => {
      let puts = 0;
      const put = vi.fn(async () => {
        puts += 1;
        if (puts === 1) throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
        return roleView(ROLES, { modelsRev: 4 });
      });
      let reads = 0;
      const read = vi.fn(async () => roleView(ROLES, { modelsRev: (reads += 1) > 1 ? 3 : 1 }));
      const { user } = await setup({ workflow: read, models: vi.fn(async () => MODELS), putRepoRole: put });
      const sec = section("Roles");
      await user.click(within(sec).getByRole("button", { name: "Edit role security for acme/widgets" }));
      const ed = within(sec).getByRole("group", { name: "Edit role security for acme/widgets" });
      await user.click(within(ed).getByRole("button", { name: "Save role binding" }));
      expect(await within(ed).findByText(/changed since Settings loaded it/)).toHaveAttribute("data-tone", "bad");
      await user.click(within(ed).getByRole("button", { name: "Save role binding" }));
      expect(put).toHaveBeenLastCalledWith("acme/widgets", "security", { mode: "pool", pool: "opus" }, 3, "s1");
    });

    it("offers Clear on a declared role with an explicit null binding and anchors one editor per checkout", async () => {
      const multiRoles: JsonValue[] = [
        {
          projectId: "p-a",
          title: "Widgets A",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "design",
              description: "Checkout A architect",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              set: true,
              binding: null,
              source: "built-in tier",
              via: "tiers.senior",
              target: "claude-opus-5-5 effort high",
              line: "",
              info: [],
              problems: ['workflow.json.repos["acme/widgets"].roles.design: must be an object or list'],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
        {
          projectId: "p-b",
          title: "Widgets B",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "design",
              description: "Checkout B architect",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              set: true,
              binding: null,
              source: "built-in tier",
              via: "tiers.senior",
              target: "claude-opus-5-5 effort high",
              line: "",
              info: [],
              problems: ['workflow.json.repos["acme/widgets"].roles.design: must be an object or list'],
              warnings: [],
            },
            {
              role: "audit",
              description: "Checkout B auditor",
              side: "reviewer",
              needs: [],
              tier: null,
              seats: 1,
              minFamilies: 1,
              set: false,
              binding: null,
              source: "default",
              via: "models.reviewer",
              target: "unset",
              line: "",
              info: [],
              problems: [],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
      ];
      let puts = 0;
      const put = vi.fn(async () => {
        puts += 1;
        if (puts === 1) throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
        return roleView(multiRoles, { modelsRev: 4 });
      });
      const clear = vi.fn(async () => roleView(multiRoles, { modelsRev: 2 }));
      let reads = 0;
      const read = vi.fn(async () => roleView(multiRoles, { modelsRev: (reads += 1) > 1 ? 3 : 1 }));
      const { user } = await setup({ workflow: read, models: vi.fn(async () => MODELS), putRepoRole: put, clearRepoRole: clear });
      const sec = section("Roles");

      // Explicit null binding renders Edit + Clear + Saved binding: null + Built-in default badge (S12).
      const groupA = within(sec).getByRole("group", { name: "Widgets A acme/widgets" });
      const groupB = within(sec).getByRole("group", { name: "Widgets B acme/widgets" });
      expect(groupA).toHaveTextContent("Saved binding: null");
      expect(groupA).toHaveTextContent("Built-in default");
      expect(within(groupA).getByRole("button", { name: "Clear role design for acme/widgets" })).toBeInTheDocument();

      // Clicking Edit in checkout B mounts only ONE editor (inside checkout B, not A).
      await user.click(within(groupB).getByRole("button", { name: "Edit role design for acme/widgets" }));
      expect(within(sec).getAllByRole("group", { name: "Edit role design for acme/widgets" })).toHaveLength(1);
      expect(within(groupA).queryByRole("group", { name: "Edit role design for acme/widgets" })).toBeNull();
      expect(within(groupB).getByRole("group", { name: "Edit role design for acme/widgets" })).toBeInTheDocument();

      // Clear deletes the explicit null leaf.
      await user.click(within(groupA).getByRole("button", { name: "Clear role design for acme/widgets" }));
      expect(clear).toHaveBeenCalledWith("acme/widgets", "design", 1, "s1");

      // Role declared only in checkout B survives a 409 conflict reload and retries at the reloaded rev.
      await user.click(within(groupB).getByRole("button", { name: "Bind role audit for acme/widgets" }));
      const auditEd = within(groupB).getByRole("group", { name: "Edit role audit for acme/widgets" });
      await user.click(within(auditEd).getByRole("button", { name: "Save role binding" }));
      expect(await within(auditEd).findByText(/changed since Settings loaded it/)).toHaveAttribute("data-tone", "bad");
      await user.click(within(auditEd).getByRole("button", { name: "Save role binding" }));
      expect(put).toHaveBeenLastCalledWith("acme/widgets", "audit", { mode: "model", provider: "codex-a", model: "gpt-6.2-sol" }, 3, "s1");
    });

    it("keeps a role draft open when a 409 reload returns projectsError", async () => {
      const put = vi.fn(async () => {
        throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
      });
      let reads = 0;
      const read = vi.fn(async () =>
        (reads += 1) > 1 ? roleView([], { modelsRev: 3, projectsError: "T3 offline" }) : roleView(ROLES, { modelsRev: 1 }),
      );
      const { user } = await setup({ workflow: read, models: vi.fn(async () => MODELS), putRepoRole: put });
      const sec = section("Roles");
      await user.click(within(sec).getByRole("button", { name: "Edit role security for acme/widgets" }));
      const ed = within(sec).getByRole("group", { name: "Edit role security for acme/widgets" });
      await user.click(within(ed).getByRole("button", { name: "Save role binding" }));
      const recovered = await within(sec).findByRole("group", { name: "Edit role security for acme/widgets" });
      expect(recovered).toHaveTextContent(/T3 projects could not load/);
      expect(within(recovered).getByRole("button", { name: "Save role binding" })).toBeDisabled();
    });

    it("keeps a role draft open across a 409 reload when its original checkout disappears but another checkout still declares it", async () => {
      const checkoutA: JsonValue = {
        projectId: "p-a",
        title: "Widgets A",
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
            set: false,
            binding: null,
            source: "built-in tier",
            via: "tiers.senior",
            target: "claude-opus-5-5 effort high",
            line: "",
            info: [],
            problems: [],
            warnings: [],
          },
        ],
        unusedBindings: [],
        problems: [],
      };
      const checkoutB: JsonValue = { ...(checkoutA as object), projectId: "p-b", title: "Widgets B" };
      let puts = 0;
      const put = vi.fn(async () => {
        puts += 1;
        if (puts === 1) throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
        return roleView([checkoutB], { modelsRev: 4 });
      });
      let reads = 0;
      const read = vi.fn(async () =>
        (reads += 1) === 1 ? roleView([checkoutA, checkoutB], { modelsRev: 1 }) : roleView([checkoutB], { modelsRev: 3 }),
      );
      const { user } = await setup({ workflow: read, models: vi.fn(async () => MODELS), putRepoRole: put });
      const sec = section("Roles");
      const groupA = within(sec).getByRole("group", { name: "Widgets A acme/widgets" });
      await user.click(within(groupA).getByRole("button", { name: "Bind role design for acme/widgets" }));
      const edA = within(groupA).getByRole("group", { name: "Edit role design for acme/widgets" });
      await user.click(within(edA).getByRole("button", { name: "Tier" }));
      await user.click(within(edA).getByRole("button", { name: "Save role binding" }));

      // Checkout A is gone after reload, but the draft re-anchors cleanly inside Checkout B.
      const groupB = within(sec).getByRole("group", { name: "Widgets B acme/widgets" });
      const edB = await within(groupB).findByRole("group", { name: "Edit role design for acme/widgets" });
      expect(within(edB).getByRole("button", { name: "Save role binding" })).not.toBeDisabled();
      await user.click(within(edB).getByRole("button", { name: "Save role binding" }));
      expect(put).toHaveBeenLastCalledWith("acme/widgets", "design", { tier: "senior" }, 3, "s1");
    });

    it("freezes an open role editor while Clear is in flight and reports malformed remaining tiers accurately on Reset", async () => {
      const pendingClear = deferred<Json>();
      const clearRole = vi.fn(() => pendingClear.promise);
      const resetTier = vi.fn(async () =>
        roleView(ROLES, {
          modelsRev: 2,
          tiers: [
            {
              name: "Senior",
              builtin: true,
              set: true,
              editable: true,
              value: "bad",
              default: { model: "claude-opus-5-5", effort: "high" },
              defaultLine: "claude-opus-5-5 effort high",
              source: "built-in tier",
              target: "claude-opus-5-5 effort high",
              line: "claude-opus-5-5 effort high",
              problems: ["tiers.Senior: invalid"],
            },
          ],
        }),
      );
      const initial = roleView(ROLES, {
        modelsRev: 1,
        tiers: [
          {
            name: "senior",
            builtin: true,
            set: true,
            editable: true,
            value: { model: "gpt-6.2-sol" },
            default: { model: "claude-opus-5-5", effort: "high" },
            defaultLine: "claude-opus-5-5 effort high",
            source: "user tier",
            target: "gpt-6.2-sol",
            line: "gpt-6.2-sol",
            problems: [],
          },
          {
            name: "Senior",
            builtin: true,
            set: true,
            editable: true,
            value: "bad",
            default: { model: "claude-opus-5-5", effort: "high" },
            defaultLine: "claude-opus-5-5 effort high",
            source: "built-in tier",
            target: "claude-opus-5-5 effort high",
            line: "claude-opus-5-5 effort high",
            problems: ["tiers.Senior: invalid"],
          },
        ],
      });
      const { user } = await setup({
        workflow: vi.fn(async () => initial),
        models: vi.fn(async () => MODELS),
        clearRepoRole: clearRole,
        clearWorkflowTier: resetTier,
      });

      // S8: Resetting senior while malformed Senior remains does not claim Senior overrides the tier.
      const tiersSec = section("Tiers");
      await user.click(within(tiersSec).getByRole("button", { name: "Reset tier senior" }));
      expect(await within(tiersSec).findByText("Removed tier senior; Senior is still saved in workflow.json (built-in default).")).toBeInTheDocument();

      // S9: Clicking Clear while the same role's editor is open freezes the editor until Clear finishes.
      const rolesSec = section("Roles");
      await user.click(within(rolesSec).getByRole("button", { name: "Edit role security for acme/widgets" }));
      const ed = within(rolesSec).getByRole("group", { name: "Edit role security for acme/widgets" });
      await user.click(within(rolesSec).getByRole("button", { name: "Clear role security for acme/widgets" }));
      expect(ed.querySelector(".wf-fields")).toHaveAttribute("inert");
      expect(within(ed).getByRole("button", { name: "Save role binding" })).toBeDisabled();
      expect(within(ed).getByRole("button", { name: "Cancel" })).toBeDisabled();

      await act(async () => {
        pendingClear.resolve(roleView(ROLES, { modelsRev: 3 }));
      });
      await waitFor(() => expect(within(rolesSec).queryByRole("group", { name: "Edit role security for acme/widgets" })).toBeNull());
    });

    it("renders empty-string tier and unused role keys read-only with their problems and labels colliding driver-wide instances", async () => {
      const collidingModels = {
        instanceLabels: { codex: "Codex", "codex-b": "Codex B" },
        providers: [
          { id: "codex", driver: "codex", models: [{ id: "gpt-6.2-sol", efforts: ["high"], defaultEffort: "high" }] },
          { id: "codex-b", driver: "codex", models: [{ id: "o3", efforts: ["high"], defaultEffort: "high" }] },
        ],
        pools: [],
      };
      const withEmpty = roleView(
        [
          {
            projectId: null,
            title: null,
            repo: "acme/widgets",
            key: "acme/widgets",
            editable: true,
            catalog: null,
            roles: [],
            unusedBindings: [
              {
                role: "",
                editable: false,
                unused: false,
                binding: { tier: "senior" },
                warning: null,
                problems: ['repos["acme/widgets"].roles."": role name cannot be empty'],
              },
            ],
            problems: [],
          },
        ],
        {
          tiers: [
            {
              name: "",
              builtin: false,
              set: true,
              editable: false,
              value: { model: "gpt-6.2-sol" },
              default: null,
              defaultLine: null,
              source: "inactive",
              target: "",
              line: "",
              problems: ['tiers."": tier name cannot be empty'],
            },
            {
              name: "senior",
              builtin: true,
              set: false,
              editable: true,
              value: null,
              default: { provider: "codex", model: "o3", effort: "high" },
              defaultLine: "codex o3 effort high",
              source: "built-in tier",
              target: "codex o3 effort high",
              line: "codex o3 effort high",
              problems: [],
            },
          ],
        },
      );
      const { user } = await setup({ workflow: vi.fn(async () => withEmpty), models: vi.fn(async () => collidingModels) });

      const tiersSec = section("Tiers");
      expect(tiersSec).toHaveTextContent("(empty name)");
      expect(tiersSec).toHaveTextContent("(fix its name in the file)");
      expect(tiersSec).toHaveTextContent('tiers."": tier name cannot be empty');

      const rolesSec = section("Roles");
      expect(rolesSec).toHaveTextContent("(empty name)");
      expect(rolesSec).toHaveTextContent('repos["acme/widgets"].roles."": role name cannot be empty');

      // Selecting an instance whose ID equals its driver kind labels it driver-wide and shows models from all matching instances.
      await user.click(within(tiersSec).getByRole("button", { name: "Override tier senior" }));
      const ed = within(tiersSec).getByRole("group", { name: "Override tier senior" });
      expect(within(ed).getByRole("combobox", { name: "Instance" })).toHaveDisplayValue("Codex (any codex instance)");
      expect(within(ed).getByRole("combobox", { name: "Model" })).toHaveValue("o3");
      expect(ed).toHaveTextContent("Matches any enabled codex instance offering this model.");
    });

    it("blocks switching rows while an editor is open (S13) and reads effective.binding for malformed tier+pool bindings (S12)", async () => {
      const mixedRoleView = roleView([
        {
          projectId: "p-1",
          title: "Widgets",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "fast-check",
              description: "Quick check",
              side: "reviewer",
              needs: [],
              tier: "fast",
              seats: 1,
              minFamilies: 1,
              set: true,
              binding: { tier: "fast", pool: "opus" },
              effective: { binding: null },
              source: "built-in tier",
              via: "tiers.fast",
              target: "gpt-6.2-sol",
              line: "",
              info: [],
              problems: ['repos["acme/widgets"].roles.fast-check: tier stands alone'],
              warnings: [],
            },
            {
              role: "design",
              description: "Architect",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              set: false,
              binding: null,
              effective: { binding: null },
              source: "built-in tier",
              via: "tiers.senior",
              target: "claude-opus-5-5 effort high",
              line: "",
              info: [],
              problems: [],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
      ]);
      const { user } = await setup({ workflow: vi.fn(async () => mixedRoleView), models: vi.fn(async () => MODELS) });

      // S12: invalid saved binding {tier, pool} falling back to declared built-in tier shows Built-in default + raw saved binding.
      const rolesSec = section("Roles");
      const fastRow = rolesSec.querySelector('[data-role="fast-check"]') as HTMLElement;
      expect(fastRow).toHaveTextContent("Built-in default");
      expect(fastRow).toHaveTextContent('Saved binding: {"tier":"fast","pool":"opus"}');

      // S13: opening a tier editor disables Override/Edit on other tier rows until Cancel.
      const tiersSec = section("Tiers");
      await user.click(within(tiersSec).getByRole("button", { name: "Add tier" }));
      expect(within(tiersSec).getByRole("button", { name: "Override tier senior" })).toBeDisabled();
      await user.click(within(tiersSec).getByRole("button", { name: "Cancel" }));
      expect(within(tiersSec).getByRole("button", { name: "Override tier senior" })).not.toBeDisabled();

      // S13: opening a role editor disables Bind/Edit on other role rows until Cancel.
      await user.click(within(rolesSec).getByRole("button", { name: "Bind role design for acme/widgets" }));
      expect(within(rolesSec).getByRole("button", { name: "Edit role fast-check for acme/widgets" })).toBeDisabled();
      await user.click(within(rolesSec).getByRole("button", { name: "Cancel" }));
      expect(within(rolesSec).getByRole("button", { name: "Edit role fast-check for acme/widgets" })).not.toBeDisabled();
    });

    it("freezes case-matching role editor during Clear (S15) and keeps draft detached on 409 removal (S16)", async () => {
      const pendingClear = deferred<Json>();
      const clearRole = vi.fn(() => pendingClear.promise);
      const putRole = vi.fn(async () => {
        throw new ApiError("http", "the workflow config changed since Settings loaded it", 409);
      });
      const twoCaseCheckouts: JsonValue[] = [
        {
          projectId: "p-a",
          title: "Widgets A",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "design",
              description: "Checkout A",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              set: true,
              binding: { tier: "senior" },
              effective: { binding: { tier: "senior" } },
              source: "built-in tier",
              via: "tiers.senior",
              target: "claude-opus-5-5 effort high",
              line: "",
              info: [],
              problems: [],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
        {
          projectId: "p-b",
          title: "Widgets B",
          repo: "acme/widgets",
          key: "acme/widgets",
          editable: true,
          catalog: ".inspan.json",
          roles: [
            {
              role: "Design",
              description: "Checkout B",
              side: "worker",
              needs: [],
              tier: "senior",
              seats: 1,
              minFamilies: 1,
              set: true,
              binding: { tier: "senior" },
              effective: { binding: { tier: "senior" } },
              source: "built-in tier",
              via: "tiers.senior",
              target: "claude-opus-5-5 effort high",
              line: "",
              info: [],
              problems: [],
              warnings: [],
            },
          ],
          unusedBindings: [],
          problems: [],
        },
      ];
      let reads = 0;
      const read = vi.fn(async () => ((reads += 1) === 1 ? roleView(twoCaseCheckouts, { modelsRev: 1 }) : roleView([], { modelsRev: 3 })));
      const { user } = await setup({ workflow: read, models: vi.fn(async () => MODELS), putRepoRole: putRole, clearRepoRole: clearRole });
      const rolesSec = section("Roles");

      // S15: clearing Design while editing design freezes the design editor so Save cannot race.
      const groupA = within(rolesSec).getByRole("group", { name: "Widgets A acme/widgets" });
      const groupB = within(rolesSec).getByRole("group", { name: "Widgets B acme/widgets" });
      await user.click(within(groupA).getByRole("button", { name: "Edit role design for acme/widgets" }));
      const ed = within(groupA).getByRole("group", { name: "Edit role design for acme/widgets" });
      await user.click(within(groupB).getByRole("button", { name: "Clear role Design for acme/widgets" }));
      expect(ed.querySelector(".wf-fields")).toHaveAttribute("inert");
      expect(within(ed).getByRole("button", { name: "Save role binding" })).toBeDisabled();

      // Resolving Clear where design is now unset closes the untouched editor.
      const unsetA = { ...(twoCaseCheckouts[0] as object), roles: [{ ...((twoCaseCheckouts[0] as Json).roles as Json[])[0], set: false, binding: null, effective: { binding: null } }] };
      await act(async () => {
        pendingClear.resolve(roleView([unsetA as JsonValue], { modelsRev: 2 }));
      });
      await waitFor(() => expect(within(rolesSec).queryByRole("group", { name: "Edit role design for acme/widgets" })).toBeNull());

      // S16: a 409 reload where the role disappeared from all projects keeps the draft in the detached recovery editor with Save disabled.
      await user.click(within(rolesSec).getByRole("button", { name: "Bind role design for acme/widgets" }));
      const ed2 = within(rolesSec).getByRole("group", { name: "Edit role design for acme/widgets" });
      await user.click(within(ed2).getByRole("button", { name: "Tier" }));
      await user.click(within(ed2).getByRole("button", { name: "Save role binding" }));
      const detached = await within(rolesSec).findByRole("group", { name: "Edit role design for acme/widgets" });
      expect(detached).toHaveTextContent(/no longer listed in the current projects/);
      expect(within(detached).getByRole("button", { name: "Save role binding" })).toBeDisabled();
      expect(within(detached).getByRole("button", { name: "Tier" })).toHaveAttribute("aria-pressed", "true");
    });
  });
});
