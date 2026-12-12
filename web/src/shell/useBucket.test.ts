import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SHORT_TOUCH, useViewportBucket, viewportBucket } from "./useBucket";

describe("viewportBucket", () => {
  it("puts a short touch screen held sideways in the phone bucket", () => {
    expect(viewportBucket(844, true)).toBe("phone");
    expect(viewportBucket(1120, true)).toBe("phone");
  });

  it("buckets by width alone for a tall or mouse-driven window", () => {
    expect(viewportBucket(390, false)).toBe("phone");
    expect(viewportBucket(844, false)).toBe("tablet");
    expect(viewportBucket(1400, false)).toBe("desktop");
  });

  it("limits the short touch query to tablet widths, as the header CSS does", () => {
    expect(SHORT_TOUCH).toBe("(max-height: 500px) and (pointer: coarse) and (max-width: 1120px)");
  });
});

describe("useViewportBucket", () => {
  const real = window.matchMedia;
  afterEach(() => {
    window.matchMedia = real;
    vi.restoreAllMocks();
  });

  it("follows a change of primary pointer without a resize", () => {
    let matches = true;
    const listeners = new Set<() => void>();
    window.matchMedia = vi.fn(() => ({
      get matches() {
        return matches;
      },
      addEventListener: (_: string, fn: () => void) => listeners.add(fn),
      removeEventListener: (_: string, fn: () => void) => listeners.delete(fn),
    })) as unknown as typeof window.matchMedia;
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(844);
    const { result, unmount } = renderHook(() => useViewportBucket());
    expect(result.current).toBe("phone");
    matches = false;
    act(() => listeners.forEach((fn) => fn()));
    expect(result.current).toBe("tablet");
    unmount();
    expect(listeners.size).toBe(0);
  });
});
