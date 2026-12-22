import { render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Ago, ShortName, TaskTitle } from "./TaskTitle";

const parts = (el: React.ReactElement) => {
  const { container } = render(el);
  const seen = container.cloneNode(true) as HTMLElement;
  for (const x of seen.querySelectorAll(".sr")) x.remove();
  return [container.textContent, seen.textContent];
};

describe("short text that keeps the whole", () => {
  it("shows a title without its commit prefix", () => {
    expect(parts(<TaskTitle text="fix(board): keep Glance in place" />)).toEqual(["fix(board): keep Glance in place", "keep Glance in place"]);
    expect(parts(<TaskTitle text="Keep Glance in place" />)).toEqual(["Keep Glance in place", "Keep Glance in place"]);
  });

  it("keeps both parts of similar titles visible with their original terms", () => {
    const title = "fix: Keep the panel open on return";
    const { container } = render(<TaskTitle text={title} shared="Keep the panel open on " />);
    expect(container.textContent).toBe(title);
    expect(container.querySelector(".ttl-shared")?.textContent).toBe("Keep the panel open on ");
    expect(container.querySelector(".ttl")?.textContent).toBe("Keep the panel open on return");
  });

  it("shows the hours of an age", () => {
    expect(parts(<Ago text="1h 27m" />)).toEqual(["1h 27m", "1h"]);
    expect(parts(<Ago text="27m" />)).toEqual(["27m", "27m"]);
  });

  it("shows the short part of a name only when the name holds it", () => {
    expect(parts(<ShortName full="Adopt the media storage plan" short="media storage" />)).toEqual(["Adopt the media storage plan", "media storage"]);
    expect(parts(<ShortName full="Adopt the plan" short="media storage" />)).toEqual(["Adopt the plan", "Adopt the plan"]);
  });
});
