import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Suspense } from "react";
import { describe, expect, it, vi } from "vitest";
import { PartGuard, lazyPart } from "./lazy";

describe("lazyPart", () => {
  it("asks once for a chunk that fails and again only on Try again", async () => {
    const load = vi
      .fn<() => Promise<() => string>>()
      .mockRejectedValueOnce(new Error("chunk gone"))
      .mockResolvedValue(() => "Loaded part");
    const Part = lazyPart(load);
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    await act(async () => {
      render(
        <PartGuard name="Settings">
          <Suspense fallback="Loading">
            <Part />
          </Suspense>
        </PartGuard>,
      );
    });
    expect(await screen.findByRole("alert")).toHaveTextContent("Settings did not load.");
    expect(load).toHaveBeenCalledTimes(1);
    await act(async () => {
      await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    });
    expect(await screen.findByText("Loaded part")).toBeInTheDocument();
    expect(load).toHaveBeenCalledTimes(2);
  });
});
