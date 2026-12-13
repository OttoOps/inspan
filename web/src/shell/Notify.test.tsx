import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import { CTX_KEY } from "../filter/contexts";
import { FilterProvider } from "../filter/FilterProvider";
import { card } from "../test/fixtures";
import { memoryStorage, renderWithStore } from "./harness";
import { useNotifications } from "./Notify";

interface Shown {
  title: string;
  options: NotificationOptions | undefined;
}

class FakeNotification {
  static permission: NotificationPermission = "default";
  static grant: NotificationPermission = "granted";
  static throws = false;
  static shown: Shown[] = [];
  static requestPermission = vi.fn(async () => {
    FakeNotification.permission = FakeNotification.grant;
    return FakeNotification.permission;
  });

  constructor(title: string, options?: NotificationOptions) {
    if (FakeNotification.throws) throw new TypeError("Failed to construct 'Notification': Illegal constructor.");
    FakeNotification.shown.push({ title, options });
  }
}

let tabHidden = false;

beforeEach(() => {
  FakeNotification.permission = "default";
  FakeNotification.grant = "granted";
  FakeNotification.throws = false;
  FakeNotification.shown = [];
  FakeNotification.requestPermission.mockClear();
  tabHidden = false;
  Object.defineProperty(document, "hidden", { configurable: true, get: () => tabHidden });
  vi.stubGlobal("Notification", FakeNotification);
});

afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(document, "hidden");
});

const blocker = card({ id: "c2", kind: "blocker", label: "widgets#14", text: "**ACTION NEEDED:** Sign in again", at: "2026-12-01T10:05:00Z", token: "tok-2" });
const report = card({ id: "c3", kind: "report", label: null, text: "Done with `#90`", at: "2026-12-01T10:06:00Z", token: "tok-3", repo: "acme/gears" });

function Bell() {
  const { said, control } = useNotifications();
  return (
    <>
      <span role="status">{said}</span>
      {control ? <button type="button" aria-label={control.word} aria-disabled={control.canAsk ? undefined : "true"} title={control.hint} onClick={() => void control.ask()} /> : null}
    </>
  );
}

const statusSays = (text: string) => waitFor(() => expect(screen.getAllByRole("status").some((s) => s.textContent === text)).toBe(true));

