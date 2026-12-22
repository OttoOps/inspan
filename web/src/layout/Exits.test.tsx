import { act, fireEvent, render, screen } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Exits, Layer, useExit } from "./Exits";

let ends: (() => void)[] = [];
let reduced = false;

beforeEach(() => {
  ends = [];
  reduced = false;
  vi.stubGlobal("matchMedia", () => ({ matches: reduced }));
  HTMLElement.prototype.getAnimations = () => {
    const finished = new Promise<void>((yes) => ends.push(yes));
    return [{ transitionProperty: "opacity", finished }] as unknown as Animation[];
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  delete (HTMLElement.prototype as Partial<HTMLElement>).getAnimations;
});

const finish = (n: number) =>
  act(async () => {
    ends[n]!();
    await Promise.resolve();
  });

function List({ names, box = false }: { names: readonly string[]; box?: boolean }) {
  return (
    <Exits box={box ? (items) => <div data-testid="box">{items}</div> : undefined}>
      {names.map((n) => (
        <Layer key={n} data-testid={`layer-${n}`} role="dialog" aria-label={`${n} of ${names.length}`}>
          {n}
        </Layer>
      ))}
    </Exits>
  );
}

const order = () => screen.queryAllByTestId(/^layer-/).map((el) => `${el.textContent}${el.hasAttribute("data-leaving") ? "-" : ""}`);

it("keeps a removed layer where it was, inert and as it last looked, until its exit ends", async () => {
  const { rerender } = render(<List names={["a", "b", "c"]} />);
  rerender(<List names={["a", "c"]} />);
  expect(order()).toEqual(["a", "b-", "c"]);
  const b = screen.getByTestId("layer-b");
  expect(b).toHaveAttribute("inert");
  expect(b).not.toHaveAttribute("role");
  expect(b).toHaveAttribute("aria-label", "b of 3");
  expect(screen.getByTestId("layer-a")).toHaveAttribute("aria-label", "a of 2");
  rerender(<List names={["c"]} />);
  expect(order()).toEqual(["a-", "b-", "c"]);
  await finish(0);
  expect(order()).toEqual(["a-", "c"]);
  await finish(1);
  expect(order()).toEqual(["c"]);
});

it("turns a layer that comes back under the same key around, with what it holds", async () => {
  function Count() {
    const el = useRef<HTMLButtonElement>(null);
    const exit = useExit(el);
    const [n, setN] = useState(0);
    return (
      <button ref={el} data-testid="layer-count" onClick={() => setN(n + 1)} {...exit}>
        {n}
      </button>
    );
  }
  const { rerender } = render(<Exits><Count key="count" /></Exits>);
  fireEvent.click(screen.getByTestId("layer-count"));
  const first = screen.getByTestId("layer-count");
  rerender(<Exits>{null}</Exits>);
  expect(order()).toEqual(["1-"]);
  rerender(<Exits><Count key="count" /></Exits>);
  await finish(0);
  expect(screen.getByTestId("layer-count")).toBe(first);
  expect(order()).toEqual(["1"]);
  expect(first).not.toHaveAttribute("inert");
});

it("lets a new layer open while the one before it finishes", async () => {
  const { rerender } = render(<List names={["one"]} />);
  rerender(<List names={["two"]} />);
  expect(order()).toEqual(["one-", "two"]);
  await finish(0);
  expect(order()).toEqual(["two"]);
});

it("keeps the box around the layers only while one is left", async () => {
  const { rerender } = render(<List names={["a"]} box />);
  rerender(<List names={[]} box />);
  expect(screen.getByTestId("box")).toContainElement(screen.getByTestId("layer-a"));
  await finish(0);
  expect(screen.queryByTestId("box")).toBeNull();
});

it("drops a removed layer at once under reduced motion", () => {
  reduced = true;
  const { rerender } = render(<List names={["a"]} box />);
  rerender(<List names={[]} box />);
  expect(order()).toEqual([]);
  expect(screen.queryByTestId("box")).toBeNull();
});
