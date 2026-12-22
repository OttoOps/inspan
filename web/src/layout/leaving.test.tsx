import { act, render, screen } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LEAVING, useLeaving } from "./leaving";

interface Exit {
  finish(): void;
  cancel(): void;
}

const seen: boolean[] = [];
let exits: Exit[] = [];
let reduced = false;

function Layer({ open, plays }: { open: boolean; plays?: boolean }) {
  const el = useRef<HTMLDivElement>(null);
  const leaving = useLeaving(open, el, { plays });
  seen.push(leaving);
  if (!open && !leaving) return null;
  return (
    <div ref={el} data-testid="layer" role="dialog" aria-modal="true" {...(leaving ? LEAVING : null)}>
      <button type="button">Inside</button>
    </div>
  );
}

const layer = () => screen.queryByTestId("layer");
const settle = (end: () => void) =>
  act(async () => {
    end();
    await Promise.resolve();
  });

beforeEach(() => {
  seen.length = 0;
  exits = [];
  reduced = false;
  vi.stubGlobal("matchMedia", () => ({ matches: reduced }));
  HTMLElement.prototype.getAnimations = () => {
    let finish!: () => void;
    let cancel!: () => void;
    const finished = new Promise<void>((yes, no) => {
      finish = yes;
      cancel = () => no(new DOMException("cancelled", "AbortError"));
    });
    exits.push({ finish, cancel });
    const entrance = { finished: new Promise<void>(() => {}) };
    return [entrance, { transitionProperty: "translate", finished }] as unknown as Animation[];
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  delete (HTMLElement.prototype as Partial<HTMLElement>).getAnimations;
});

it.each(["finish", "cancel"] as const)("keeps a closing layer inert, closed to dialog checks and unfocused until its exit ends by %s", async (end) => {
  const { rerender } = render(<Layer open />);
  screen.getByRole("button", { name: "Inside" }).focus();
  rerender(<Layer open={false} />);
  expect(layer()).toHaveAttribute("inert");
  expect(layer()).toHaveAttribute("data-leaving", "");
  expect(layer()).not.toHaveAttribute("role");
  expect(layer()).not.toHaveAttribute("aria-modal");
  expect(document.body).toHaveFocus();
  await settle(exits[0]![end]);
  expect(layer()).toBeNull();
});

it("stays open when the exit it was reopened from ends", async () => {
  const { rerender } = render(<Layer open />);
  rerender(<Layer open={false} />);
  const first = layer();
  rerender(<Layer open />);
  await settle(exits[0]!.cancel);
  expect(layer()).toBe(first);
  expect(layer()).toHaveAttribute("role", "dialog");
  expect(layer()).not.toHaveAttribute("inert");

  rerender(<Layer open={false} />);
  await settle(exits[0]!.finish);
  expect(layer()).toHaveAttribute("inert");
  await settle(exits[1]!.finish);
  expect(layer()).toBeNull();
});

it.each([
  ["reduced motion is on", () => void (reduced = true), undefined],
  ["its caller plays no exit", () => {}, false],
])("goes at once when %s", (_, set, plays) => {
  set();
  const { rerender } = render(<Layer open plays={plays} />);
  rerender(<Layer open={false} plays={plays} />);
  expect(layer()).toBeNull();
  expect(seen).not.toContain(true);
});

it("goes at once when only its entrance is still playing", () => {
  HTMLElement.prototype.getAnimations = () => [{ finished: new Promise<void>(() => {}) } as unknown as Animation];
  const { rerender } = render(<Layer open />);
  rerender(<Layer open={false} />);
  expect(layer()).toBeNull();
});
