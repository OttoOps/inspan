import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { changeRef, onForge } from "../forge";
import { Icon } from "../layout/icons";
import { still } from "../layout/spring";
import { Checks as JourneyChecks } from "../panes/Journey";
import { LANDED } from "../panes/journey";
import { Glyph, type MarkState } from "../panes/Mark";
import { age, shortRef } from "../panes/needs";
import type { LivePr } from "../panes/prs";
import { RefText, RefTime } from "../panes/RefChip";
import type { NextGate, RouteStop, TicketRoute, TicketStory, TimelineEntry } from "./model";
import { ExtLink } from "./parts";

const EVENTS_CAP = 12;
const CLEAR_HOLD_MS = 900;
const FOLD_FALLBACK_MS = 4500;

function RibbonGlyph({ status, proven, tone }: { status: RouteStop["status"]; proven: boolean; tone: MarkState }) {
  if (status === "past") {
    if (proven) {
      return (
        <svg className="insp-rib-ic insp-rib-proven" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" focusable="false">
          <path d="M2 6.5 4.8 9.2 10 3.2" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      );
    }
    return (
      <svg className="insp-rib-ic insp-rib-passed" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" focusable="false">
        <circle cx="6" cy="6" r="3.2" fill="currentColor" />
      </svg>
    );
  }
  if (status === "next") {
    return (
      <svg className="insp-rib-ic" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" focusable="false">
        <circle cx="6" cy="6" r="4" fill="none" stroke="currentColor" strokeWidth="1.5" strokeDasharray="2 2" />
      </svg>
    );
  }
  return <Glyph state={tone} />;
}

function EventList({ events, now, label }: { events: readonly TimelineEntry[]; now: number; label: string }) {
  const [showAll, setShowAll] = useState(false);
  if (!events.length) return null;
  const overflow = events.length > EVENTS_CAP;
  const visible = overflow && !showAll ? events.slice(0, EVENTS_CAP) : events;
  const hidden = events.length - EVENTS_CAP;
  return (
    <div className="insp-ev-wrap">
      <ol className="insp-events" aria-label={label}>
        {visible.map((e) => (
          <li key={e.key} className="insp-ev" data-tone={e.tone}>
            <span className="insp-ev-dot" aria-hidden="true" />
            <div className="insp-ev-body">
              <span className="insp-ev-head">
                <span className="insp-ev-stage">{e.stage}</span>
                {e.sub ? <span className="insp-ev-sub">{e.sub}</span> : null}
                {e.iso || e.local ? (
                  <span className="insp-ev-at num">{e.iso && Date.parse(e.iso) ? age(e.iso, now) : e.local}</span>
                ) : null}
              </span>
              {e.text ? (
                <RefTime at={e.iso}>
                  <p className="insp-ev-txt">
                    <RefText text={e.text} />
                  </p>
                </RefTime>
              ) : null}
            </div>
          </li>
        ))}
      </ol>
      {overflow ? (
        <button type="button" className="insp-crew-more" aria-expanded={showAll} onClick={() => setShowAll((v) => !v)}>
          {showAll ? "Show fewer events" : `Show ${hidden} earlier ${hidden === 1 ? "event" : "events"}`}
        </button>
      ) : null}
    </div>
  );
}

interface TrackedGate {
  gate: NextGate;
  state: "active" | "cleared" | "folding";
  proof?: string;
}

function mergeGates(prev: readonly TrackedGate[], next: readonly NextGate[], clears: ReadonlyMap<string, string>): TrackedGate[] {
  const nextByKey = new Map(next.map((g) => [g.key, g]));
  const out: TrackedGate[] = [];
  const placed = new Set<string>();
  const said = new Set<string>();
  for (const row of prev) {
    const live = nextByKey.get(row.gate.key);
    const proof = clears.get(row.gate.key);
    if (live) {
      out.push({ gate: live, state: "active" });
      placed.add(live.key);
    } else if (proof && !said.has(proof)) {
      out.push(row.state === "active" ? { gate: row.gate, state: "cleared", proof } : { ...row, proof });
      said.add(proof);
    }
  }
  for (const g of next) {
    if (!placed.has(g.key)) out.push({ gate: g, state: "active" });
  }
  return out;
}

