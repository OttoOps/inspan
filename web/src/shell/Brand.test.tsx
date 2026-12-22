import { act, fireEvent, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BoardStoreProvider } from "../store/react";
import { boardState } from "../test/fixtures";
import { BrandVersion, VERSION_HOVER_MS } from "./Brand";
import { renderWithStore } from "./harness";
import { useStripExclusive } from "./popover";

const service = boardState().service;
const offer = { current: "0.35.0", latest: "0.36.0", available: true, notes: null, command: "inspan update" };

function OtherPop({ open }: { open: boolean }) {
  useStripExclusive(open, () => {});
  return null;
}

async function setup(patch: Partial<typeof service> | null = {}) {
  const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
  const out = renderWithStore(
    <>
      <BrandVersion />
      <button type="button">Elsewhere</button>
    </>,
  );
  const emit = (next: Partial<typeof service>) => out.emit({ service: { ...service, ...next } });
  if (patch) await emit(patch);
  const button = screen.getByRole("button", { name: "Inspan version" });
  const wait = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));
  return { ...out, user, emit, button, wait };
}

const shown = () => screen.queryByRole("tooltip");

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("BrandVersion", () => {
  it("shows the running version after two seconds of hover and hides it when the pointer leaves", async () => {
    const { user, button, wait } = await setup();
    await user.hover(button);
    await wait(VERSION_HOVER_MS - 200);
    expect(shown()).toBeNull();
    await wait(300);
    expect(shown()).toHaveTextContent(/^Running Inspan 0\.35\.0$/);
    expect(button).toHaveAttribute("aria-expanded", "false");
    await user.unhover(button);
    expect(shown()).toBeNull();
  });

  it("shows nothing when the pointer leaves before the delay ends", async () => {
    const { user, button, wait } = await setup();
    await user.hover(button);
    await wait(VERSION_HOVER_MS / 2);
    await user.unhover(button);
    await wait(VERSION_HOVER_MS * 2);
    expect(shown()).toBeNull();
  });

  it("does not start the hover delay for a touch", async () => {
    const { button, wait } = await setup();
    fireEvent.pointerEnter(button, { pointerType: "touch" });
    await wait(VERSION_HOVER_MS * 2);
    expect(shown()).toBeNull();
  });

  it("opens at once on a click, stays open when the pointer leaves, and closes on a second click", async () => {
    const { user, button, wait } = await setup();
    await user.click(button);
    expect(shown()).toHaveTextContent(/^Running Inspan 0\.35\.0$/);
    expect(button).toHaveAttribute("aria-expanded", "true");
    expect(button).toHaveAttribute("aria-controls", shown()!.id);
    await user.unhover(button);
    expect(shown()).toBeInTheDocument();
    await user.click(button);
    expect(shown()).toBeNull();
    await wait(VERSION_HOVER_MS * 2);
    expect(shown()).toBeNull();
  });

  it("turns the hover version into the open one on a click", async () => {
    const { user, button, wait } = await setup();
    await user.hover(button);
    await wait(VERSION_HOVER_MS + 100);
    await user.click(button);
    await user.unhover(button);
    expect(shown()).toBeInTheDocument();
    expect(button).toHaveAttribute("aria-expanded", "true");
  });

  it.each(["{Enter}", " "])("opens and closes from the keyboard with %j", async (key) => {
    const { user, button } = await setup();
    await user.tab();
    expect(button).toHaveFocus();
    expect(shown()).toBeNull();
    await user.keyboard(key);
    expect(shown()).toHaveTextContent("Running Inspan 0.35.0");
    await user.keyboard(key);
    expect(shown()).toBeNull();
  });

  it("closes on Escape, keeps focus on the logo and takes the key from the board", async () => {
    const { user, button } = await setup();
    const board = vi.fn();
    document.addEventListener("keydown", board);
    await user.click(button);
    await user.click(shown()!);
    await user.keyboard("{Escape}");
    expect(shown()).toBeNull();
    expect(button).toHaveFocus();
    expect(board).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    expect(board).toHaveBeenCalledTimes(1);
    document.removeEventListener("keydown", board);
  });

  it("hides the hover version on Escape and leaves the key to the board when focus is elsewhere", async () => {
    const { user, button, wait } = await setup();
    const board = vi.fn();
    document.addEventListener("keydown", board);
    await user.hover(button);
    await wait(VERSION_HOVER_MS + 100);
    await user.keyboard("{Escape}");
    expect(shown()).toBeNull();
    expect(board).toHaveBeenCalledTimes(1);
    document.removeEventListener("keydown", board);
  });

  it("takes Escape from the board after a click on the hover version", async () => {
    const { user, button, wait } = await setup();
    const board = vi.fn();
    document.addEventListener("keydown", board);
    await user.hover(button);
    await wait(VERSION_HOVER_MS + 100);
    shown()!.focus();
    await user.keyboard("{Escape}");
    expect(shown()).toBeNull();
    expect(board).not.toHaveBeenCalled();
    document.removeEventListener("keydown", board);
  });

  it("closes on a press outside and when focus moves on", async () => {
    const { user, button } = await setup();
    await user.click(button);
    await user.click(document.body);
    expect(shown()).toBeNull();
    await user.click(button);
    await user.tab();
    expect(screen.getByRole("button", { name: "Elsewhere" })).toHaveFocus();
    expect(shown()).toBeNull();
  });

  it("closes when a telemetry strip popover opens", async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const ui = (open: boolean) => (
      <>
        <BrandVersion />
        <OtherPop open={open} />
      </>
    );
    const { view, store } = renderWithStore(ui(false));
    await user.click(screen.getByRole("button", { name: "Inspan version" }));
    expect(shown()).toBeInTheDocument();
    view.rerender(<BoardStoreProvider store={store}>{ui(true)}</BoardStoreProvider>);
    expect(shown()).toBeNull();
  });

  it("follows a service update while open and never names the offered release", async () => {
    const { user, emit, button } = await setup({ update: offer });
    await user.click(button);
    expect(shown()).toHaveTextContent(/^Running Inspan 0\.35\.0$/);
    await emit({ version: "0.36.0", update: { ...offer, latest: "0.37.0" } });
    expect(shown()).toHaveTextContent(/^Running Inspan 0\.36\.0$/);
  });

  it("reads the version to a screen reader from the closed button", async () => {
    const { button } = await setup();
    expect(button).toHaveAccessibleDescription("Running Inspan 0.35.0");
  });

  it("says so when the version is not known, even with a release on offer", async () => {
    const { user, emit, button } = await setup(null);
    await user.click(button);
    expect(shown()).toHaveTextContent("The running version is not known yet.");
    await emit({ version: "", update: offer });
    expect(shown()).toHaveTextContent("The running version is not known yet.");
  });

  it("calls the version running from the first snapshot, before the stream is live", async () => {
    const state = vi.fn(async () => boardState());
    renderWithStore(<BrandVersion />, { api: { state } });
    await act(async () => vi.advanceTimersByTimeAsync(0));
    expect(screen.getByRole("button", { name: "Inspan version" })).toHaveAccessibleDescription("Running Inspan 0.35.0");
  });

  it("calls the version last seen while the board is offline", async () => {
    const { user, sources, emit, button, wait } = await setup();
    await user.click(button);
    await act(async () => sources.last().fail());
    expect(shown()).toHaveTextContent(/^Last seen running Inspan 0\.35\.0$/);
    await wait(10_000);
    expect(sources.opened.length).toBeGreaterThan(1);
    await emit({ version: "0.36.0" });
    expect(shown()).toHaveTextContent(/^Running Inspan 0\.36\.0$/);
  });
});
