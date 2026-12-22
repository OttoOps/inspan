import { useId, type KeyboardEvent } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import type { Ctx } from "../inspector/model";
import { ProjectStatus } from "../panes/ProjectStatus";
import { refKey, shortRef } from "../panes/needs";
import type { RowMenuHandlers } from "../shell/RowMenu";
import { zoomBanner, zoomName, zoomOpen, zoomTarget, zoomTile, type ZoomMode, type ZoomModel } from "./zoom";

const STEP: Readonly<Record<string, number>> = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, Home: -1e9, End: 1e9 };
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function zoomFocus(root: HTMLElement | null, sel: string): boolean {
  const b = root?.querySelector<HTMLElement>(sel);
  if (!b) return false;
  b.focus();
  b.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  return document.activeElement === b;
}

export const tileSel = (id: string) => `.gzn[data-group="${CSS.escape(id)}"]`;
export const xnodeSel = (id: string) => `.xnode[data-id="${CSS.escape(id)}"]`;

export function ZoomBar({
  m,
  top,
  held,
  mode,
  open,
  lead,
  onSet,
  onExpand,
  onCritical,
}: {
  m: ZoomModel;
  top: GraphNode | null;
  held: number;
  mode: ZoomMode;
  open: string | null;
  lead: GraphNode | null;
  onSet: (mode: "grouped" | "all") => void;
  onExpand: (id: string) => void;
  onCritical: () => void;
}) {
  const target = zoomTarget(m, mode, open, top);
  const said = !target ? "Expand" : mode === "expanded" ? `Expanded: ${zoomName(target)}` : `Expand ${zoomName(target)}`;
  return (
    <span className="gzbar">
      {mode !== "all" ? (
        <span className="gzmeta">{`${plural(m.open, "issue", "issues")} · ${plural(m.edges, "edge", "edges")} · ${plural(m.active, "active initiative", "active initiatives")}`}</span>
      ) : null}
      <span className="ni-seg" role="group" aria-label="Graph zoom level">
        <button type="button" className="ni-seg-btn" aria-pressed={mode === "grouped"} onClick={() => onSet("grouped")}>
          Grouped<span className="gzn-n num">{m.groups.length}</span>
        </button>
        <button type="button" className="ni-seg-btn gzx" aria-pressed={mode === "expanded"} disabled={!target} title={target ? said : undefined} onClick={() => target && onExpand(target.id)}>
          {said}
        </button>
        <button type="button" className="ni-seg-btn" aria-pressed={mode === "all"} onClick={() => onSet("all")}>
          All issues<span className="gzn-n num">{m.nodes}</span>
        </button>
      </span>
      {top ? (
        <button type="button" className="ni-btn gzcp" aria-pressed={!!lead && refKey(lead.id) === refKey(top.id)} onClick={onCritical}>
          {`Critical path: ${shortRef(top.id)} (${held} held)`}
        </button>
      ) : null}
    </span>
  );
}

