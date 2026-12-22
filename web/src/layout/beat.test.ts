import { describe, expect, it } from "vitest";
import { heading } from "./beat";

describe("which way a changed glyph travels", () => {
  it("rises when the work got better", () => {
    expect([heading("fail", "run"), heading("wait", "run"), heading("run", "done"), heading("need", "run")]).toEqual([1, 1, 1, 1]);
  });

  it("drops in when the work got worse", () => {
    expect([heading("run", "fail"), heading("run", "need"), heading("pr-green", "alert"), heading("done", "wait")]).toEqual([-1, -1, -1, -1]);
  });

  it("stays put between states of the same standing", () => {
    expect([heading("wait", "idle"), heading("done", "pr-merged")]).toEqual([0, 0]);
  });
});
