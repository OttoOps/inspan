import { createRef } from "react";
import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { IconButton } from "./IconButton";

const wrap = (el: HTMLElement) => el.closest(".icon-btn-wrap") as HTMLElement;
const hoverDelay = () => act(() => new Promise((done) => setTimeout(done, 320)));

function keyboardFocus() {
  const matches = Element.prototype.matches;
  return vi.spyOn(Element.prototype, "matches").mockImplementation(function (this: Element, selector: string) {
    return selector === ":focus-visible" ? this === document.activeElement : matches.call(this, selector);
  });
}

describe("IconButton", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    document.documentElement.removeAttribute("data-labels");
  });

  it("names the button by its label and keeps the tooltip outside it", () => {
    render(<IconButton icon="message" label="Open full message" className="nc-btn" aria-haspopup="dialog" />);
    const button = screen.getByRole("button", { name: "Open full message" });
    expect(button).toHaveAttribute("type", "button");
    expect(button).toHaveClass("icon-btn", "nc-btn");
    expect(button).toHaveAttribute("aria-haspopup", "dialog");
    expect(button.querySelector("svg.ico")).not.toBeNull();
    expect(button.querySelector(".icon-btn-text")).toHaveAttribute("aria-hidden", "true");
    const tip = wrap(button).querySelector(".icon-btn-tip");
    expect(tip).toHaveTextContent("Open full message");
    expect(tip).toHaveAttribute("aria-hidden", "true");
    expect(button.contains(tip)).toBe(false);
    expect(wrap(button)).not.toHaveAttribute("data-tip");
  });

  it("runs its click handler", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(<IconButton icon="message" label="Open full message" onClick={onClick} />);
    await user.click(screen.getByRole("button", { name: "Open full message" }));
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("opens the tooltip on keyboard focus and takes Escape from the board while it shows", async () => {
    keyboardFocus();
    const user = userEvent.setup();
    const board = vi.fn();
    const escape = (e: KeyboardEvent) => e.key === "Escape" && board();
    window.addEventListener("keydown", escape);
    render(
      <>
        <IconButton icon="message" label="Open full message" />
        <button type="button">Next</button>
      </>,
    );
    const button = screen.getByRole("button", { name: "Open full message" });
    await user.tab();
    expect(button).toHaveFocus();
    expect(wrap(button)).toHaveAttribute("data-tip");
    await user.keyboard("{Escape}");
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    expect(board).not.toHaveBeenCalled();
    expect(button).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(board).toHaveBeenCalledOnce();
    await user.tab();
    await user.tab({ shift: true });
    expect(wrap(button)).toHaveAttribute("data-tip");
    await user.tab();
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    window.removeEventListener("keydown", escape);
  });

  it("opens the tooltip after a short hover and closes it when the pointer leaves or on Escape", async () => {
    const user = userEvent.setup();
    render(<IconButton icon="message" label="Open full message" />);
    const button = screen.getByRole("button", { name: "Open full message" });
    await user.hover(button);
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    await hoverDelay();
    expect(wrap(button)).toHaveAttribute("data-tip");
    await user.unhover(button);
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    await user.hover(button);
    await hoverDelay();
    await user.keyboard("{Escape}");
    expect(wrap(button)).not.toHaveAttribute("data-tip");
  });

  it("keeps the tooltip open while either hover or keyboard focus lasts", async () => {
    keyboardFocus();
    const user = userEvent.setup();
    render(
      <>
        <IconButton icon="message" label="Open full message" />
        <button type="button">Next</button>
      </>,
    );
    const button = screen.getByRole("button", { name: "Open full message" });
    await user.tab();
    await user.hover(button);
    await hoverDelay();
    await user.unhover(button);
    expect(wrap(button)).toHaveAttribute("data-tip");
    await user.hover(button);
    await hoverDelay();
    await user.tab();
    expect(button).not.toHaveFocus();
    expect(wrap(button)).toHaveAttribute("data-tip");
    await user.unhover(button);
    expect(wrap(button)).not.toHaveAttribute("data-tip");
  });

  it("leaves Escape to a focused menu while it hides the hovered tooltip", async () => {
    const user = userEvent.setup();
    const menu = vi.fn();
    render(
      <>
        <IconButton icon="message" label="Open full message" />
        <div role="menu" onKeyDown={(e) => e.key === "Escape" && menu()}>
          <button type="button" role="menuitem">
            Dismiss
          </button>
        </div>
      </>,
    );
    const button = screen.getByRole("button", { name: "Open full message" });
    screen.getByRole("menuitem", { name: "Dismiss" }).focus();
    await user.hover(button);
    await hoverDelay();
    expect(wrap(button)).toHaveAttribute("data-tip");
    await user.keyboard("{Escape}");
    expect(menu).toHaveBeenCalledOnce();
    expect(wrap(button)).not.toHaveAttribute("data-tip");
  });

  it("leaves Escape to any other focused control, such as the Contexts group", async () => {
    const user = userEvent.setup();
    const group = vi.fn();
    render(
      <>
        <IconButton icon="message" label="Open full message" />
        <div role="group" onKeyDown={(e) => e.key === "Escape" && group()}>
          <button type="button">All</button>
        </div>
      </>,
    );
    const button = screen.getByRole("button", { name: "Open full message" });
    screen.getByRole("button", { name: "All" }).focus();
    await user.hover(button);
    await hoverDelay();
    await user.keyboard("{Escape}");
    expect(group).toHaveBeenCalledOnce();
    expect(wrap(button)).not.toHaveAttribute("data-tip");
  });

  it("stays dismissed while the pointer is still over it, even after focus leaves", async () => {
    keyboardFocus();
    const user = userEvent.setup();
    render(
      <>
        <IconButton icon="message" label="Open full message" />
        <button type="button">Next</button>
      </>,
    );
    const button = screen.getByRole("button", { name: "Open full message" });
    await user.tab();
    await user.hover(button);
    await user.keyboard("{Escape}");
    await user.tab();
    await hoverDelay();
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    await user.unhover(button);
    await user.hover(button);
    await hoverDelay();
    expect(wrap(button)).toHaveAttribute("data-tip");
  });

  it("hides and lets Escape through once text labels turn on under an open tooltip", async () => {
    keyboardFocus();
    const user = userEvent.setup();
    const board = vi.fn();
    const escape = (e: KeyboardEvent) => e.key === "Escape" && board();
    window.addEventListener("keydown", escape);
    render(<IconButton icon="message" label="Open full message" />);
    const button = screen.getByRole("button", { name: "Open full message" });
    await user.tab();
    expect(wrap(button)).toHaveAttribute("data-tip");
    await act(async () => document.documentElement.setAttribute("data-labels", "on"));
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    await user.keyboard("{Escape}");
    expect(board).toHaveBeenCalledOnce();
    window.removeEventListener("keydown", escape);
  });

  it("ignores Escape while text labels hide its tooltip, and shows it once labels turn off", async () => {
    document.documentElement.setAttribute("data-labels", "on");
    const user = userEvent.setup();
    render(<IconButton icon="message" label="Open full message" />);
    const button = screen.getByRole("button", { name: "Open full message" });
    await user.hover(button);
    await hoverDelay();
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    await user.keyboard("{Escape}");
    await act(async () => document.documentElement.removeAttribute("data-labels"));
    expect(wrap(button)).toHaveAttribute("data-tip");
  });

  it("opens no tooltip while text labels show", async () => {
    keyboardFocus();
    document.documentElement.setAttribute("data-labels", "on");
    const user = userEvent.setup();
    render(<IconButton icon="message" label="Open full message" />);
    await user.tab();
    expect(wrap(screen.getByRole("button", { name: "Open full message" }))).not.toHaveAttribute("data-tip");
  });

  it("names the button and its tooltip by name, and keeps the short label for text labels", () => {
    render(<IconButton icon="pause" label="Pause" name="Pause widgets#12" keys="p" />);
    const button = screen.getByRole("button", { name: "Pause widgets#12" });
    expect(button.querySelector(".icon-btn-text")).toHaveTextContent(/^Pause$/);
    const tip = wrap(button).querySelector(".icon-btn-tip")!;
    expect(tip.firstChild).toHaveProperty("textContent", "Pause widgets#12");
    expect(tip.querySelector("kbd")).toHaveTextContent("p");
  });

  it("hands its button to a ref", () => {
    const ref = createRef<HTMLButtonElement>();
    render(<IconButton ref={ref} icon="more" label="More" />);
    expect(ref.current).toBe(screen.getByRole("button", { name: "More" }));
  });

  it("opens no tooltip while the control it opens is expanded", async () => {
    keyboardFocus();
    const user = userEvent.setup();
    const { rerender } = render(<IconButton icon="more" label="More" aria-expanded={false} />);
    await user.tab();
    const button = screen.getByRole("button", { name: "More" });
    expect(wrap(button)).toHaveAttribute("data-tip");
    rerender(<IconButton icon="more" label="More" aria-expanded={true} />);
    expect(wrap(button)).not.toHaveAttribute("data-tip");
    rerender(<IconButton icon="more" label="More" aria-expanded={false} />);
    expect(wrap(button)).toHaveAttribute("data-tip");
  });
});
