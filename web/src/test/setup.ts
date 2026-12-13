import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach, beforeAll } from "vitest";
import { preloadParts } from "../shell/lazy";
import { FOLD_KEY, forgetAskFolds } from "../panes/askFold";

class StillResizeObserver {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}

globalThis.ResizeObserver ??= StillResizeObserver;

beforeAll(async () => {
  await preloadParts();
});

afterEach(() => {
  cleanup();
  window.localStorage.removeItem(FOLD_KEY);
  forgetAskFolds();
});
