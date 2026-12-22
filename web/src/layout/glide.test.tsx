import { render } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Glide, movers, shift } from "./glide";

const moved = (before: string, after: string) => [...movers([...before], [...after])].join("");

describe("which rows glide", () => {
  it("moves the one row that changed place and leaves the rows that made room", () => {
    expect(moved("abcdef", "dabcef")).toBe("d");
    expect(moved("abcdef", "bcdefa")).toBe("a");
    expect(moved("abcdef", "abdecf")).toBe("c");
  });

  it("moves nothing when rows only arrive, leave or stay", () => {
    expect(moved("abc", "abc")).toBe("");
    expect(moved("abc", "xabyc")).toBe("");
    expect(moved("abcd", "bd")).toBe("");
    expect(moved("", "abc")).toBe("");
  });

  it("caps how far a row travels", () => {
    expect([shift(900, 0), shift(0, 900), shift(40, 10)]).toEqual([160, -160, 30]);
  });
});

function List({ rows, push, paused }: { rows: readonly [string, string][]; push?: unknown; paused?: boolean }) {
  const root = useRef<HTMLDivElement>(null);
  return (
    <div ref={root}>
      {rows.map(([key, word]) => (
        <p key={key} data-key={key}>
          <b>
            <i className="mark-ico" />
            {word}
          </b>
        </p>
      ))}
      <Glide root={root} rows="p" cue="b" signature={rows.join()} push={push} paused={paused} />
    </div>
  );
}

describe("Glide", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    Reflect.deleteProperty(Element.prototype, "animate");
  });

  it("shows the first change after the list mounts and nothing on the same content", () => {
    const moved: string[] = [];
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    Object.defineProperty(Element.prototype, "animate", {
      configurable: true,
      value(this: Element) {
        moved.push(`${this.tagName}:${this.closest("p")?.dataset.key}`);
      },
    });
    const { rerender } = render(<List rows={[["a", "Waiting"], ["b", "Waiting"], ["c", "Waiting"]]} />);
    rerender(<List rows={[["a", "Waiting"], ["b", "Waiting"], ["c", "Waiting"]]} />);
    expect(moved).toEqual([]);
    rerender(<List rows={[["c", "Blocked"], ["a", "Waiting"], ["b", "Waiting"]]} />);
    expect(moved).toEqual(["P:c", "I:c", "P:c"]);
  });

  it("keeps a held list and a focused row still when their state changes", () => {
    const moved: string[] = [];
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    Object.defineProperty(Element.prototype, "animate", {
      configurable: true,
      value(this: Element) {
        moved.push(`${this.tagName}:${this.closest("p")?.dataset.key}`);
      },
    });
    const { container, rerender } = render(<List rows={[["a", "Waiting"], ["b", "Waiting"]]} paused />);
    rerender(<List rows={[["a", "Blocked"], ["b", "Waiting"]]} paused />);
    expect(moved).toEqual([]);
    const focused = container.querySelector<HTMLElement>('[data-key="a"]')!;
    focused.tabIndex = 0;
    focused.focus();
    rerender(<List rows={[["a", "Running"], ["b", "Blocked"]]} />);
    expect(moved).toEqual(["I:b", "P:b"]);
  });

  it("settles a burst on Dispatch without sliding rows over the live ticket", () => {
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    const animate = vi.fn();
    Object.defineProperty(Element.prototype, "animate", { configurable: true, value: animate });
    const { container, rerender } = render(<List rows={[["a", "Running"], ["b", "Running"]]} />);
    container.firstElementChild!.classList.add("ix-pane");
    rerender(<List rows={[["b", "Running"], ["a", "Blocked"], ["c", "Running"], ["d", "Running"]]} />);
    expect(animate).not.toHaveBeenCalled();
    rerender(<List rows={[["a", "Blocked"], ["b", "Running"], ["c", "Running"], ["d", "Running"]]} />);
    expect(animate).toHaveBeenCalledOnce();
    rerender(<List rows={[["b", "Running"], ["a", "Running"]]} />);
    expect(animate).toHaveBeenCalledOnce();
  });

  it("slides the rows a fold pushed, and only then", () => {
    const moved: (string | undefined)[] = [];
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
      return [...(this.parentElement?.children ?? [])].indexOf(this) * 40;
    });
    Object.defineProperty(Element.prototype, "animate", {
      configurable: true,
      value(this: HTMLElement, frames: Keyframe[]) {
        if (frames[0]?.translate) moved.push(this.dataset.key);
      },
    });
    const folded = new Map();
    const { rerender } = render(<List rows={[["a", ""], ["c", ""]]} push={folded} />);
    rerender(<List rows={[["a", ""], ["b", ""], ["c", ""]]} push={folded} />);
    expect(moved).toEqual([]);
    rerender(<List rows={[["a", ""], ["c", ""]]} push={new Map()} />);
    expect(moved).toEqual(["c"]);
    vi.restoreAllMocks();
  });
});
