import { fireEvent, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { beforeAll, expect, it, vi } from "vitest";
import { usePhoneSheets } from "./phoneSheets";

beforeAll(() => {
  HTMLElement.prototype.setPointerCapture ??= () => {};
});

function Page({ close, mode }: { close: () => void; mode: () => void }) {
  const bar = useRef<HTMLElement>(null);
  usePhoneSheets(bar);
  return (
    <div className="app">
      <nav ref={bar} />
      <aside>
        <div className="cmp-top">
          <span>Ask</span>
          <button type="button" onClick={mode}>
            Launch
          </button>
          <button type="button" className="cmp-x" onClick={close}>
            Close
          </button>
        </div>
      </aside>
    </div>
  );
}

it("closes Launch and Ask when its grip is pulled down, and leaves the mode alone", () => {
  const close = vi.fn();
  const mode = vi.fn();
  render(<Page close={close} mode={mode} />);
  const grip = screen.getByText("Ask");
  fireEvent.pointerDown(grip, { pointerId: 1, isPrimary: true, button: 0, clientY: 100 });
  fireEvent.pointerUp(grip, { pointerId: 1, isPrimary: true, clientY: 260 });
  expect(close).toHaveBeenCalledOnce();
  expect(mode).not.toHaveBeenCalled();
});

it("lets go of a sheet once a key is pressed", () => {
  const close = vi.fn();
  render(<Page close={close} mode={() => {}} />);
  const grip = screen.getByText("Ask");
  const sheet = grip.closest("aside")!;
  fireEvent.pointerDown(grip, { pointerId: 1, isPrimary: true, button: 0, clientY: 100 });
  fireEvent.pointerMove(grip, { pointerId: 1, isPrimary: true, clientY: 160 });
  expect(sheet).toHaveAttribute("data-dragging");
  fireEvent.keyDown(document.querySelector(".cmp-x")!, { key: "Escape" });
  expect(sheet).not.toHaveAttribute("data-dragging");
  expect(sheet.style.getPropertyValue("--drag")).toBe("");
  fireEvent.pointerUp(grip, { pointerId: 1, isPrimary: true, clientY: 400 });
  expect(close).not.toHaveBeenCalled();
});