describe("Notify control", () => {
  it("is absent when the browser has no Notification API", () => {
    vi.unstubAllGlobals();
    Reflect.deleteProperty(window, "Notification");
    renderWithStore(<Bell />);
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("asks for permission on click and then shows that notifications are on", async () => {
    const user = userEvent.setup();
    renderWithStore(<Bell />);
    const btn = screen.getByRole("button", { name: "Notify me" });
    expect(btn).not.toHaveAttribute("aria-disabled");
    expect(btn).toHaveAttribute("title", "Show a browser notification for each new decision while this tab is hidden");
    await user.click(btn);
    expect(FakeNotification.requestPermission).toHaveBeenCalledTimes(1);
    expect(btn).toHaveAccessibleName("Notifications on");
    expect(btn).toHaveAttribute("aria-disabled", "true");
    expect(btn).not.toHaveAttribute("title");
    await user.click(btn);
    expect(FakeNotification.requestPermission).toHaveBeenCalledTimes(1);
  });

  it("shows a blocked permission and does not ask again", async () => {
    const user = userEvent.setup();
    FakeNotification.permission = "denied";
    renderWithStore(<Bell />);
    const btn = screen.getByRole("button", { name: "Notifications blocked" });
    expect(btn).toHaveAttribute("aria-disabled", "true");
    expect(btn).not.toHaveAttribute("title");
    await user.click(btn);
    expect(FakeNotification.requestPermission).not.toHaveBeenCalled();
  });

  it("shows the answer when the permission prompt is refused", async () => {
    const user = userEvent.setup();
    FakeNotification.grant = "denied";
    renderWithStore(<Bell />);
    await user.click(screen.getByRole("button", { name: "Notify me" }));
    expect(screen.getByRole("button", { name: "Notifications blocked" })).toBeInTheDocument();
  });
});

describe("new decision notifications", () => {
  it("notifies each new card while the tab is hidden, never for the first snapshot", async () => {
    FakeNotification.permission = "granted";
    tabHidden = true;
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [card()] });
    expect(FakeNotification.shown).toEqual([]);
    await emit({ cards: [card(), blocker, report] });
    expect(FakeNotification.shown).toEqual([
      { title: "widgets#14 blocker (c2)", options: { body: "Sign in again", tag: "inspan-c2", icon: "/icon-192.png" } },
      { title: "report (c3)", options: { body: "Done with #90", tag: "inspan-c3", icon: "/icon-192.png" } },
    ]);
    await statusSays("2 new decisions, 1 blocker");
    await emit({ cards: [card(), blocker, report] });
    expect(FakeNotification.shown).toHaveLength(2);
  });

  it("leaves a snoozed card out, and notifies a card that arrived snoozed once it wakes", async () => {
    FakeNotification.permission = "granted";
    tabHidden = true;
    const later = new Date(Date.now() + 3600_000).toISOString();
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [card()] });
    await emit({ cards: [card(), { ...blocker, snoozedUntil: later }] });
    expect(FakeNotification.shown).toEqual([]);
    await emit({ cards: [card(), blocker] });
    expect(FakeNotification.shown.map((n) => n.title)).toEqual(["widgets#14 blocker (c2)"]);
  });

  it("waits for the board to wake a snoozed card, whatever the browser clock says", async () => {
    FakeNotification.permission = "granted";
    tabHidden = true;
    const past = new Date(Date.now() - 60_000).toISOString();
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [card()] });
    await emit({ cards: [card(), { ...blocker, snoozedUntil: past }] });
    expect(FakeNotification.shown).toEqual([]);
    await emit({ cards: [card(), blocker] });
    expect(FakeNotification.shown.map((n) => n.title)).toEqual(["widgets#14 blocker (c2)"]);
  });

  it("announces new decisions but does not notify while the tab is visible", async () => {
    FakeNotification.permission = "granted";
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [] });
    await emit({ cards: [card()] });
    await statusSays("1 new decision");
    expect(FakeNotification.shown).toEqual([]);
  });

  it("announces the same count again for the next new card", async () => {
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [] });
    await emit({ cards: [card()] });
    await statusSays("1 new decision");
    await emit({ cards: [card(), blocker] });
    await waitFor(() => expect(screen.getAllByRole("status").every((s) => s.textContent === "")).toBe(true));
    await statusSays("1 new decision, 1 blocker");
  });

  it("does not notify without permission", async () => {
    tabHidden = true;
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [] });
    await emit({ cards: [card()] });
    expect(FakeNotification.shown).toEqual([]);
  });

  it("notifies again when a card comes back with a new time", async () => {
    FakeNotification.permission = "granted";
    tabHidden = true;
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [card()] });
    await emit({ cards: [] });
    await emit({ cards: [card()] });
    expect(FakeNotification.shown).toEqual([]);
    await emit({ cards: [card({ at: "2026-12-01T12:00:00Z" })] });
    expect(FakeNotification.shown.map((n) => n.title)).toEqual(["widgets#12 gate (c1)"]);
  });

  it("marks notifications unavailable when the browser refuses to build one", async () => {
    FakeNotification.permission = "granted";
    FakeNotification.throws = true;
    tabHidden = true;
    const { emit } = renderWithStore(<Bell />);
    await emit({ cards: [] });
    await emit({ cards: [blocker, report] });
    const btn = screen.getByRole("button", { name: "Notifications unavailable" });
    expect(btn).toHaveAttribute("aria-disabled", "true");
    expect(btn).toHaveAttribute("title", "This browser does not support direct page notifications");
    FakeNotification.throws = false;
    await emit({ cards: [blocker, report, card()] });
    expect(FakeNotification.shown).toEqual([]);
  });

  it("only notifies cards that match the active context", async () => {
    FakeNotification.permission = "granted";
    tabHidden = true;
    const contexts = [{ id: "ctx1", name: "Blockers", spec: { kinds: ["blocker"] }, createdAt: "", updatedAt: "" }];
    const { emit } = renderWithStore(
      <FilterProvider storage={{ ...memoryStorage({ [CTX_KEY]: "ctx1" }), removeItem: () => {} }}>
        <Bell />
      </FilterProvider>,
    );
    await emit({ contexts, cards: [] });
    await emit({ contexts, cards: [card(), blocker, report] });
    expect(FakeNotification.shown.map((n) => n.title)).toEqual(["widgets#14 blocker (c2)"]);
    await statusSays("3 new decisions, 1 blocker");
  });

  it("stays quiet and hides the button behind the sign-in screen", async () => {
    FakeNotification.permission = "granted";
    tabHidden = true;
    const { emit, store } = renderWithStore(<Bell />);
    await emit({ cards: [] });
    vi.mocked(store.layoutClient.list).mockRejectedValueOnce(
      new ApiError("auth", "pairing session required", 401, { error: "pairing session required", auth: { kind: "pairing", reason: "missing", pairingUrl: "/pair" } }),
    );
    await act(async () => store.refreshLayouts());
    expect(store.getState().auth).not.toBeNull();
    expect(screen.queryByRole("button")).toBeNull();
    await emit({ cards: [card()] });
    expect(FakeNotification.shown).toEqual([]);
  });
});