function LiveConditions({
  gates,
  clears,
  heading,
  unlockLine,
  actionSlot,
}: {
  gates: readonly NextGate[];
  clears: ReadonlyMap<string, string>;
  heading: string;
  unlockLine: string;
  actionSlot?: ReactNode;
}) {
  const [rows, setRows] = useState<TrackedGate[]>(() => gates.map((gate) => ({ gate, state: "active" })));
  const [held, setHeld] = useState(false);
  const pointerIn = useRef(false);
  const focusIn = useRef(false);
  const boxRef = useRef<HTMLDivElement>(null);

  const gateSig = [...gates.map((g) => `${g.key}:${g.tone}:${g.text}`), ...[...clears].map((c) => c.join(":"))].join("|");
  const prevSig = useRef(gateSig);
  useEffect(() => {
    if (prevSig.current === gateSig) return;
    prevSig.current = gateSig;
    setRows((prev) => mergeGates(prev, gates, clears));
  }, [gateSig, gates, clears]);

  const hasCleared = rows.some((r) => r.state === "cleared");
  const hasFolding = rows.some((r) => r.state === "folding");

  useEffect(() => {
    if (!hasCleared || held) return;
    const delay = still() ? 0 : CLEAR_HOLD_MS;
    const t = setTimeout(() => {
      if (still()) {
        setRows((prev) => prev.filter((r) => r.state === "active"));
      } else {
        setRows((prev) => prev.map((r) => (r.state === "cleared" ? { ...r, state: "folding" } : r)));
      }
    }, delay);
    return () => clearTimeout(t);
  }, [hasCleared, held]);

  useEffect(() => {
    if (!hasFolding) return;
    const t = setTimeout(() => {
      setRows((prev) => prev.filter((r) => r.state !== "folding"));
    }, FOLD_FALLBACK_MS);
    return () => clearTimeout(t);
  }, [hasFolding]);

  const syncHeld = () => setHeld(pointerIn.current || focusIn.current);

  if (!rows.length && !unlockLine) return null;

  return (
    <div
      ref={boxRef}
      className="insp-then-deck"
      data-held={held ? "" : undefined}
      onPointerEnter={() => {
        pointerIn.current = true;
        syncHeld();
      }}
      onPointerLeave={() => {
        pointerIn.current = false;
        syncHeld();
      }}
      onFocusCapture={() => {
        focusIn.current = true;
        syncHeld();
      }}
      onBlurCapture={(e) => {
        if (!boxRef.current?.contains(e.relatedTarget as Node | null)) {
          focusIn.current = false;
          syncHeld();
        }
      }}
    >
      <div className="insp-then-head">
        <span className="insp-next-k">{heading}</span>
      </div>
      {rows.length ? (
        <div className="insp-then-row">
          <ul className="insp-next-list">
            {rows.map(({ gate, state, proof }) => {
              const cleared = state !== "active";
              const tone = cleared ? "done" : gate.tone;
              return (
                <li
                  key={gate.key}
                  className="insp-cond-row"
                  data-tone={tone}
                  data-cond-state={state}
                  data-owner={gate.owner && !cleared ? "" : undefined}
                  onTransitionEnd={(e) => {
                    if (state === "folding" && e.propertyName === "grid-template-rows") {
                      setRows((prev) => prev.filter((r) => r.gate.key !== gate.key));
                    }
                  }}
                >
                  <div className="insp-cond-in">
                    {cleared ? (
                      <span className="insp-cond-ic s-done" aria-hidden="true">
                        <Glyph state="done" />
                      </span>
                    ) : gate.owner ? (
                      <span className="insp-cond-ic s-need" aria-hidden="true">
                        <Glyph state="need" />
                      </span>
                    ) : (
                      <span className="insp-next-dot" aria-hidden="true" />
                    )}
                    <span>{cleared ? proof : gate.text}</span>
                  </div>
                </li>
              );
            })}
          </ul>
          {actionSlot ? <span className="insp-then-act">{actionSlot}</span> : null}
        </div>
      ) : null}
      {unlockLine ? <p className="insp-then-foot">{unlockLine}</p> : null}
    </div>
  );
}

