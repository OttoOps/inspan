import { useCallback, useContext, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "./icons";
import { PaneNavContext, useRegisterReveal } from "./nav";
import type { PaneSpec } from "./registry";

function PhoneTab({
  spec,
  selected,
  onSelect,
  onKey,
}: {
  spec: PaneSpec;
  selected: boolean;
  onSelect: () => void;
  onKey: (e: KeyboardEvent<HTMLButtonElement>) => void;
}) {
  const summary = spec.useSummary();
  return (
    <button
      type="button"
      role="tab"
      id={`phone-tab-${spec.id}`}
      className="phone-tab"
      aria-selected={selected}
      aria-controls={`phone-panel-${spec.id}`}
      tabIndex={selected ? 0 : -1}
      onClick={onSelect}
      onKeyDown={onKey}
    >
      <Icon name={spec.icon} />
      <span className="phone-tab-label">{spec.title}</span>
      {summary.count !== null ? (
        <span className="side-count num" data-urgency={summary.urgency ?? undefined}>
          {summary.count}
        </span>
      ) : null}
    </button>
  );
}

const STEP: Record<string, (i: number, n: number) => number> = {
  ArrowRight: (i, n) => (i + 1) % n,
  ArrowLeft: (i, n) => (i - 1 + n) % n,
  Home: () => 0,
  End: (_i, n) => n - 1,
};

export function PhoneTabs({ panes }: { panes: readonly PaneSpec[] }) {
  const [active, setActive] = useState(panes[0]?.id ?? "");
  const bar = useRef<HTMLDivElement>(null);
  const current = panes.find((p) => p.id === active) ?? panes[0];

  const move = (e: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const step = STEP[e.key];
    if (!step || panes.length === 0) return;
    e.preventDefault();
    const next = panes[step(index, panes.length)];
    if (!next) return;
    setActive(next.id);
    bar.current?.querySelector<HTMLElement>(`#phone-tab-${next.id}`)?.focus();
  };

  const reveal = useCallback(
    (id: string) => {
      if (panes.some((p) => p.id === id)) setActive(id);
    },
    [panes],
  );
  useRegisterReveal(reveal);
  const outer = useContext(PaneNavContext);
  const revealHere = useCallback((id: string) => (panes.some((p) => p.id === id) ? setActive(id) : outer(id)), [panes, outer]);

  return (
    <PaneNavContext.Provider value={revealHere}>
      <div className="phone">
        <div className="phone-bar" role="tablist" aria-label="Board sections" ref={bar}>
          {panes.map((spec, i) => (
            <PhoneTab key={spec.id} spec={spec} selected={spec.id === current?.id} onSelect={() => setActive(spec.id)} onKey={(e) => move(e, i)} />
          ))}
        </div>
        {current ? (
          <section
            className="pane phone-pane"
            role="tabpanel"
            id={`phone-panel-${current.id}`}
            aria-labelledby={`phone-tab-${current.id}`}
            data-pane={current.id}
          >
            <div className="pane-body">
              <current.Body />
            </div>
          </section>
        ) : null}
      </div>
    </PaneNavContext.Provider>
  );
}
