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

function List({ rows }: { rows: readonly [string, string][] }) {
  const root = useRef<HTMLDivElement>(null);
  return (
    <div ref={root}>
      {rows.map(([key, word]) => (
        <p key={key} data-key={key}>
          <b>{word}</b>
        </p>
      ))}
      <Glide root={root} rows="p" cue="b" signature={rows.join()} />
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
    expect(moved).toEqual(["P:c", "B:c"]);
  });
});
