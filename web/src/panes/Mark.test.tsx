import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Glyph } from "./Mark";

const left = (mins: number | null) => render(<Glyph state="run" mins={mins} />).container.querySelector(".mark-fresh")?.getAttribute("stroke-dasharray") ?? null;

describe("the ring around running work", () => {
  it("drains over the hour since the last report, then stays empty", () => {
    expect([left(0), left(15), left(60), left(400)]).toEqual(["60 60", "45 60", "0 60", "0 60"]);
  });

  it("draws the plain running glyph when no report time is known", () => {
    expect(left(null)).toBeNull();
  });

  it("belongs to running work only", () => {
    const { container } = render(<Glyph state="wait" mins={5} />);
    expect(container.querySelector(".mark-fresh")).toBeNull();
  });
});
