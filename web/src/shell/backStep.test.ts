import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BACK_MARK, useBackStep } from "./backStep";

const marked = () => !!(window.history.state as Record<string, unknown> | null)?.[BACK_MARK];

describe("useBackStep", () => {
  let start: number;
  beforeEach(() => {
    window.history.replaceState(null, "", "/v2/#dispatch");
    start = window.history.length;
  });
  afterEach(() => vi.restoreAllMocks());

  it("pushes one entry while a drawer is open and Back closes it without leaving the page", async () => {
    const onBack = vi.fn();
    const onLand = vi.fn();
    const { rerender } = renderHook(({ open }) => useBackStep(open, onBack, onLand), { initialProps: { open: false } });
    expect(window.history.length).toBe(start);
    rerender({ open: true });
    expect(window.history.length).toBe(start + 1);
    expect(marked()).toBe(true);
    rerender({ open: true });
    expect(window.history.length).toBe(start + 1);
    act(() => window.history.back());
    await waitFor(() => expect(onBack).toHaveBeenCalledTimes(1));
    expect(onLand).toHaveBeenCalledTimes(1);
    expect(marked()).toBe(false);
    expect(window.location.hash).toBe("#dispatch");
  });

  it("drops the entry when the drawer closes another way", async () => {
    const onBack = vi.fn();
    const onLand = vi.fn();
    const { rerender } = renderHook(({ open }) => useBackStep(open, onBack, onLand), { initialProps: { open: true } });
    expect(marked()).toBe(true);
    rerender({ open: false });
    await waitFor(() => expect(marked()).toBe(false));
    await waitFor(() => expect(onLand).toHaveBeenCalledTimes(1));
    expect(onBack).not.toHaveBeenCalled();
  });

  it("keeps one entry when one drawer hands over to another", async () => {
    const back = vi.spyOn(window.history, "back");
    const { rerender } = renderHook(({ open }) => useBackStep(open, vi.fn(), vi.fn()), { initialProps: { open: true } });
    const pushed = window.history.length;
    rerender({ open: false });
    rerender({ open: true });
    await new Promise((r) => setTimeout(r, 10));
    expect(back).not.toHaveBeenCalled();
    expect(window.history.length).toBe(pushed);
    expect(marked()).toBe(true);
  });

  it("reopens right after a close without losing the new entry to the pending Back", async () => {
    const onBack = vi.fn();
    const realBack = window.history.back.bind(window.history);
    let pending: (() => void) | null = null;
    vi.spyOn(window.history, "back").mockImplementation(() => {
      pending = realBack;
    });
    const { rerender } = renderHook(({ open }) => useBackStep(open, onBack, vi.fn()), { initialProps: { open: true } });
    rerender({ open: false });
    await waitFor(() => expect(pending).not.toBeNull());
    rerender({ open: true });
    expect(window.history.length).toBe(start + 1);
    vi.restoreAllMocks();
    const pushed = vi.spyOn(window.history, "pushState");
    act(() => pending!());
    await waitFor(() => expect(pushed).toHaveBeenCalledTimes(1));
    expect(marked()).toBe(true);
    expect(window.history.length).toBe(start + 1);
    act(() => window.history.back());
    await waitFor(() => expect(onBack).toHaveBeenCalledTimes(1));
    expect(marked()).toBe(false);
  });

  it("takes over a drawer entry left by a reload instead of stacking another", async () => {
    window.history.pushState({ [BACK_MARK]: true }, "");
    const left = window.history.length;
    const onBack = vi.fn();
    const { rerender } = renderHook(({ open }) => useBackStep(open, onBack, vi.fn()), { initialProps: { open: false } });
    rerender({ open: true });
    expect(window.history.length).toBe(left);
    act(() => window.history.back());
    await waitFor(() => expect(onBack).toHaveBeenCalledTimes(1));
    expect(marked()).toBe(false);
  });

  it("steps back over a stale drawer entry reached with Forward", async () => {
    const onBack = vi.fn();
    const { rerender } = renderHook(({ open }) => useBackStep(open, onBack, vi.fn()), { initialProps: { open: true } });
    act(() => window.history.back());
    await waitFor(() => expect(onBack).toHaveBeenCalledTimes(1));
    rerender({ open: false });
    const seen: boolean[] = [];
    const spy = (e: PopStateEvent) => seen.push(!!(e.state as Record<string, unknown> | null)?.[BACK_MARK]);
    window.addEventListener("popstate", spy);
    act(() => window.history.forward());
    await waitFor(() => expect(seen).toEqual([true, false]));
    window.removeEventListener("popstate", spy);
    expect(marked()).toBe(false);
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it("gives a drawer reopened during stale Forward cleanup its own entry", async () => {
    const onBack = vi.fn();
    const { rerender } = renderHook(({ open }) => useBackStep(open, onBack, vi.fn()), { initialProps: { open: true } });
    act(() => window.history.back());
    await waitFor(() => expect(onBack).toHaveBeenCalledTimes(1));
    rerender({ open: false });
    const realBack = window.history.back.bind(window.history);
    let pending: (() => void) | null = null;
    vi.spyOn(window.history, "back").mockImplementation(() => {
      pending = realBack;
    });
    act(() => window.history.forward());
    await waitFor(() => expect(pending).not.toBeNull());
    rerender({ open: true });
    vi.restoreAllMocks();
    const pushed = vi.spyOn(window.history, "pushState");
    act(() => pending!());
    await waitFor(() => expect(pushed).toHaveBeenCalledTimes(1));
    expect(marked()).toBe(true);
    expect(onBack).toHaveBeenCalledTimes(1);
    act(() => window.history.back());
    await waitFor(() => expect(onBack).toHaveBeenCalledTimes(2));
    expect(marked()).toBe(false);
  });
});
