import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { UsageWindow } from "../api/board";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { PaneSummary } from "../layout/registry";
import { useBoard, useBoardStore } from "../store/react";
import { safeStorage } from "../theme/prefs";
import { ErrStrip } from "./FlowQueue";
import type { Back } from "./focusBack";
import { useRoutingAsk, useRoutingOpen } from "./routingReveal";
import { routeMeta, runningLine, runningOf, USAGE_WINDOW_KEY, USAGE_WINDOWS, usageView, windowWord, type Chart } from "./usage";
import { obj, str } from "./queue";
import { statusTip } from "../shell/routing";

function storedWindow(): UsageWindow {
  try {
    const w = safeStorage()?.getItem(USAGE_WINDOW_KEY);
    return USAGE_WINDOWS.find((x) => x === w) ?? "24h";
  } catch {
    return "24h";
  }
}

function storeWindow(w: UsageWindow): void {
  try {
    safeStorage()?.setItem(USAGE_WINDOW_KEY, w);
  } catch {
    return;
  }
}

function Bars({ chart, to }: { chart: Chart; to: string }) {
  return (
    <>
      <div className="rp-series" role="img" aria-label={chart.label}>
        {chart.bars.map((b, i) => (
          <span key={i} className="rp-col" title={b.title}>
            {b.segs.map((s) => (
              <span key={s.id} className={`rp-c${s.color}`} data-id={s.id} style={{ height: `${s.pct}%` }} />
            ))}
          </span>
        ))}
      </div>
      <div className="rp-axis meta">
        <span>{chart.from}</span>
        <span>{to}</span>
      </div>
      <ul className="rp-key meta">
        {chart.key.map((k) => (
          <li key={k.id}>
            <span className={`rp-sw rp-c${k.color}`} aria-hidden="true" />
            {k.extra ? `${k.name} ${k.extra}` : k.name}
          </li>
        ))}
      </ul>
    </>
  );
}

function liveKey(routing: JsonValue | undefined): string {
  const r = obj(routing);
  if (!r) return "";
  return JSON.stringify([r.mode, r.source, r.pool, r.strategy, r.error, r.picks, r.shareBasis, r.window, r.members, r.running, r.runningError, r.tokens]);
}

export function RoutingFold() {
  const [open, setOpen] = useRoutingOpen();
  const [said, setSaid] = useState("");
  return (
    <>
      <button
        type="button"
        className="ni-btn rp-fold"
        data-quiet=""
        aria-expanded={open}
        aria-controls="pane-routing-body"
        aria-label={`${open ? "Hide" : "Show"} launch routing`}
        onClick={() => {
          setOpen(!open);
          setSaid(`Launch routing ${open ? "collapsed" : "expanded"}.`);
        }}
      >
        {open ? "Hide" : "Show"}
      </button>
      <span className="sr" role="status" aria-live="polite">
        {said}
      </span>
    </>
  );
}

