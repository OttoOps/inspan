import { act, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import { renderWithStore } from "../shell/harness";
import { boardState } from "../test/fixtures";
import { SettingsProvider, useSettings } from "./SettingsProvider";

function Access() {
  return <p>{useSettings().access}</p>;
}

describe("SettingsProvider", () => {
  it("gives a loopback page the full dialog without asking", () => {
    const settings = vi.fn(async () => {
      throw new Error("not called");
    });
    renderWithStore(
      <SettingsProvider loopback>
        <Access />
      </SettingsProvider>,
      { api: { settings } },
    );
    expect(screen.getByText("full")).toBeInTheDocument();
    expect(settings).not.toHaveBeenCalled();
  });

  it("asks a remote page once, after the board connects, and keeps the answer through reconnects", async () => {
    const settings = vi.fn(async () => {
      throw new ApiError("auth", "board settings are only allowed from loopback", 403, { error: "board settings are only allowed from loopback" });
    });
    const { sources, store } = renderWithStore(
      <SettingsProvider loopback={false}>
        <Access />
      </SettingsProvider>,
      { api: { settings } },
    );
    expect(screen.getByText("unknown")).toBeInTheDocument();
    await act(async () => sources.last().emit("state", boardState()));
    expect(await screen.findByText("models")).toBeInTheDocument();
    await act(async () => sources.last().fail());
    await act(async () => store.reconnect());
    await act(async () => sources.last().emit("state", boardState()));
    expect(settings).toHaveBeenCalledTimes(1);
    expect(store.getState().auth).toBeNull();
  });

  it("asks again when Settings opens after a transient failure", async () => {
    let fail = true;
    const settings = vi.fn(async () => {
      if (fail) throw new ApiError("http", "settings read failed", 500, { error: "settings read failed" });
      return { path: "", revision: "r1", file: {}, values: {}, defaults: {}, running: {}, restart: null, errors: [] };
    });
    function Open() {
      const s = useSettings();
      return (
        <button type="button" onClick={() => s.show()}>
          {s.access}
        </button>
      );
    }
    const { sources } = renderWithStore(
      <SettingsProvider loopback={false}>
        <Open />
      </SettingsProvider>,
      { api: { settings } },
    );
    await act(async () => sources.last().emit("state", boardState()));
    await waitFor(() => expect(settings).toHaveBeenCalledTimes(1));
    expect(screen.getByRole("button")).toHaveTextContent("unknown");
    fail = false;
    await act(async () => screen.getByRole("button").click());
    expect(await screen.findByRole("button", { name: "full" })).toBeInTheDocument();
    expect(settings).toHaveBeenCalledTimes(2);
  });

  it("asks again when Settings opened while a probe that then fails was in flight", async () => {
    const replies: { resolve: (v: unknown) => void; reject: (e: unknown) => void }[] = [];
    const settings = vi.fn(() => new Promise((resolve, reject) => replies.push({ resolve, reject })));
    function Open() {
      const s = useSettings();
      return (
        <button type="button" onClick={() => s.show()}>
          {s.access}
        </button>
      );
    }
    const { sources } = renderWithStore(
      <SettingsProvider loopback={false}>
        <Open />
      </SettingsProvider>,
      { api: { settings: settings as never } },
    );
    await act(async () => sources.last().emit("state", boardState()));
    await waitFor(() => expect(settings).toHaveBeenCalledTimes(1));
    await act(async () => screen.getByRole("button").click());
    expect(settings).toHaveBeenCalledTimes(1);
    await act(async () => replies[0]!.reject(new ApiError("http", "try again", 503, { error: "try again" })));
    expect(settings).toHaveBeenCalledTimes(2);
    await act(async () => replies[1]!.resolve({ path: "", revision: "r1", file: {}, values: {}, defaults: {}, running: {}, restart: null, errors: [] }));
    expect(screen.getByRole("button")).toHaveTextContent("full");
  });

  it("opens the full dialog for the board's owner over Tailscale", async () => {
    const settings = vi.fn(async () => ({ path: "", revision: "r1", file: {}, values: {}, defaults: {}, running: {}, restart: null, errors: [] }));
    const { sources } = renderWithStore(
      <SettingsProvider loopback={false}>
        <Access />
      </SettingsProvider>,
      { api: { settings } },
    );
    await act(async () => sources.last().emit("state", boardState()));
    expect(await screen.findByText("full")).toBeInTheDocument();
  });
});
