import { act, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode, useRef } from "react";
import { createPortal } from "react-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HOLD_FREE, IDLE_MS, TOUCH_MS, useHeldHeights, useInUse, useLiveEdge, usePaneHold } from "./liveEdge";

function blurWindow() {
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  fireEvent(window, new Event("blur"));
}

function focusWindow() {
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  fireEvent(window, new Event("focus"));
}

function hideTab() {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
  fireEvent(document, new Event("visibilitychange"));
}

function Probe({ show }: { show: boolean }) {
  const edge = useLiveEdge<HTMLOListElement>();
  return (
    <div data-testid="outer">
      <p data-testid="live">{String(edge.live)}</p>
      {show ? <ol ref={edge.ref} data-testid="list" /> : null}
    </div>
  );
}

function Feed() {
  const edge = useLiveEdge<HTMLOListElement>();
  return (
    <>
      <p data-testid="live">{String(edge.live)}</p>
      <button type="button">Elsewhere</button>
      <ol ref={edge.ref} data-testid="list" {...edge.props}>
        <li>
          <button type="button">In the list</button>
        </li>
      </ol>
    </>
  );
}

function Framed() {
  const body = useRef<HTMLDivElement>(null);
  const inUse = useInUse(() => body.current?.closest<HTMLElement>(".pane") ?? null);
  return (
    <>
      <section className="pane" data-testid="frame">
        <button type="button">Maximize</button>
        <div ref={body}>
          <button type="button">In the pane</button>
        </div>
      </section>
      <button type="button">Elsewhere</button>
      <p data-testid="use">{String(inUse)}</p>
    </>
  );
}

describe("useInUse", () => {
  const use = () => screen.getByTestId("use");
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it("counts the pointer and focus anywhere in the pane's frame, its own controls included", () => {
    render(<Framed />);
    expect(use()).toHaveTextContent("false");
    fireEvent.pointerEnter(screen.getByTestId("frame"));
    expect(use()).toHaveTextContent("true");
    fireEvent.pointerLeave(screen.getByTestId("frame"));
    expect(use()).toHaveTextContent("false");
    act(() => screen.getByRole("button", { name: "Maximize" }).focus());
    expect(use()).toHaveTextContent("true");
    act(() => screen.getByRole("button", { name: "In the pane" }).focus());
    expect(use()).toHaveTextContent("true");
    act(() => screen.getByRole("button", { name: "Elsewhere" }).focus());
    act(() => vi.advanceTimersByTime(1));
    expect(use()).toHaveTextContent("false");
  });

  it("lets go when the window loses focus and holds again when the pointer moves in the pane", () => {
    render(<Framed />);
    fireEvent.pointerEnter(screen.getByTestId("frame"));
    expect(use()).toHaveTextContent("true");
    blurWindow();
    expect(use()).toHaveTextContent("false");
    focusWindow();
    expect(use()).toHaveTextContent("false");
    fireEvent.pointerMove(screen.getByRole("button", { name: "In the pane" }), { pointerType: "mouse" });
    expect(use()).toHaveTextContent("true");
  });
});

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

  const live = () => screen.getByTestId("live").textContent;

  it("goes live when the window loses focus with focus left in the list, and holds again when the window comes back", () => {
    render(<Feed />);
    act(() => screen.getByRole("button", { name: "In the list" }).focus());
    expect(live()).toBe("false");
    act(() => blurWindow());
    expect(live()).toBe("true");
    act(() => focusWindow());
    expect(live()).toBe("false");
  });

  it("goes live when the window loses focus with the pointer left on the list, and holds again once the pointer moves back in", () => {
    render(<Feed />);
    const list = screen.getByTestId("list");
    fireEvent.pointerEnter(list);
    expect(live()).toBe("false");
    act(() => blurWindow());
    expect(live()).toBe("true");
    fireEvent.pointerLeave(list);
    fireEvent.pointerEnter(list);
    expect(live()).toBe("true");
    fireEvent.pointerMove(list, { pointerType: "mouse" });
    expect(live()).toBe("false");
  });

  it("holds again when the pointer moves on the list after the window lost focus", () => {
    render(<Feed />);
    const list = screen.getByTestId("list");
    fireEvent.pointerEnter(list);
    act(() => blurWindow());
    expect(live()).toBe("true");
    fireEvent.pointerMove(list, { pointerType: "mouse" });
    expect(live()).toBe("false");
  });

  it("goes live when the tab is hidden with the pointer and focus left in the list", () => {
    render(<Feed />);
    fireEvent.pointerEnter(screen.getByTestId("list"));
    act(() => screen.getByRole("button", { name: "In the list" }).focus());
    expect(live()).toBe("false");
    act(() => hideTab());
    expect(live()).toBe("true");
  });

  it("does not hold for focus that moves into the list while the window is unfocused", () => {
    render(<Feed />);
    act(() => blurWindow());
    act(() => screen.getByRole("button", { name: "In the list" }).focus());
    expect(live()).toBe("true");
  });
});

