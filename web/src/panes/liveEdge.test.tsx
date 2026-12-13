import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { IDLE_MS, TOUCH_MS, useLiveEdge, usePaneHold } from "./liveEdge";

function Probe({ show }: { show: boolean }) {
  const edge = useLiveEdge<HTMLOListElement>();
  return (
    <div data-testid="outer">
      <p data-testid="live">{String(edge.live)}</p>
      {show ? <ol ref={edge.ref} data-testid="list" /> : null}
    </div>
  );
}

describe("useLiveEdge", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("reads the outer scroll again when the list comes back", () => {
    const view = render(<Probe show />);
    const outer = screen.getByTestId("outer");
    vi.spyOn(screen.getByTestId("list"), "getBoundingClientRect").mockReturnValue({ top: -40 } as DOMRect);
    vi.spyOn(outer, "getBoundingClientRect").mockReturnValue({ top: 0 } as DOMRect);
    outer.scrollTop = 40;
    fireEvent.scroll(outer);
    expect(screen.getByTestId("live")).toHaveTextContent("false");
    view.rerender(<Probe show={false} />);
    outer.scrollTop = 0;
    fireEvent.scroll(outer);
    view.rerender(<Probe show />);
    expect(screen.getByTestId("live")).toHaveTextContent("true");
  });

  it("holds when the list comes back already scrolled past", () => {
    const view = render(<Probe show={false} />);
    const outer = screen.getByTestId("outer");
    outer.scrollTop = 40;
    vi.spyOn(outer, "getBoundingClientRect").mockReturnValue({ top: 0 } as DOMRect);
    vi.spyOn(HTMLOListElement.prototype, "getBoundingClientRect").mockReturnValue({ top: -40 } as DOMRect);
    view.rerender(<Probe show />);
    expect(screen.getByTestId("live")).toHaveTextContent("false");
  });
});

function Pane({ busy = false, menu = false }: { busy?: boolean; menu?: boolean }) {
  const hold = usePaneHold<HTMLDivElement, HTMLUListElement>(busy);
  return (
    <>
      <p data-testid="held">{String(hold.held)}</p>
      <button type="button">Elsewhere</button>
      <div data-testid="body" ref={hold.body.ref} onPointerEnter={hold.body.onPointerEnter} onPointerLeave={hold.body.onPointerLeave} onPointerDown={hold.body.onPointerDown}>
        <button type="button">In the pane</button>
        <ul ref={hold.list.ref} />
      </div>
      {menu ? (
        <div role="menu">
          <button type="button" role="menuitem">
            Item
          </button>
        </div>
      ) : null}
    </>
  );
}

describe("usePaneHold", () => {
  beforeEach(() => vi.useFakeTimers({ now: Date.parse("2026-12-01T10:30:00Z") }));
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  const held = () => screen.getByTestId("held").textContent;
  const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

  it("holds while a mouse is over the pane and lets go one idle second after it leaves", async () => {
    render(<Pane />);
    expect(held()).toBe("false");
    fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
    expect(held()).toBe("true");
    fireEvent.pointerLeave(screen.getByTestId("body"), { pointerType: "mouse" });
    await wait(IDLE_MS - 1);
    expect(held()).toBe("true");
    await wait(1);
    expect(held()).toBe("false");
  });

  it("releases the queue if the idle timer wakes just before the deadline", async () => {
    const { rerender } = render(<Pane busy />);
    rerender(<Pane />);
    vi.setSystemTime(Date.now() - 1);
    await wait(IDLE_MS);
    expect(held()).toBe("true");
    await wait(1);
    expect(held()).toBe("false");
  });

  it("keeps the hold while a done toast covers the pointer and lets go once the pointer moves off the pane", async () => {
    render(
      <>
        <Pane />
        <div className="done-dock">
          <p data-testid="toast">Done</p>
        </div>
      </>,
    );
    const body = screen.getByTestId("body");
    vi.spyOn(body, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 0, y: 0, width: 100, height: 100 }));
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    fireEvent.pointerLeave(body, { pointerType: "mouse", relatedTarget: screen.getByTestId("toast") });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    fireEvent.pointerMove(document, { clientX: 50, clientY: 50 });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    fireEvent.pointerMove(document, { clientX: 150, clientY: 50 });
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("lets go when the pointer moves under a toast past the part of the pane its scroller clips", async () => {
    render(
      <>
        <div data-testid="frame" style={{ overflow: "auto" }}>
          <Pane />
        </div>
        <div className="done-dock">
          <p data-testid="toast">Done</p>
        </div>
      </>,
    );
    const body = screen.getByTestId("body");
    vi.spyOn(body, "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 0, y: 0, width: 100, height: 400 }));
    vi.spyOn(screen.getByTestId("frame"), "getBoundingClientRect").mockReturnValue(DOMRect.fromRect({ x: 0, y: 0, width: 100, height: 120 }));
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    fireEvent.pointerLeave(body, { pointerType: "mouse", relatedTarget: screen.getByTestId("toast") });
    fireEvent.pointerMove(document, { clientX: 50, clientY: 100 });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    fireEvent.pointerMove(document, { clientX: 50, clientY: 200 });
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("keeps the hold when the pointer comes back inside the idle second", async () => {
    render(<Pane />);
    const body = screen.getByTestId("body");
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    fireEvent.pointerLeave(body, { pointerType: "mouse" });
    await wait(IDLE_MS / 2);
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    fireEvent.pointerLeave(body, { pointerType: "mouse" });
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("holds for five seconds after a touch, though touch leaves at once", async () => {
    render(<Pane />);
    const body = screen.getByTestId("body");
    fireEvent.pointerDown(body, { pointerType: "touch" });
    fireEvent.pointerLeave(body, { pointerType: "touch" });
    await wait(TOUCH_MS + IDLE_MS - 1);
    expect(held()).toBe("true");
    await wait(1);
    expect(held()).toBe("false");
  });

  it("holds while busy and lets go a second after", async () => {
    const view = render(<Pane busy />);
    expect(held()).toBe("true");
    view.rerender(<Pane busy={false} />);
    await wait(IDLE_MS - 1);
    expect(held()).toBe("true");
    await wait(1);
    expect(held()).toBe("false");
  });

  it("holds while focus is in the pane or in a popup it opened, and lets go once focus leaves both", async () => {
    render(<Pane menu />);
    act(() => screen.getByRole("button", { name: "In the pane" }).focus());
    expect(held()).toBe("true");
    act(() => screen.getByRole("menuitem").focus());
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    act(() => screen.getByRole("button", { name: "Elsewhere" }).focus());
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("does not hold for a popup when focus did not come from the pane", async () => {
    render(<Pane menu />);
    act(() => screen.getByRole("menuitem").focus());
    expect(held()).toBe("false");
  });

  it("goes idle at once when the document is hidden", async () => {
    render(<Pane />);
    fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    fireEvent(document, new Event("visibilitychange"));
    expect(held()).toBe("false");
  });
});
