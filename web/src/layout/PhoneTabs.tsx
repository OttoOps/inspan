import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { GLANCE_PRESET } from "../api/layouts";
import type { PrefStorage } from "../theme/prefs";
import { GlanceContext, GlanceOverviewSlot, type GlanceSelection } from "./context";
import { readChoice, writeChoice } from "./document";
import { Icon } from "./icons";
import { PaneNavContext, useRegisterReveal } from "./nav";
import { countUrgency, type PaneSpec } from "./registry";
import { usePaneNews } from "../panes/paneNews";
import "./glance.css";

type Section = Pick<PaneSpec, "id" | "title" | "short" | "icon" | "useSummary" | "quietCount">;

const GLANCE: Section = {
  id: GLANCE_PRESET,
  title: "Glance",
  icon: "overview",
  useSummary: () => ({ count: null, text: "", urgency: null }),
};

function PhoneTab({
  spec,
  selected,
  overview,
  onSelect,
  onKey,
}: {
  spec: Section;
  selected: boolean;
  overview: boolean;
  onSelect: () => void;
  onKey: (e: KeyboardEvent<HTMLButtonElement>) => void;
}) {
  const summary = spec.useSummary();
  const count = summary.count === null ? "" : String(summary.count);
  const lead = count.split("/")[0] ?? "";
  const shown = Number(lead) > 99 ? "99+" : lead;
  const stuck = summary.urgency === "blocker" ? /^\d+/.exec(summary.text)?.[0] : undefined;
  const news = usePaneNews(spec.id);
  const name = count && count !== "0" ? `${spec.title}, ${count.replace("/", " of ")}` : spec.title;
  return (
    <button
      type="button"
      role="tab"
      title={stuck ? summary.text : undefined}
      aria-label={news ? `${name}, ${news.label}${selected ? ", select to show" : ""}` : name}
      id={`phone-tab-${spec.id}`}
      className="phone-tab"
      aria-selected={selected}
      aria-controls={`phone-panel-${spec.id}`}
      tabIndex={selected ? 0 : -1}
      onClick={() => {
        onSelect();
        if (selected) news?.show();
      }}
      onKeyDown={onKey}
    >
      <Icon name={spec.icon} />
      <span className="phone-tab-label">{spec.short ?? spec.title}</span>
      {shown && shown !== "0" ? (
        <span className="side-count num" data-urgency={countUrgency(summary, spec.quietCount)}>
          {shown}
        </span>
      ) : null}
      {stuck ? (
        <span className="phone-tab-stuck num" data-due={!overview && spec.id === "needs" ? "" : undefined} aria-hidden="true">
          {!overview && spec.id === "needs" ? `${shown} due` : stuck}
        </span>
      ) : null}
      {news ? <span className="phone-tab-news" data-urgent={news.urgent ? "" : undefined} aria-hidden="true" /> : null}
    </button>
  );
}

function HoldProbe({ spec, onHold }: { spec: PaneSpec & { useHold: () => boolean }; onHold: (id: string, on: boolean) => void }) {
  const on = spec.useHold();
  useEffect(() => onHold(spec.id, on), [spec.id, on, onHold]);
  return null;
}

const BAR_HEIGHT = "--phone-bar-height";

const STEP: Record<string, (i: number, n: number) => number> = {
  ArrowRight: (i, n) => (i + 1) % n,
  ArrowLeft: (i, n) => (i - 1 + n) % n,
  Home: () => 0,
  End: (_i, n) => n - 1,
};

export function PhoneTabs({ panes, storage }: { panes: readonly PaneSpec[]; storage: PrefStorage | null }) {
  const sections = [GLANCE, ...panes];
  const [active, setActive] = useState(() => readChoice(storage, "phone") === GLANCE.id ? GLANCE.id : panes[0]?.id);
  const bar = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = bar.current;
    const app = el?.closest<HTMLElement>(".app");
    if (!el || !app || typeof ResizeObserver === "undefined") return;
    const measure = () => {
      const height = Math.ceil(el.getBoundingClientRect().height);
      if (height) app.style.setProperty(BAR_HEIGHT, `${height}px`);
      else app.style.removeProperty(BAR_HEIGHT);
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el, { box: "border-box" });
    return () => {
      watch.disconnect();
      app.style.removeProperty(BAR_HEIGHT);
    };
  }, []);
  const selection = useRef<GlanceSelection | null>(null);
  const [previewKey, setPreviewKey] = useState<string>();
  const [overview, setOverview] = useState<HTMLDivElement | null>(null);
  const glance = active === GLANCE.id;
  const slot = glance ? { target: overview, selection, onPreview: setPreviewKey }
    : active === "needs" && previewKey ? { target: null, previewKey } : null;
  const visible = (id: string) => glance ? id === "needs" || id === "initiatives" : id === active;
  const select = (id: string) => {
    setPreviewKey(undefined);
    setActive(id);
    writeChoice(storage, "phone", id);
  };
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
  const mounted = panes.filter((p) => visible(p.id) || held.has(p.id));

  const move = (e: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const step = STEP[e.key];
    if (!step) return;
    e.preventDefault();
    const next = sections[step(index, sections.length)];
    if (!next) return;
    select(next.id);
    bar.current?.querySelector<HTMLElement>(`#phone-tab-${next.id}`)?.focus();
  };

  const owns = useCallback((id: string) => id === GLANCE.id || panes.some((p) => p.id === id), [panes]);
  const reveal = useCallback((id: string) => {
    if (owns(id)) setActive(id);
  }, [owns]);
  useRegisterReveal(reveal, owns);
  const outer = useContext(PaneNavContext);
  const revealHere = useCallback((id: string) => (owns(id) ? setActive(id) : outer(id)), [owns, outer]);

  return (
    <PaneNavContext.Provider value={revealHere}>
      <div className="phone">
        {panes.map((spec) => (spec.useHold ? <HoldProbe key={spec.id} spec={{ ...spec, useHold: spec.useHold }} onHold={hold} /> : null))}
        <GlanceContext.Provider value={glance ? "phone" : false}>
          <div className="phone-page" role={glance ? "tabpanel" : undefined} id="phone-panel-glance" aria-labelledby={glance ? "phone-tab-glance" : undefined}>
            {glance ? <div className="phone-overview" ref={setOverview} /> : null}
            <GlanceOverviewSlot.Provider value={slot}>
              {mounted.map((spec) => (
                <section
                  key={spec.id}
                  className="pane phone-pane"
                  role={glance ? "region" : "tabpanel"}
                  id={`phone-panel-${spec.id}`}
                  aria-labelledby={`phone-tab-${spec.id}`}
                  data-pane={spec.id}
                  data-ask-tab={glance && spec.id === "initiatives" ? GLANCE.id : undefined}
                  hidden={!visible(spec.id)}
                >
                  <div className="pane-body">
                    <spec.Body />
                  </div>
                </section>
              ))}
            </GlanceOverviewSlot.Provider>
          </div>
        </GlanceContext.Provider>
        <div className="phone-bar" role="tablist" aria-label="Board sections" ref={bar}>
          {sections.map((spec, i) => (
            <PhoneTab key={spec.id} spec={spec} overview={glance} selected={spec.id === active} onSelect={() => select(spec.id)} onKey={(e) => move(e, i)} />
          ))}
        </div>
      </div>
    </PaneNavContext.Provider>
  );
}
