import { describe, expect, it, vi } from "vitest";
import { PaneNavHost } from "./nav";

describe("PaneNavHost", () => {
  it("keeps a reveal asked before a workbench registers and hands it over", () => {
    const host = new PaneNavHost();
    host.reveal("needs");
    const target = vi.fn();
    const off = host.register(target);
    expect(target).toHaveBeenCalledWith("needs");
    host.reveal("prs");
    expect(target).toHaveBeenLastCalledWith("prs");
    off();
    const next = vi.fn();
    host.register(next);
    expect(next).not.toHaveBeenCalled();
  });
});