export interface RouteViewProps {
  route: TicketRoute;
  story: TicketStory;
  openPrs: readonly LivePr[];
  refOf(p: LivePr): string;
  now: number;
  hasDecision: boolean;
  latestLabel?: string;
  latestBody: ReactNode;
  latestMeta: ReactNode;
  crewSlot: ReactNode;
  extraPrSlot: ReactNode;
  extraChecks: readonly (readonly [MarkState, string])[];
  sparseHint?: string;
  actionSlot?: ReactNode;
}

export function RouteView({
  route,
  story,
  openPrs,
  refOf,
  now,
  hasDecision,
  latestLabel,
  latestBody,
  latestMeta,
  crewSlot,
  extraPrSlot,
  extraChecks,
  sparseHint,
  actionSlot,
}: RouteViewProps) {
  const uid = useId();
  const liveIdx = Math.min(route.stage, route.stops.length - 1);
  const [selected, setSelected] = useState(liveIdx);
  const [showStageEarlier, setShowStageEarlier] = useState(false);
  const prevLiveIdx = useRef(liveIdx);

  useEffect(() => {
    if (prevLiveIdx.current !== liveIdx) {
      const wasOnLive = selected === prevLiveIdx.current;
      prevLiveIdx.current = liveIdx;
      if (wasOnLive) setSelected(liveIdx);
    }
  }, [liveIdx, selected]);

  const ribbonRef = useRef<HTMLDivElement>(null);
  const markerRef = useRef<HTMLSpanElement>(null);
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const mountedRef = useRef(false);

  const placeMarker = useCallback(() => {
    const marker = markerRef.current;
    const ribbon = ribbonRef.current;
    const tab = tabRefs.current[selected];
    if (!marker || !ribbon || !tab) return;
    const rr = ribbon.getBoundingClientRect();
    const tr = tab.getBoundingClientRect();
    if (!rr.width || !tr.width) return;
    marker.style.setProperty("--mx", `${Math.round(tr.left - rr.left)}px`);
    marker.style.setProperty("--mw", `${Math.round(tr.width)}px`);
    marker.dataset.placed = "true";
    if (mountedRef.current) marker.dataset.ready = "true";
    mountedRef.current = true;
  }, [selected]);

  useLayoutEffect(() => {
    placeMarker();
    if (typeof ResizeObserver === "undefined" || !ribbonRef.current) return;
    const ro = new ResizeObserver(placeMarker);
    ro.observe(ribbonRef.current);
    for (const tab of tabRefs.current) if (tab) ro.observe(tab);
    return () => ro.disconnect();
  }, [placeMarker, route.stage]);

  const currentStop = route.stops[liveIdx] ?? route.stops[route.stops.length - 1]!;
  const pickedStop = route.stops[selected] ?? currentStop;
  const viewingLive = selected === liveIdx;

  const onTabKey = (e: KeyboardEvent<HTMLButtonElement>, idx: number) => {
    const last = route.stops.length - 1;
    let next: number | null = null;
    if (e.key === "ArrowRight") next = idx >= last ? 0 : idx + 1;
    else if (e.key === "ArrowLeft") next = idx <= 0 ? last : idx - 1;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = last;
    if (next === null) return;
    e.preventDefault();
    setSelected(next);
    tabRefs.current[next]?.focus();
  };

  const directUnlocks = route.unlocks.filter((d) => d.direct).length;
  const furtherUnlocks = route.unlocks.length - directUnlocks;
  const unlockLine = route.unlocks.length
    ? `Merging unlocks ${shortRef(route.unlocks[0]!.id)}${
        directUnlocks > 1 ? ` +${directUnlocks - 1} direct` : ""
      }${furtherUnlocks > 0 ? ` · ${furtherUnlocks} further downstream` : ""}`
    : "";

  const currentStageEvents = currentStop.events;
  const latestKey = story.entries[0]?.key ?? "";
  const stageEarlier = currentStageEvents.filter((e) => e.key !== latestKey && !!e.text);
  const histId = `${uid}-hist`;
  const panelId = `${uid}-panel`;

  const finished = route.stage >= LANDED;
  const liveHeading = finished ? "Finished" : hasDecision ? "Behind this decision" : "Happening now";
  const showLiveHead = !hasDecision || !!latestBody || !!latestMeta || stageEarlier.length > 0;

  const condHeading =
    route.stage >= 3
      ? route.waitingOn.some((g) => g.owner)
        ? "Waiting on you"
        : route.stage >= LANDED
          ? "After merge"
          : "Before it can merge"
      : "Before it can merge";

  const markerTone = pickedStop.status === "now" ? pickedStop.tone : pickedStop.proven ? "done" : "idle";

  return (
    <section className="insp-deck-sec" aria-label={`Progress: ${currentStop.label}`}>
      <div className="insp-ribbon-wrap">
        <div ref={ribbonRef} className="insp-ribbon" role="tablist" aria-label="Ticket stages">
          <span ref={markerRef} className="insp-rib-marker" data-tone={markerTone} aria-hidden="true" />
          {route.stops.map((stop, idx) => {
            const isSel = selected === idx;
            const spent = stop.duration ? (stop.status === "now" ? `${stop.duration} so far` : `took ${stop.duration}`) : "";
            return (
              <span key={stop.label} className="insp-rib-slot" role="presentation">
                {idx > 0 ? <span className="insp-rib-sep" data-status={stop.status} aria-hidden="true" /> : null}
                <button
                  ref={(el) => {
                    tabRefs.current[idx] = el;
                  }}
                  type="button"
                  role="tab"
                  id={`${uid}-tab-${idx}`}
                  aria-selected={isSel}
                  aria-controls={panelId}
                  tabIndex={isSel ? 0 : -1}
                  className={`insp-rib-btn${stop.status === "now" ? ` s-${stop.tone}` : ""}`}
                  data-status={stop.status}
                  data-tone={stop.tone}
                  data-proven={stop.proven ? "" : undefined}
                  data-selected={isSel ? "" : undefined}
                  aria-current={stop.status === "now" ? "step" : undefined}
                  title={`${stop.label}: ${[stop.said, spent].filter(Boolean).join(", ")}`}
                  onClick={() => setSelected(idx)}
                  onKeyDown={(e) => onTabKey(e, idx)}
                >
                  <RibbonGlyph status={stop.status} proven={stop.proven} tone={stop.tone} />
                  <span className="insp-rib-lbl" data-label={stop.label}>
                    {stop.label}
                  </span>
                  <span className="sr">{`, ${[stop.said, spent].filter(Boolean).join(", ")}`}</span>
                  {stop.duration ? (
                    <span className="insp-rib-meta num" aria-hidden="true">
                      {stop.duration}
                    </span>
                  ) : null}
                </button>
              </span>
            );
          })}
        </div>
      </div>

      <div
        id={panelId}
        role="tabpanel"
        aria-labelledby={`${uid}-tab-${selected}`}
        className="insp-now-deck"
        data-tone={viewingLive ? (hasDecision ? "quiet" : currentStop.tone) : "quiet"}
      >
        {viewingLive ? (
          <div className="insp-now-body">
            {showLiveHead ? (
              <div className="insp-now-head">
                <span className="insp-now-k">{liveHeading}</span>
                {stageEarlier.length ? (
                  <button
                    type="button"
                    className="insp-hist-btn num"
                    aria-expanded={showStageEarlier}
                    aria-controls={histId}
                    onClick={() => setShowStageEarlier((v) => !v)}
                  >
                    <span className="insp-hist-pill">
                      {showStageEarlier ? "Hide earlier" : `+${stageEarlier.length} earlier in ${currentStop.label}`}
                      <span className="insp-stop-chev" aria-hidden="true">
                        <Icon name="chevron" small />
                      </span>
                    </span>
                  </button>
                ) : null}
              </div>
            ) : null}

            {latestBody || latestMeta ? (
              <div className="insp-stop-note" role={latestLabel ? "region" : undefined} aria-label={latestLabel}>
                {latestBody}
                {latestMeta}
              </div>
            ) : null}

            {sparseHint ? <p className="insp-sparse-hint">{sparseHint}</p> : null}

            {stageEarlier.length ? (
              <div id={histId} className="insp-fold" data-open={showStageEarlier ? "" : undefined} inert={!showStageEarlier}>
                <div className="insp-fold-in">
                  <EventList events={stageEarlier} now={now} label={`Earlier ${currentStop.label} events`} />
                </div>
              </div>
            ) : null}

            {extraPrSlot || extraChecks.length ? (
              <div className="insp-stop-pr">
                {extraPrSlot}
                {extraChecks.length ? (
                  <span className="insp-stop-checks">
                    <JourneyChecks list={extraChecks} />
                  </span>
                ) : null}
              </div>
            ) : null}

            {crewSlot}
          </div>
        ) : (
          <div className="insp-now-body insp-stage-view">
            <div className="insp-now-head">
              <span className="insp-stage-h">
                <span className="insp-now-k">{pickedStop.label}</span>
                {pickedStop.duration ? (
                  <span className="insp-stage-dur num" title="From the first worker's launch to the first review report">{`took ${pickedStop.duration}`}</span>
                ) : null}
                {pickedStop.status === "next" ? <span className="insp-stage-dur">not started yet</span> : null}
              </span>
              <button type="button" className="insp-hist-btn" onClick={() => setSelected(liveIdx)}>
                <span className="insp-hist-pill">{`Back to ${currentStop.label}`}</span>
              </button>
            </div>

            {pickedStop.status === "past" ? (
              <>
                {pickedStop.index === 1 && openPrs.length > 0 ? (
                  <div className="insp-stage-prs">
                    <span className="insp-meta">{`${openPrs.length === 1 ? "Pull request" : "Pull requests"} opened:`}</span>
                    {openPrs.map((p) => (
                      <ExtLink key={p.url} className="insp-chip insp-stage-prl" href={p.url} label={`Open ${changeRef(p)} ${onForge(p.url)}`}>
                        {refOf(p)}
                      </ExtLink>
                    ))}
                  </div>
                ) : null}
                {pickedStop.events.length ? (
                  <EventList events={pickedStop.events} now={now} label={`${pickedStop.label} history`} />
                ) : (
                  <p className="insp-meta">{`No recorded events for ${pickedStop.label}.`}</p>
                )}
              </>
            ) : (
              <div className="insp-stop-note">
                <p className="insp-meta">{pickedStop.summary || `${pickedStop.label} follows ${currentStop.label}.`}</p>
                {pickedStop.index === 3 && route.waitingOn.length > 0 ? (
                  <ul className="insp-next-list">
                    {route.waitingOn.map((g) => (
                      <li key={g.key} data-tone={g.tone}>
                        <div className="insp-cond-in">
                          <span className="insp-next-dot" aria-hidden="true" />
                          <span>{g.text}</span>
                        </div>
                      </li>
                    ))}
                  </ul>
                ) : null}
              </div>
            )}
          </div>
        )}
        {viewingLive || actionSlot ? (
          <LiveConditions gates={route.waitingOn} clears={route.clears} heading={condHeading} unlockLine={unlockLine} actionSlot={actionSlot} />
        ) : null}
      </div>
    </section>
  );
}

export function FlowArrow({ dir }: { dir: "in" | "out" }) {
  return (
    <span className="insp-flow-ic" data-dir={dir} aria-hidden="true">
      <Icon name="chevron" small />
    </span>
  );
}
