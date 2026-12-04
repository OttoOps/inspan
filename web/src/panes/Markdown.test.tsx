import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { mdBlocks } from "./markdown";
import { Markdown } from "./Markdown";

describe("Markdown tables", () => {
  it("checks numeric cells in linear time", () => {
    const t0 = performance.now();
    const { container } = render(<Markdown blocks={mdBlocks("| n |\n| - |\n| " + "1".repeat(80_000) + "x |\n| 2 |")} />);
    expect(performance.now() - t0).toBeLessThan(1500);
    expect(container.querySelector("td.num")).toBeNull();
  });

  it("right-aligns a column of numbers", () => {
    const { container } = render(<Markdown blocks={mdBlocks("| n |\n| - |\n| 1,200 |\n| 3.5% |")} />);
    expect(container.querySelectorAll("td.num")).toHaveLength(2);
  });
});
