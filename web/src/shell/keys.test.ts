import { afterEach, describe, expect, it } from "vitest";
import { holdKeys, singleKey } from "./keys";

const press = (key: string) => new KeyboardEvent("keydown", { key });

describe("singleKey", () => {
  let release = () => {};
  afterEach(() => release());

  it("refuses every single-key shortcut while a hold is on", () => {
    let held = true;
    release = holdKeys(() => held);
    expect(singleKey(press("/"))).toBe(false);
    held = false;
    expect(singleKey(press("/"))).toBe(true);
    held = true;
    release();
    expect(singleKey(press("/"))).toBe(true);
  });
});
