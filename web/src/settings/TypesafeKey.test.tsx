import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { TypesafeKeyStatus } from "../api/generated/TypesafeKeyStatus";
import type { TypesafeKeyTest } from "../api/generated/TypesafeKeyTest";
import { renderWithStore } from "../shell/harness";
import { TypesafeKey } from "./TypesafeKey";
import { keyLine, testHint, testLine } from "./typesafeKey";

const MARKER = "tsk-SYNTHETIC-MARKER-1216";

function st(over: Partial<TypesafeKeyStatus> = {}): TypesafeKeyStatus {
  return { state: "notSet", source: null, editable: true, enabled: true, problem: null, ...over };
}

function setup(first: TypesafeKeyStatus, props: { held?: boolean } = {}, api: Record<string, unknown> = {}) {
  const typesafeKey = vi.fn(async () => first);
  const putTypesafeKey = vi.fn(async () => st({ state: "set", source: "managed" }));
  const clearTypesafeKey = vi.fn(async () => st());
  const testTypesafeKey = vi.fn(async (): Promise<TypesafeKeyTest> => ({ ok: true, code: null, message: "ok", model: "jev-1.16.0", latencyMs: 42 }));
  const onSaving = vi.fn();
  const onSaved = vi.fn();
  renderWithStore(<TypesafeKey active held={props.held ?? false} onSaving={onSaving} onSaved={onSaved} />, {
    api: { typesafeKey, putTypesafeKey, clearTypesafeKey, testTypesafeKey, ...api },
  });
  return { typesafeKey, putTypesafeKey, clearTypesafeKey, testTypesafeKey, onSaving, onSaved };
}

const keyBox = () => screen.getByLabelText(/API key/, { selector: "input" }) as HTMLInputElement;
const state = () => document.getElementById("typesafe-key-state")?.textContent ?? "";

describe("TypesafeKey", () => {
  it("sets a key through a write-only field and never keeps it on the page", async () => {
    const user = userEvent.setup();
    const s = setup(st());
    await waitFor(() => expect(state()).toBe("Not set."));
    expect(keyBox()).toHaveAttribute("type", "password");
    expect(keyBox()).toHaveAttribute("autocomplete", "new-password");
    expect(screen.getByRole("button", { name: "Save key" })).toBeDisabled();
    await user.type(keyBox(), MARKER);
    await user.click(screen.getByRole("button", { name: "Save key" }));
    await waitFor(() => expect(s.putTypesafeKey).toHaveBeenCalledWith(MARKER));
    await waitFor(() => expect(state()).toMatch(/^Set\. Inspan keeps it in its own key file/));
    expect(keyBox().value).toBe("");
    expect(document.body.innerHTML).not.toContain(MARKER);
    expect(s.onSaving).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(s.onSaved).toHaveBeenCalledTimes(1));
    expect(screen.getByRole("button", { name: "Replace key" })).toBeDisabled();
  });

  it("holds the key while the dialog has unsaved changes", async () => {
    setup(st({ state: "set", source: "managed" }), { held: true });
    await waitFor(() => expect(state()).toMatch(/^Set\./));
    expect(keyBox()).toBeDisabled();
    expect(screen.getByRole("button", { name: "Remove key" })).toBeDisabled();
    expect(screen.getByText("Save or discard your other changes before you change the key.")).toBeVisible();
  });

  it("removes a managed key only after confirmation", async () => {
    const user = userEvent.setup();
    const s = setup(st({ state: "set", source: "managed" }));
    await user.click(await screen.findByRole("button", { name: "Remove key" }));
    expect(screen.getByRole("button", { name: "Keep the key" })).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "Keep the key" }));
    expect(s.clearTypesafeKey).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Remove key" }));
    await user.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(s.clearTypesafeKey).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(state()).toBe("Not set."));
    expect(screen.queryByRole("button", { name: "Remove key" })).toBeNull();
  });

  it("saves nothing while removal waits for confirmation, and shows a failed removal", async () => {
    const user = userEvent.setup();
    const refused = vi.fn(async () => {
      throw new ApiError("http", "deleting the key file failed", 500, null);
    });
    const s = setup(st({ state: "set", source: "managed" }), {}, { clearTypesafeKey: refused });
    await user.type(await screen.findByLabelText(/API key/, { selector: "input" }), MARKER);
    await user.click(screen.getByRole("button", { name: "Remove key" }));
    expect(keyBox()).toBeDisabled();
    await user.type(keyBox(), "{Enter}");
    expect(s.putTypesafeKey).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("deleting the key file failed")).toBeVisible();
    expect(screen.getByRole("button", { name: "Remove key" })).toBeVisible();
  });

  it("shows where an external key comes from and offers no replace or remove", async () => {
    setup(st({ state: "set", source: "env", editable: false }));
    await waitFor(() => expect(state()).toMatch(/environment variable/));
    expect(keyBox()).toBeDisabled();
    expect(screen.getByRole("button", { name: "Replace key" })).toBeDisabled();
    expect(screen.queryByRole("button", { name: "Remove key" })).toBeNull();
    expect(screen.getByRole("button", { name: "Test key" })).toBeEnabled();
  });

  it("keeps the key and says why when a save fails", async () => {
    const user = userEvent.setup();
    const refused = vi.fn(async () => {
      throw new ApiError("http", "typesafe.apiKey reads the key from a file inspan does not manage", 409, null);
    });
    const s = setup(st(), {}, { putTypesafeKey: refused });
    await waitFor(() => expect(state()).toBe("Not set."));
    await user.type(keyBox(), MARKER);
    await user.click(screen.getByRole("button", { name: "Save key" }));
    expect(await screen.findByText(/does not manage/)).toBeVisible();
    expect(state()).toBe("Not set.");
    await waitFor(() => expect(s.onSaved).toHaveBeenCalledTimes(1));
  });

  it("tests the key only while TypeSafe is on", async () => {
    const off = setup(st({ state: "set", source: "managed", enabled: false }));
    expect(await screen.findByText("Turn TypeSafe on and save the settings to test the key.")).toBeVisible();
    expect(screen.getByRole("button", { name: "Test key" })).toBeDisabled();
    expect(off.testTypesafeKey).not.toHaveBeenCalled();
  });

  it("shows a test's answer or its error code", async () => {
    const user = userEvent.setup();
    const failing = vi.fn(async (): Promise<TypesafeKeyTest> => ({ ok: false, code: "unauthorized", message: "TypeSafe refused the API key (HTTP 401)", model: null, latencyMs: 9 }));
    setup(st({ state: "set", source: "managed" }), {}, { testTypesafeKey: failing });
    await user.click(await screen.findByRole("button", { name: "Test key" }));
    expect(await screen.findByText("TypeSafe refused the API key (HTTP 401) (unauthorized)")).toBeVisible();
  });
});

