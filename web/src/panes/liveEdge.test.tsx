import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useLiveEdge } from "./liveEdge";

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
