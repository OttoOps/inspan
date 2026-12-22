import { useCallback, useContext, useEffect, useRef, useState } from "react";
import { GLANCE_PRESET } from "../api/layouts";
import { usePaneMemory } from "../panes/memory";
import type { PrefStorage } from "../theme/prefs";
import { GlanceContext, GlanceOverviewSlot, type GlanceSelection } from "./context";
import { readChoice, writeChoice } from "./document";
import { PaneNavContext, useRegisterReveal } from "./nav";
import type { PaneSpec } from "./registry";

import "./glance.css";

export function usePhoneSection(storage: PrefStorage | null) {
  const [first] = useState(() => readChoice(storage, "phone") === GLANCE_PRESET ? GLANCE_PRESET : "needs");
  const [active, setActive] = usePaneMemory("phone:section", first);
  const [previewKey, setPreviewKey] = usePaneMemory<string | undefined>("phone:preview", undefined);
  const select = (id: string) => {
    setPreviewKey(undefined);
    setActive(id);
    writeChoice(storage, "phone", id);
  };
  return { active, setActive, select, previewKey, setPreviewKey };
}

function HoldProbe({ spec, onHold }: { spec: PaneSpec & { useHold: () => boolean }; onHold: (id: string, on: boolean) => void }) {
  const on = spec.useHold();
  useEffect(() => onHold(spec.id, on), [spec.id, on, onHold]);
  return null;
}

export function PhoneTabs({ panes, storage }: { panes: readonly PaneSpec[]; storage: PrefStorage | null }) {
  const { active, setActive, previewKey, setPreviewKey } = usePhoneSection(storage);
  const [saved, remember] = usePaneMemory<GlanceSelection | null>("phone:glance", null);
  const selection = useRef(saved);
  useEffect(() => () => remember(selection.current), [remember]);
  const [overview, setOverview] = useState<HTMLDivElement | null>(null);
  const glance = active === GLANCE_PRESET;
  const slot = glance ? { target: overview, selection, onPreview: setPreviewKey }
    : active === "needs" && previewKey ? { target: null, previewKey } : null;
  const visible = (id: string) => glance ? id === "needs" || id === "initiatives" : id === active;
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

  const owns = useCallback((id: string) => id === GLANCE_PRESET || panes.some((p) => p.id === id), [panes]);
  const reveal = useCallback((id: string) => {
    if (owns(id)) setActive(id);
  }, [owns, setActive]);
  useRegisterReveal(reveal, owns);
  const outer = useContext(PaneNavContext);
  const revealHere = useCallback((id: string) => (owns(id) ? setActive(id) : outer(id)), [owns, outer, setActive]);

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
                  data-ask-tab={glance && spec.id === "initiatives" ? GLANCE_PRESET : undefined}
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
      </div>
    </PaneNavContext.Provider>
  );
}
