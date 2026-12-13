import { useCallback, useContext, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { GateCue, quietGate } from "./GateCue";
import { Icon } from "./icons";
import { PaneNavContext, useRegisterReveal } from "./nav";
import { countUrgency, type PaneSpec } from "./registry";
import { usePaneNews } from "../panes/paneNews";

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
  const count = summary.count === null ? "" : String(summary.count);
  const lead = count.split("/")[0] ?? "";
  const shown = Number(lead) > 99 ? "99+" : lead;
  const news = usePaneNews(spec.id);
  const gate = quietGate(summary, spec.quietCount);
  const name = (count && count !== "0" ? `${spec.title}, ${count.replace("/", " of ")}` : spec.title) + (gate ? `, ${gate}` : "");
  return (
    <button
      type="button"
      role="tab"
      aria-label={news ? `${name}, ${news.label}${selected ? ", select to show" : ""}` : name}
      id={`phone-tab-${spec.id}`}
      className="phone-tab"
      aria-selected={selected}
      aria-controls={`phone-panel-${spec.id}`}
      tabIndex={selected ? 0 : -1}
      onClick={selected && news ? news.show : onSelect}
      onKeyDown={onKey}
    >
      <Icon name={spec.icon} />
      <span className="phone-tab-label">{spec.short ?? spec.title}</span>
      {shown && shown !== "0" ? (
        <span className="side-count num" data-urgency={countUrgency(summary, spec.quietCount)}>
          {shown}
        </span>
      ) : null}
      <GateCue text={gate} />
      {news ? <span className="phone-tab-news" data-urgent={news.urgent ? "" : undefined} aria-hidden="true" /> : null}
    </button>
  );
}

function HoldProbe({ spec, onHold }: { spec: PaneSpec & { useHold: () => boolean }; onHold: (id: string, on: boolean) => void }) {
  const on = spec.useHold();
  useEffect(() => onHold(spec.id, on), [spec.id, on, onHold]);
  return null;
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
  const [held, setHeld] = useState<ReadonlySet<string>>(() => new Set());
  const hold = useCallback(
    (id: string, on: boolean) =>
      setHeld((prev) => {
        if (prev.has(id) === on) return prev;
        const next = new Set(prev);
        if (on) next.add(id);
        else next.delete(id);
        return next;
      }),
    [],
  );
  const mounted = panes.filter((p) => p.id === current?.id || held.has(p.id));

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
        {panes.map((spec) => (spec.useHold ? <HoldProbe key={spec.id} spec={{ ...spec, useHold: spec.useHold }} onHold={hold} /> : null))}
        {mounted.map((spec) => (
          <section
            key={spec.id}
            className="pane phone-pane"
            role="tabpanel"
            id={`phone-panel-${spec.id}`}
            aria-labelledby={`phone-tab-${spec.id}`}
            data-pane={spec.id}
            hidden={spec.id !== current?.id}
          >
            <div className="pane-body">
              <spec.Body />
            </div>
          </section>
        ))}
      </div>
    </PaneNavContext.Provider>
  );
}