describe("TypesafeKey reload", () => {
  it("reads the status again when the settings file changes, so a saved switch shows at once", async () => {
    const typesafeKey = vi.fn(async () => st({ state: "set", source: "managed", enabled: false }));
    function Host() {
      const [revision, setRevision] = useState("r1");
      return (
        <>
          <button type="button" onClick={() => setRevision("r2")}>
            Saved
          </button>
          <TypesafeKey active held={false} revision={revision} />
        </>
      );
    }
    renderWithStore(<Host />, { api: { typesafeKey } });
    expect(await screen.findByText("Turn TypeSafe on and save the settings to test the key.")).toBeVisible();
    typesafeKey.mockResolvedValue(st({ state: "set", source: "managed", enabled: true }));
    await userEvent.setup().click(screen.getByRole("button", { name: "Saved" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Test key" })).toBeEnabled());
    expect(typesafeKey).toHaveBeenCalledTimes(2);
  });

  it("keeps a failed removal's error when the status reloads, and offers Remove key for the file left behind", async () => {
    const typesafeKey = vi.fn(async () => st({ state: "set", source: "managed" }));
    const clearTypesafeKey = vi.fn(async () => {
      throw new ApiError("http", "deleting the key file failed", 500, null);
    });
    function Host() {
      const [revision, setRevision] = useState("r1");
      return <TypesafeKey active held={false} revision={revision} onSaved={() => setRevision("r2")} />;
    }
    renderWithStore(<Host />, { api: { typesafeKey, clearTypesafeKey } });
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: "Remove key" }));
    typesafeKey.mockResolvedValue(st({ state: "notSet", source: "managed" }));
    await user.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(typesafeKey).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(state()).toMatch(/^Not set\. A key file inspan wrote is still on disk/));
    expect(screen.getByText("deleting the key file failed")).toBeVisible();
    expect(screen.getByRole("button", { name: "Remove key" })).toBeEnabled();
  });
});

describe("TypesafeKey after a failed reload", () => {
  it("keeps the status a save returned when the reload after it fails", async () => {
    const typesafeKey = vi.fn(async () => st());
    const putTypesafeKey = vi.fn(async () => st({ state: "set", source: "managed" }));
    function Host() {
      const [revision, setRevision] = useState("r1");
      return <TypesafeKey active held={false} revision={revision} onSaved={() => setRevision("r2")} />;
    }
    renderWithStore(<Host />, { api: { typesafeKey, putTypesafeKey } });
    const user = userEvent.setup();
    await waitFor(() => expect(state()).toBe("Not set."));
    typesafeKey.mockRejectedValue(new ApiError("http", "offline", 503, null));
    await user.type(keyBox(), MARKER);
    await user.click(screen.getByRole("button", { name: "Save key" }));
    await waitFor(() => expect(typesafeKey).toHaveBeenCalledTimes(2));
    expect(await screen.findByText(/^Could not read the key status/)).toHaveAttribute("aria-live", "polite");
    expect(state()).toMatch(/^Set\. Inspan keeps it in its own key file/);
    expect(screen.getByText("Key saved.")).toBeVisible();
  });
});

describe("typesafe key lines", () => {
  it("names the state and source without any key", () => {
    expect(keyLine(st())).toEqual({ text: "Not set.", tone: "" });
    expect(keyLine(st({ source: "managed" })).text).toMatch(/still on disk; Remove key deletes it/);
    expect(keyLine(st({ state: "set", source: "file" })).text).toMatch(/file inspan does not manage/);
    const unreadable = keyLine(st({ state: "unreadable", source: "managed", problem: "typesafe.apiKey: cannot read file ~/k: NotFound" }));
    expect(unreadable).toEqual({ text: "Unreadable. typesafe.apiKey: cannot read file ~/k: NotFound Inspan keeps it in its own key file.", tone: "bad" });
  });

  it("explains why a test is off", () => {
    expect(testHint(st({ enabled: false }))).toMatch(/Turn TypeSafe on/);
    expect(testHint(st())).toBe("Set a key to test it.");
    expect(testHint(st({ state: "unreadable", source: "env" }))).toBe("");
    expect(testLine({ ok: true, code: null, message: "", model: "jev-1.16.0", latencyMs: 12 }).text).toBe("TypeSafe accepted the key and answered with jev-1.16.0 in 12 ms.");
  });
});
