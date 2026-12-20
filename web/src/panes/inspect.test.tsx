import { act, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { InspectProvider, isInspected, useInspector, type Inspector } from "./inspect";

let api: Inspector | null = null;

function Rows() {
  const inspector = useInspector();
  api = inspector;
  const [keys, setKeys] = useState(["n1", "n2"]);
  return (
    <section data-pane="newIssues">
      <button type="button" onClick={() => setKeys(["n2"])}>
        drop n1
      </button>
      {keys.map((k) => (
        <div key={k} className="ni-row" data-key={k}>
          <button type="button" className="ni-t" onClick={(e) => inspector.inspect({ kind: "new", key: k }, e.currentTarget)}>
            inspect {k}
          </button>
        </div>
      ))}
    </section>
  );
}

describe("InspectProvider focus on close", () => {
  it("returns focus to the opener's pane when the opener and its row are gone", async () => {
    render(
      <InspectProvider>
        <Rows />
      </InspectProvider>,
    );
    act(() => screen.getByRole("button", { name: "inspect n1" }).click());
    act(() => screen.getByRole("button", { name: "drop n1" }).click());
    act(() => api?.close());
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "inspect n2" }));
  });
});

function Many({ start }: { start: string[] }) {
  const inspector = useInspector();
  api = inspector;
  const [keys, setKeys] = useState(start);
  return (
    <section data-pane="initiatives">
      {keys.map((k) => (
        <div key={k} className="ni-row" data-key={k}>
          <button type="button" className="ni-t" onClick={(e) => inspector.inspect({ kind: "new", key: k }, e.currentTarget)}>
            inspect {k}
          </button>
          <button type="button" onClick={() => setKeys((ks) => ks.filter((x) => x !== k))}>
            drop {k}
          </button>
        </div>
      ))}
    </section>
  );
}

describe("InspectProvider focus on a gone opener", () => {
  it("lands on the row that took the opener's place, not the first row", () => {
    render(
      <InspectProvider>
        <Many start={["n1", "n2", "n3", "n4"]} />
      </InspectProvider>,
    );
    act(() => screen.getByRole("button", { name: "inspect n3" }).click());
    act(() => screen.getByRole("button", { name: "drop n3" }).click());
    act(() => api?.close());
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "inspect n4" }));
  });

  it("lands on the row above when the last row leaves, skipping neighbours that left too", () => {
    render(
      <InspectProvider>
        <Many start={["n1", "n2", "n3", "n4"]} />
      </InspectProvider>,
    );
    act(() => screen.getByRole("button", { name: "inspect n4" }).click());
    act(() => screen.getByRole("button", { name: "drop n4" }).click());
    act(() => screen.getByRole("button", { name: "drop n3" }).click());
    act(() => api?.close());
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "inspect n2" }));
  });
});

describe("isInspected", () => {
  it("shades a card only for the decision the inspector resolved", () => {
    const cur = { kind: "ticket", key: "th-12", worker: null, card: "c1", decision: "7" } as const;
    const card = { kind: "card", key: "c1" } as const;
    expect(isInspected(cur, card, "7")).toBe(true);
    expect(isInspected(cur, card, "9")).toBe(false);
    expect(isInspected({ ...cur, decision: null }, card, "9")).toBe(true);
  });
});