function Pane({ busy = false, menu = false, strip = false, tip = false }: { busy?: boolean; menu?: boolean; strip?: boolean; tip?: boolean }) {
  const hold = usePaneHold<HTMLDivElement, HTMLUListElement>(busy);
  const free = { [HOLD_FREE]: "" };
  return (
    <>
      <p data-testid="held">{String(hold.held)}</p>
      <button type="button">Elsewhere</button>
      <div
        data-testid="body"
        ref={hold.body.ref}
        onPointerEnter={hold.body.onPointerEnter}
        onPointerLeave={hold.body.onPointerLeave}
        onPointerDown={hold.body.onPointerDown}
        onPointerOver={hold.body.onPointerOver}
      >
        <button type="button">In the pane</button>
        {tip ? createPortal(<span role="tooltip">Tip</span>, document.body) : null}
        <p tabIndex={-1} {...free}>
          All clear
        </p>
        <ul ref={hold.list.ref}>
          <li tabIndex={-1} {...free}>
            Gone
          </li>
          <li tabIndex={-1}>Card</li>
        </ul>
      </div>
      {strip ? (
        <div data-testid="strip" ref={hold.also.ref} onPointerEnter={hold.also.onPointerEnter} onPointerLeave={hold.also.onPointerLeave} onPointerDown={hold.also.onPointerDown} onPointerOver={hold.also.onPointerOver}>
          <button type="button">1 new</button>
        </div>
      ) : null}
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

function Late({ on }: { on: boolean }) {
  const hold = usePaneHold<HTMLDivElement, HTMLUListElement>(false);
  return (
    <>
      <p data-testid="held">{String(hold.held)}</p>
      <div ref={on ? hold.body.ref : undefined}>
        <button type="button">In the frame</button>
      </div>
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

  it("holds when focus is already inside the pane as it attaches", () => {
    const { rerender } = render(<Late on={false} />);
    act(() => screen.getByRole("button", { name: "In the frame" }).focus());
    expect(held()).toBe("false");
    rerender(<Late on />);
    expect(held()).toBe("true");
  });

  const hoverAll = () => {
    const matches = Element.prototype.matches;
    vi.spyOn(Element.prototype, "matches").mockImplementation(function (this: Element, sel: string) {
      return sel === ":hover" || matches.call(this, sel);
    });
  };

  it("holds when a mouse already rests on the pane as it attaches", () => {
    const { rerender } = render(<Late on={false} />);
    fireEvent.pointerMove(document, { pointerType: "mouse" });
    hoverAll();
    rerender(<Late on />);
    expect(held()).toBe("true");
  });

  it("does not hold for the hover a tap leaves behind as the pane attaches", async () => {
    const { rerender } = render(<Late on={false} />);
    fireEvent.pointerDown(document, { pointerType: "touch" });
    hoverAll();
    rerender(<Late on />);
    await wait(IDLE_MS);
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

  it("does not hold for focus on a status line or a list row marked free, though it holds for the row beside it", async () => {
    render(<Pane />);
    act(() => screen.getByText("All clear").focus());
    expect(held()).toBe("false");
    act(() => screen.getByText("Card").focus());
    expect(held()).toBe("true");
    act(() => screen.getByText("Gone").focus());
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("holds for focus in the strip it was given", async () => {
    render(<Pane strip />);
    act(() => screen.getByRole("button", { name: "1 new" }).focus());
    expect(held()).toBe("true");
  });

  it("lets go when the strip goes away under the pointer", async () => {
    const view = render(<Pane strip />);
    fireEvent.pointerEnter(screen.getByTestId("strip"), { pointerType: "mouse" });
    expect(held()).toBe("true");
    view.rerender(<Pane />);
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("lets go when the strip goes away while a toast covers the pointer", async () => {
    const view = render(
      <>
        <Pane strip />
        <div className="done-dock">
          <p data-testid="toast">Done</p>
        </div>
      </>,
    );
    fireEvent.pointerEnter(screen.getByTestId("strip"), { pointerType: "mouse" });
    fireEvent.pointerLeave(screen.getByTestId("strip"), { pointerType: "mouse", relatedTarget: screen.getByTestId("toast") });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    view.rerender(
      <>
        <Pane />
        <div className="done-dock">
          <p data-testid="toast">Done</p>
        </div>
      </>,
    );
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("keeps holding for the pointer on the pane when the strip goes away", async () => {
    const view = render(<Pane strip />);
    fireEvent.pointerEnter(screen.getByTestId("strip"), { pointerType: "mouse" });
    fireEvent.pointerLeave(screen.getByTestId("strip"), { pointerType: "mouse" });
    fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
    view.rerender(<Pane />);
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
  });

  it("lets go when the pointer turns up outside the pane though the pane never saw it leave", async () => {
    render(<Pane strip />);
    fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
    fireEvent.pointerOver(screen.getByRole("button", { name: "In the pane" }), { pointerType: "mouse" });
    fireEvent.pointerOver(screen.getByRole("button", { name: "1 new" }), { pointerType: "mouse" });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
    fireEvent.pointerOver(screen.getByRole("button", { name: "Elsewhere" }), { pointerType: "mouse" });
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("keeps holding while the pointer is over the pane's own tooltip, a popup or a done toast", async () => {
    render(
      <>
        <Pane tip menu />
        <div className="done-dock">
          <p data-testid="toast">Done</p>
        </div>
      </>,
    );
    fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
    fireEvent.pointerOver(screen.getByRole("tooltip"), { pointerType: "mouse" });
    fireEvent.pointerOver(screen.getByRole("menuitem"), { pointerType: "mouse" });
    fireEvent.pointerOver(screen.getByTestId("toast"), { pointerType: "mouse" });
    await wait(IDLE_MS * 3);
    expect(held()).toBe("true");
  });

  it("does not hold for a popup when focus did not come from the pane", async () => {
    render(<Pane menu />);
    act(() => screen.getByRole("menuitem").focus());
    expect(held()).toBe("false");
  });

  it("lets go one idle second after the window loses focus with focus left in the pane, and holds again when it comes back", async () => {
    render(<Pane />);
    act(() => screen.getByRole("button", { name: "In the pane" }).focus());
    expect(held()).toBe("true");
    act(() => blurWindow());
    await wait(IDLE_MS - 1);
    expect(held()).toBe("true");
    await wait(1);
    expect(held()).toBe("false");
    act(() => focusWindow());
    expect(held()).toBe("true");
  });

  it("lets go after the window loses focus with the pointer left on the pane, and holds again once the pointer moves back in", async () => {
    render(<Pane />);
    const body = screen.getByTestId("body");
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    act(() => blurWindow());
    await wait(IDLE_MS);
    expect(held()).toBe("false");
    fireEvent.pointerLeave(body, { pointerType: "mouse" });
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    fireEvent.pointerMove(body, { pointerType: "mouse" });
    expect(held()).toBe("true");
  });

  it("lets go of a pointer that entered just before the window lost focus", async () => {
    render(<Pane />);
    act(() => {
      fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
      blurWindow();
    });
    await wait(IDLE_MS);
    expect(held()).toBe("false");
  });

  it("does not hold when the pane grows under a still pointer while the window is unfocused", async () => {
    render(<Pane />);
    act(() => blurWindow());
    fireEvent.pointerEnter(screen.getByTestId("body"), { pointerType: "mouse" });
    await wait(0);
    expect(held()).toBe("false");
  });

  it("holds again for a popup the pane opened when the window comes back with focus still in it", async () => {
    render(<Pane menu />);
    act(() => screen.getByRole("button", { name: "In the pane" }).focus());
    act(() => screen.getByRole("menuitem").focus());
    act(() => blurWindow());
    await wait(IDLE_MS);
    expect(held()).toBe("false");
    act(() => focusWindow());
    expect(held()).toBe("true");
  });

  it("holds again when the pointer moves on the pane after the window lost focus, and lets go when it leaves", async () => {
    render(<Pane />);
    const body = screen.getByTestId("body");
    fireEvent.pointerEnter(body, { pointerType: "mouse" });
    act(() => blurWindow());
    await wait(IDLE_MS);
    expect(held()).toBe("false");
    fireEvent.pointerMove(screen.getByRole("button", { name: "In the pane" }), { pointerType: "mouse" });
    expect(held()).toBe("true");
    fireEvent.pointerLeave(body, { pointerType: "mouse" });
    await wait(IDLE_MS);
    expect(held()).toBe("false");
    fireEvent.pointerMove(body, { pointerType: "mouse" });
    expect(held()).toBe("false");
  });

  it("does not hold for focus that moves into the pane while the window is unfocused", async () => {
    render(<Pane />);
    act(() => blurWindow());
    act(() => screen.getByRole("button", { name: "In the pane" }).focus());
    await wait(0);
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

describe("useHeldHeights", () => {
  function Held() {
    const list = useRef<HTMLUListElement>(null);
    useHeldHeights(true, () => list.current, "li", "span");
    return (
      <ul ref={list} data-testid="list">
        <li data-key="a">
          <span>A</span>
        </li>
      </ul>
    );
  }

  it("keeps watching the list's width after Strict Mode replays its effects", () => {
    const watching = new Set<Element>();
    class Watch {
      observe(el: Element) {
        watching.add(el);
      }
      unobserve(el: Element) {
        watching.delete(el);
      }
      disconnect() {
        watching.clear();
      }
    }
    vi.stubGlobal("ResizeObserver", Watch);
    try {
      render(
        <StrictMode>
          <Held />
        </StrictMode>,
      );
      expect(watching.has(screen.getByTestId("list"))).toBe(true);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
