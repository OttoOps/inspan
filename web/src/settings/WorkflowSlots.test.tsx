import { act, screen, waitFor, within } from "@testing-library/react";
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
  return (
    <>
      <button type="button" onClick={() => setOn((v) => !v)}>
        Toggle workflow
      </button>
      <WorkflowSlots active={on} />
    </>
  );
}

async function setup(api: Partial<BoardApi> = {}, start = true) {
  const user = userEvent.setup();
  const out = renderWithStore(<Toggle start={start} />, { api: { workflow: vi.fn(async () => view()), ...api } });
  if (start) await screen.findByRole("heading", { name: "Review" });
  return { user, ...out };
}

const section = (name: string) => screen.getByRole("region", { name });

describe("WorkflowSlots", () => {
  it("loads and renders the four slots with current values, help and overrides", async () => {
    await setup();
    expect(screen.getByText("/cfg/inspan/config.json", { selector: "code" })).toBeInTheDocument();
    for (const name of ["Review", "Passes", "Credential renewal", "Delivery"]) expect(section(name)).toBeInTheDocument();
    const review = section("Review");
    expect(within(review).getByText("code-review [user]")).toBeInTheDocument();
    expect(within(review).getByText(/^The skill a worker runs on its branch/)).toBeInTheDocument();
    expect(within(review).getByRole("combobox", { name: "Reviewer" })).toHaveValue("code-review");
    expect(within(review).getByRole("listitem")).toHaveTextContent("inspan (o/inspan): .inspan.json sets sol-loop [.inspan.json]");
    expect(within(section("Passes")).getByText("No passes. Saving an empty list turns passes off; Clear returns to the default.")).toBeInTheDocument();
    expect(within(section("Passes")).getByRole("button", { name: "Clear" })).toBeDisabled();
    expect(within(section("Delivery")).getByRole("combobox", { name: "Mode" })).toHaveValue("merge");
  });

  it("saves the reviewer as none", async () => {
    const put = vi.fn(async () => view({}, { review: { set: true, value: null, line: "review: none [user]" } }));
    const { user } = await setup({ putWorkflowSlot: put });
    await user.selectOptions(screen.getByRole("combobox", { name: "Reviewer" }), "None: no review before the PR opens");
    await user.click(screen.getByRole("button", { name: "Save review" }));
    expect(put).toHaveBeenCalledWith("review", null);
    const review = section("Review");
    expect(within(review).getByRole("status")).toHaveTextContent("Saved.");
    expect(within(review).getByText("none [user]")).toBeInTheDocument();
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
    await user.click(within(review).getByRole("button", { name: "Clear" }));
    expect(clear).toHaveBeenCalledWith("review");
    expect(within(review).getByRole("status")).toHaveTextContent("Cleared.");
    expect(within(review).getByText("code-review [default]")).toBeInTheDocument();
    expect(within(review).getByRole("button", { name: "Clear" })).toBeDisabled();
    expect(within(review).getByRole("combobox", { name: "Reviewer" })).toHaveValue("");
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
    await user.selectOptions(screen.getByRole("combobox", { name: "Reviewer" }), "deploy");
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    await user.click(screen.getByRole("button", { name: "Toggle workflow" }));
    await waitFor(() => expect(workflow).toHaveBeenCalledTimes(2));
    expect(screen.getByRole("combobox", { name: "Reviewer" })).toHaveValue("deploy");
  });

  it("keeps an edit made while a save is in flight", async () => {
    const reply = deferred<JsonValue>();
    const put = vi.fn(() => reply.promise);
    const { user } = await setup({ putWorkflowSlot: put });
    const reviewer = screen.getByRole("combobox", { name: "Reviewer" });
    await user.selectOptions(reviewer, "deploy");
    await user.click(screen.getByRole("button", { name: "Save review" }));
    await user.selectOptions(reviewer, "no-comments");
    await act(async () => reply.resolve(view({}, { review: { set: true, value: "deploy", line: "review: deploy [user]" } })));
    expect(within(section("Review")).getByRole("status")).toHaveTextContent("Saved.");
    expect(screen.getByRole("combobox", { name: "Reviewer" })).toHaveValue("no-comments");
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
});
