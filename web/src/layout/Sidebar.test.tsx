import { describe, expect, it } from "vitest";
import { DISPATCH_PANES } from "../panes";
import { sideLabel } from "./Sidebar";

const spec = (id: string) => {
  const found = DISPATCH_PANES.find((p) => p.id === id);
  if (!found) throw new Error(id);
  return found;
};

describe("sideLabel", () => {
  it("names the pane with its count", () => {
    expect(sideLabel(spec("needs"), 3)).toBe("Needs you, 3 waiting");
    expect(sideLabel(spec("prs"), 1)).toBe("PRs in progress, 1 pull request");
    expect(sideLabel(spec("issues"), 4)).toBe("Issues in progress, 4 open");
  });

  it("reads a filtered count as a share of the total", () => {
    expect(sideLabel(spec("needs"), "3/7")).toBe("Needs you, 3 of 7 waiting");
  });

  it("drops an empty count", () => {
    expect(sideLabel(spec("needs"), 0)).toBe("Needs you");
    expect(sideLabel(spec("initiatives"), null)).toBe("Initiatives");
  });
});