export function LaunchRouting() {
  const [open] = useRoutingOpen();
  const [ask, setAsk] = useRoutingAsk();
  const store = useBoardStore();
  const routing = useBoard((s) => s.board?.routing);
  const usage = useBoard((s) => s.usage);
  const labels = useBoard((s) => s.models.data?.instanceLabels);
  const [picked, setPicked] = useState<UsageWindow>(storedWindow);
  const key = liveKey(routing);

  useEffect(() => {
    if (open) void store.refreshUsage(picked);
  }, [open, picked, key, store]);

  useLayoutEffect(() => {
    if (!open || !ask) return;
    setAsk(false);
    const head = document.getElementById("pane-routing-title");
    if (!head) return;
    head.tabIndex = -1;
    head.scrollIntoView?.({ block: "nearest" });
    head.focus();
  }, [open, ask, setAsk]);

  const range = useRef<HTMLDivElement>(null);
  const errBack: Back = () => [range.current?.querySelector<HTMLElement>('[aria-pressed="true"]')];
  const r = obj(routing);
  const live = useMemo(() => (r ? runningOf(r.running) : undefined), [r]);
  const runningError = str(r?.runningError);
  const data = usage.data?.window === picked ? usage.data : null;
  const view = useMemo(() => (data ? usageView(data, r ? live : undefined, labels) : null), [data, r, live, labels]);

  if (!open) return null;

  const pick = (w: UsageWindow) => {
    if (w === picked) return;
    setPicked(w);
    storeWindow(w);
  };

  return (
    <div className="rp-pane">
      <div className="rp-bar">
        <div ref={range} className="ni-seg" role="group" aria-label="Time range">
          {USAGE_WINDOWS.map((w) => (
            <button key={w} type="button" className="ni-seg-btn" aria-pressed={w === picked} onClick={() => pick(w)}>
              {windowWord(w)}
            </button>
          ))}
        </div>
        <span className="meta rp-totals">{view?.totals ?? ""}</span>
      </div>
      {usage.error ? (
        <ErrStrip text={`Could not read launch routing: ${usage.error.message}`} action="Retry" back={errBack} onClose={() => void store.refreshUsage(picked)} />
      ) : null}
      {!view ? (
        usage.error ? null : <p className="pane-note">Reading launch routing.</p>
      ) : (
        <>
          <ul className="rp-members" aria-label="Members">
            {view.members.length ? (
              view.members.map((m) => {
                const pct = m.share === null ? null : Math.round(m.share * 100);
                return (
                  <li key={m.instanceId} className="rp-mem" data-status={m.status} data-member={m.instanceId}>
                    <span className="rdot" data-status={m.status} title={statusTip(m)} aria-hidden="true" />
                    <span className="rp-name" title={m.name}>
                      {m.name}
                    </span>
                    <span className="rp-pct num">{pct === null ? "" : `${pct}%`}</span>
                    {view.pool && pct !== null ? (
                      <span className="rp-meter" aria-hidden="true">
                        <span style={{ width: `${Math.max(0, Math.min(100, pct))}%` }} />
                      </span>
                    ) : null}
                    <span className="meta rp-facts" data-part="facts">
                      {m.facts}
                      {m.limitedUntil ? (
                        <>
                          {" · "}
                          <span className="rp-until">{`resets ${m.limitedUntil}${m.limitReason ? ` (${m.limitReason})` : ""}`}</span>
                        </>
                      ) : null}
                    </span>
                    {m.why ? (
                      <span className="meta rp-facts" data-part="why">
                        {m.why}
                      </span>
                    ) : null}
                  </li>
                );
              })
            ) : (
              <li className="rp-mem" data-status="unknown">
                <span className="rdot" data-status="unknown" aria-hidden="true" />
                <span className="rp-name">Routing unknown</span>
                <span />
                {view.error ? <span className="meta rp-facts">{view.error}</span> : null}
              </li>
            )}
            {view.members.length && view.error ? (
              <li className="rp-mem">
                <span />
                <span className="meta rp-facts">{view.error}</span>
              </li>
            ) : null}
          </ul>
          {view.picks ? (
            <section className="rp-sec" aria-labelledby="rp-picks-h">
              <h3 id="rp-picks-h">Picks over time</h3>
              <Bars chart={view.picks} to="now" />
            </section>
          ) : null}
          <section className="rp-sec" aria-labelledby="rp-tok-h">
            <h3 id="rp-tok-h">Tokens over time</h3>
            <p className="meta">{view.tokensLine}</p>
            {view.providers ? <p className="meta">{view.providers}</p> : null}
            {view.tokens ? <Bars chart={view.tokens} to="now" /> : null}
          </section>
          {view.why ? (
            <section className="rp-sec" aria-labelledby="rp-why-h">
              <h3 id="rp-why-h">Pick and skip reasons</h3>
              <p className="meta">{view.why}</p>
            </section>
          ) : null}
          <section className="rp-sec" aria-labelledby="rp-run-h">
            <h3 id="rp-run-h">Running now</h3>
            <p className="meta">{runningLine(live ?? null, runningError, labels)}</p>
          </section>
          {view.recent.length ? (
            <section className="rp-sec" aria-labelledby="rp-recent-h">
              <h3 id="rp-recent-h">Recent picks</h3>
              <ul className="rp-recent">
                {view.recent.map((p, i) => (
                  <li key={i}>
                    <span className="tm num" title={p.title ?? undefined}>
                      {p.at}
                    </span>
                    <span className="clip">{p.text}</span>
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
        </>
      )}
    </div>
  );
}

export function useRoutingShown(): boolean {
  return useBoard((s) => !!obj(s.board?.routing));
}

export function useRoutingSummary(): PaneSummary {
  const routing = useBoard((s) => s.board?.routing);
  return useMemo(() => ({ count: null, text: routeMeta(routing) || "Routing unknown", urgency: null }), [routing]);
}