export function GraphZoom({
  m,
  ctx,
  top,
  mode,
  open,
  trace,
  hits,
  keysOn,
  menuOn,
  inspected,
  onInspect,
  onTile,
  onCollapse,
  onCard,
}: {
  m: ZoomModel;
  ctx: Ctx;
  top: GraphNode | null;
  mode: ZoomMode;
  open: string | null;
  trace: string | null;
  hits: ReadonlySet<string> | null;
  keysOn: boolean;
  menuOn: RowMenuHandlers;
  inspected: (id: string) => boolean;
  onInspect: (id: string, el: HTMLElement) => void;
  onTile: (id: string) => void;
  onCollapse: () => void;
  onCard: ((id: string) => void) | null;
}) {
  const raw = useId();
  const head = `gz${raw.replace(/[^a-zA-Z0-9_-]/g, "")}-h`;
  const banner = zoomBanner(m, top, ctx);
  const g = mode === "expanded" ? m.groups.find((x) => x.id === open) : undefined;
  const x = g ? zoomOpen(m, g, top, trace, ctx) : null;
  const compact = mode === "expanded";

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    menuOn.onKeyDown(e);
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || !(e.target instanceof Element)) return;
    const b = e.target.closest<HTMLElement>(".gzn, .xnode");
    if (!b) return;
    const step = STEP[e.key] ?? (keysOn ? { j: 1, k: -1 }[e.key] : undefined);
    if (step === undefined) return;
    const all = [...e.currentTarget.querySelectorAll<HTMLElement>(b.classList.contains("xnode") ? ".xnode" : ".gzn")];
    const i = all.indexOf(b);
    const to = all[Math.max(0, Math.min(all.length - 1, i + step))];
    if (!to) return;
    e.preventDefault();
    to.focus();
    to.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  };

  return (
    <div
      className="gz"
      data-gz={mode}
      onKeyDown={onKey}
      onContextMenu={menuOn.onContextMenu}
      onPointerDown={menuOn.onPointerDown}
      onPointerMove={menuOn.onPointerMove}
      onPointerUp={menuOn.onPointerUp}
      onPointerCancel={menuOn.onPointerCancel}
      onClickCapture={menuOn.onClickCapture}
      onTouchEnd={menuOn.onTouchEnd}
    >
      {banner ? (
        <p className="gzbn">
          <span className="gzbt" title={`Critical holding edge: ${banner.text}`}>
            <b>Critical holding edge: </b>
            {banner.text}
          </span>
          {banner.card && onCard ? (
            <button type="button" className="ni-btn" data-quiet="" onClick={() => banner.card && onCard(banner.card)}>
              Go to card
            </button>
          ) : null}
        </p>
      ) : null}
      <div className={`gzsum${compact ? " compact" : ""}`} role="group" aria-label="Initiatives in the graph">
        {m.groups.map((grp) => {
          const t = zoomTile(m, grp, ctx);
          const on = mode === "expanded" && open === grp.id;
          const out = !!hits && !grp.nodes.some((n) => hits.has(n.id));
          const said = `${on ? "Collapse" : "Expand"} ${t.said}${out ? ". outside the filter" : ""}`;
          const cls = ["gzn", t.adhoc ? "adhoc" : "", on ? "on" : "", out ? "out" : ""].filter(Boolean).join(" ");
          return (
            <button key={grp.id} type="button" className={cls} data-group={grp.id} aria-expanded={on} aria-label={said} title={compact ? said : undefined} onClick={() => onTile(grp.id)}>
              <span className="gz1">
                <span className="iname">{t.name}</span>
                {compact ? null : <ProjectStatus x={t} />}
              </span>
              {compact ? (
                <span className="gz3 num">
                  <ProjectStatus x={t} /> · <b>{t.facts[0]}</b>
                </span>
              ) : (
                <>
                  <span className="gz2">{[t.meta, plural(t.count, "graph node", "graph nodes")].filter(Boolean).join(" · ")}</span>
                  <span className="gz3 num">
                    <b>{t.facts[0]}</b> · <span title={t.spoken[1]}>{t.facts[1]}</span>
                    {` · ${t.facts.slice(2).join(" · ")}`}
                  </span>
                  {t.why ? <span className="gz-why">{t.why}</span> : null}
                  {t.note ? <span className={`gz4${t.tone ? ` ${t.tone}` : ""}`}>{t.note}</span> : null}
                </>
              )}
            </button>
          );
        })}
      </div>
      {x && g ? (
        <section className="gzexp" aria-labelledby={head}>
          <div className="gzeh">
            <h3 id={head}>{x.head}</h3>
            <span className="gzeh-note" title={x.note || undefined}>
              {x.note}
            </span>
            {x.off ? <span className="gzoff">{x.off}</span> : null}
            <button type="button" className="ni-btn" data-quiet="" onClick={onCollapse}>
              Collapse group
            </button>
          </div>
          <div className="gzcols">
            {x.cols.map(([h, list], i) => (
              <section key={i} className="gzcol" aria-labelledby={`${head}-${i}`}>
                <h4 id={`${head}-${i}`}>{h}</h4>
                {list.length ? (
                  <div className="gzl">
                    {list.map((n) => {
                      const out = !!hits && !hits.has(n.id);
                      const cls = ["xnode", n.hot ? "hot" : "", n.down ? "down" : "", n.cross ? "cross" : "", n.dim ? "dim" : "", out ? "out" : ""].filter(Boolean).join(" ");
                      return (
                        <button
                          key={n.id}
                          type="button"
                          className={cls}
                          data-id={n.id}
                          data-issue={n.id}
                          data-inspected={inspected(n.id) ? "true" : undefined}
                          aria-label={`${n.said}${out ? ", outside the filter" : ""}`}
                          onClick={(e) => onInspect(n.id, e.currentTarget)}
                        >
                          <span className="xk">
                            {n.label}
                            {n.tag ? <span className="xtag">{` · ${n.tag}`}</span> : null}
                          </span>
                          <span className="xt">{n.title}</span>
                          <span className="xm">{n.meta}</span>
                        </button>
                      );
                    })}
                  </div>
                ) : (
                  <p className="gze">None</p>
                )}
              </section>
            ))}
          </div>
        </section>
      ) : null}
    </div>
  );
}
