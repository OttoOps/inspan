import type { ReactNode } from "react";
import { useFilterController } from "../filter/FilterProvider";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { Icon, type IconName } from "../layout/icons";
import { useRevealPane } from "../layout/nav";
import { Glyph, type MarkState } from "./Mark";
import { useInspector } from "./inspect";
import { LEFT_QUEUE, offlineStamp, slotCellCount, type AwayMark, type CalmKind, type CalmSummary, type NextAction, type QueuePreview } from "./calm";
import "./calm.css";

export function SlotCells({ used, cap, label }: { used: number; cap: number; label?: string }) {
  const { total, filled } = slotCellCount(used, cap);
  if (total <= 0) return null;
  return (
    <span className="cm-slots" aria-label={label ?? `${used} of ${cap} execution slots in use`}>
      <span className="cm-cells" aria-hidden="true">
        {Array.from({ length: total }, (_, i) => (
          <span key={i} className="cm-cell" data-on={i < filled ? "" : undefined} />
        ))}
      </span>
      <span className="cm-slot-n num">{used === 0 ? `${cap} slots ready` : `${used}/${cap} slots`}</span>
    </span>
  );
}

export function AwayPulse({ events, empty = false }: { events: readonly AwayMark[]; empty?: boolean }) {
  const W = 82;
  const H = 18;
  const MID = 14;
  return (
    <svg className="cm-pulse" viewBox={`0 0 ${W} ${H}`} aria-hidden="true" focusable="false" data-empty={empty ? "" : undefined}>
      <line className="cm-pulse-rail" x1="2" y1={MID} x2={W - 2} y2={MID} />
      {events.map((e, i) => {
        const x = Math.round((4 + e.frac * (W - 8)) * 10) / 10;
        const y = e.kind === "merge" ? 4.5 : 8;
        return (
          <g key={i} className="cm-pulse-ev" data-kind={e.kind}>
            <line x1={x} y1={MID} x2={x} y2={y + 2} />
            {e.kind === "merge" ? (
              <rect x={x - 2.1} y={y - 2.1} width="4.2" height="4.2" rx="1" />
            ) : (
              <circle cx={x} cy={y} r="2" />
            )}
          </g>
        );
      })}
    </svg>
  );
}

export function EmptyLoomAxis() {
  const W = 360;
  const H = 30;
  const MID = 11;
  const ticks = [
    { x: 2, label: ">1h", anchor: "start" as const },
    { x: 52, label: "60m", anchor: "start" as const },
    { x: 129, label: "45m", anchor: "middle" as const },
    { x: 206, label: "30m", anchor: "middle" as const },
    { x: 283, label: "15m", anchor: "middle" as const },
    { x: W - 2, label: "Now", anchor: "end" as const },
  ];
  return (
    <svg className="cm-axis" viewBox={`0 0 ${W} ${H}`} aria-hidden="true" focusable="false">
      <line className="cm-axis-rail" x1="2" y1={MID} x2={W - 2} y2={MID} />
      <line className="cm-axis-break" x1="38" y1="5" x2="38" y2="17" />
      <circle className="cm-axis-now" cx={W - 4} cy={MID} r="2.2" />
      {ticks.map((t) => (
        <text key={t.label} className="cm-axis-tick" x={t.x} y="27" textAnchor={t.anchor}>
          {t.label}
        </text>
      ))}
    </svg>
  );
}

function CalmMark({ kind, icon }: { kind: CalmKind; icon?: IconName }) {
  if (kind === "filtered") {
    return (
      <span className="cm-ico" data-tone="filtered" aria-hidden="true">
        <Icon name="filter" small />
      </span>
    );
  }
  if (kind === "offline") {
    return (
      <span className="cm-ico" data-tone="offline" aria-hidden="true">
        <Glyph state="pause" />
      </span>
    );
  }
  if (kind === "loading") {
    return (
      <span className="cm-ico" data-tone="loading" aria-hidden="true">
        <Glyph state="wait" />
      </span>
    );
  }
  if (kind === "clear") {
    return (
      <span className="cm-ico" data-tone="clear" aria-hidden="true">
        <Icon name="clear" small />
      </span>
    );
  }
  return (
    <span className="cm-ico" data-tone="empty" aria-hidden="true">
      {icon ? <Icon name={icon} small /> : <Glyph state="idle" />}
    </span>
  );
}

export interface CalmAction {
  label: string;
  count?: number;
  primary?: boolean;
  ariaLabel?: string;
  busy?: boolean;
  dataSetting?: string;
  onClick: (el: HTMLButtonElement) => void;
}

export interface CalmPlateProps {
  kind: CalmKind;
  size?: "inline" | "compact";
  icon?: IconName;
  title: string;
  detail?: ReactNode;
  meta?: ReactNode;
  visual?: ReactNode;
  action?: CalmAction | null;
  secondary?: ReactNode;
  className?: string;
  fitRow?: boolean;
  role?: "status";
  tabIndex?: number;
  titleData?: Record<string, string | undefined>;
}

export function CalmPlate({
  kind,
  size = "compact",
  icon,
  title,
  detail,
  meta,
  visual,
  action,
  secondary,
  className,
  fitRow,
  role,
  tabIndex,
  titleData,
}: CalmPlateProps) {
  return (
    <div
      className={`cm-plate${className ? ` ${className}` : ""}`}
      data-kind={kind}
      data-size={size}
      data-fit-row={fitRow ? "" : undefined}
      role={role}
      tabIndex={tabIndex}
    >
      {visual ? <div className="cm-visual">{visual}</div> : null}
      <div className="cm-main">
        <div className="cm-head">
          <CalmMark kind={kind} icon={icon} />
          <p className="cm-title pane-note" {...titleData}>
            {title}
          </p>
          {meta ? <span className="cm-meta">{meta}</span> : null}
        </div>
        {detail ? <p className="cm-detail">{detail}</p> : null}
      </div>
      {action || secondary ? (
        <div className="cm-acts">
          {action ? (
            <button
              type="button"
              className={`cm-btn${action.primary ? " is-go" : ""}`}
              aria-label={action.ariaLabel}
              aria-busy={action.busy || undefined}
              data-setting={action.dataSetting}
              onClick={(e) => action.onClick(e.currentTarget)}
            >
              <span>{action.label}</span>
              {action.count !== undefined ? <span className="cm-btn-n num">{action.count}</span> : null}
            </button>
          ) : null}
          {secondary}
        </div>
      ) : null}
    </div>
  );
}

export function useClearFilterAction(): CalmAction | null {
  const ctl = useFilterController();
  if (!ctl) return null;
  return {
    label: "Clear filter",
    onClick: () => ctl.pick(""),
  };
}

export interface NeedsCalmProps {
  mode: "offline" | "filtered" | "clear" | "virgin";
  summary: CalmSummary;
  hiddenCount: number;
  filterOn: boolean;
  offline: boolean;
  lastLiveAt: number | null;
  phone: boolean;
  trail: ReactNode;
  freeMark: Record<string, string>;
}

function ActionButton({ action, primary, onRun }: { action: NextAction; primary?: boolean; onRun: (el: HTMLButtonElement) => void }) {
  return (
    <button
      type="button"
      className={`cm-btn cm-next-btn${primary ? " is-go" : ""}`}
      onClick={(e) => onRun(e.currentTarget)}
    >
      {action.kind === "launch" ? <Icon name="launch" small /> : null}
      <span>{action.label}</span>
      {action.kind !== "launch" ? <Icon name="chevron" small /> : null}
    </button>
  );
}

function StatusChip({ state, text, tone, onClick }: { state: MarkState; text: string; tone?: string; onClick?: () => void }) {
  const inner = (
    <>
      <Glyph state={state} />
      <span className="num">{text}</span>
    </>
  );
  if (onClick) {
    return (
      <button type="button" className="cm-chip is-link" data-tone={tone ?? state} onClick={onClick}>
        {inner}
      </button>
    );
  }
  return (
    <span className="cm-chip" data-tone={tone ?? state}>
      {inner}
    </span>
  );
}

function QueueNextBand({ queue, multi, onOpen }: { queue: QueuePreview; multi: boolean; onOpen: () => void }) {
  const { inspect } = useInspector();
  const items = multi ? [queue.next, ...queue.following] : [queue.next];
  const own = !multi || queue.split;
  const shared = own ? null : queue.sharedStatus;
  return (
    <div className="cm-queue" data-split={own ? "" : undefined}>
      <button type="button" className="cm-queue-lead" title="Open Queue" onClick={onOpen}>
        Next in queue <Icon name="chevron" small />
      </button>
      {shared ? (
        <span className="cm-queue-why" data-tone={shared.tone} title={shared.detail}>
          {shared.text}
        </span>
      ) : null}
      {items.map((item, i) => (
        <button
          key={item.id}
          type="button"
          className={i ? "cm-queue-row cm-queue-more" : "cm-queue-row"}
          title={item.status.detail}
          aria-label={[`Inspect ${item.ref}: ${item.title}`, item.gone ? LEFT_QUEUE : item.status.text].filter(Boolean).join(", ")}
          onClick={(e) => inspect({ kind: "issue", key: item.id }, e.currentTarget)}
        >
          <span className="cm-queue-ref num">{item.ref}</span>
          {item.gone && !(own && item.status.text) ? (
            <span className="cm-queue-title cm-queue-left">
              <span>{item.title}</span>
              <span>{LEFT_QUEUE}</span>
            </span>
          ) : (
            <span className="cm-queue-title">{item.title}</span>
          )}
          {own && item.status.text ? (
            <span className="cm-queue-why" data-tone={item.status.tone}>
              {item.status.text}
            </span>
          ) : null}
        </button>
      ))}
    </div>
  );
}

export function NeedsCalm({
  mode,
  summary,
  hiddenCount,
  filterOn,
  offline,
  lastLiveAt,
  phone,
  trail,
  freeMark,
}: NeedsCalmProps) {
  const ctl = useFilterController();
  const reveal = useRevealPane();
  const composer = useOptionalComposer();

  const runAction = (action: NextAction, el: HTMLButtonElement) => {
    if (action.kind === "launch") composer?.show("launch", el);
    else reveal(action.pane);
  };

  if (mode === "offline") {
    const stamp = offlineStamp(lastLiveAt);
    return (
      <div className="cm-needs" data-mode="offline" data-phone={phone ? "" : undefined} data-fit-row="">
        <p className="pane-note nc-none cm-verdict" role="status" tabIndex={-1} {...freeMark}>
          <CalmMark kind="offline" />
          <span className="cm-verdict-text">Offline. Decisions unconfirmed.</span>
          {stamp ? <span className="cm-sub num">{stamp}</span> : null}
        </p>
      </div>
    );
  }

  if (mode === "filtered") {
    const hasHidden = hiddenCount > 0;
    const stamp = offline ? offlineStamp(lastLiveAt) : "";
    return (
      <div className="cm-needs" data-mode="filtered" data-phone={phone ? "" : undefined} data-fit-row="">
        <p className="pane-note nc-none cm-verdict" role="status" tabIndex={-1} {...freeMark}>
          <CalmMark kind="filtered" />
          <span className="cm-verdict-text">No cards match the filter.</span>
          {hasHidden ? (
            <span className="cm-hidden-pill num" data-urgent="">
              {hiddenCount === 1 ? "1 decision hidden" : `${hiddenCount} decisions hidden`}
            </span>
          ) : (
            <span className="cm-sub">0 due globally</span>
          )}
          {stamp ? <span className="cm-sub num">{stamp}</span> : null}
        </p>
        {ctl ? (
          <button type="button" className="cm-btn cm-next-btn" onClick={() => ctl.pick("")}>
            Clear filter
          </button>
        ) : null}
      </div>
    );
  }

  if (mode === "virgin") {
    const { slots, nextAction } = summary;
    return (
      <div className="cm-needs cm-virgin" data-mode="virgin" data-phone={phone ? "" : undefined} data-fit-row="">
        <div className="cm-virgin-copy">
          <p className="all-clear cm-verdict" data-virgin="" role="status" tabIndex={-1} {...freeMark}>
            <CalmMark kind="empty" />
            <span className="all-clear-text">Ready for work</span>
            <span className="cm-sub">No open tickets yet</span>
          </p>
          <p className="cm-virgin-lead">Launch an issue to start a worker. Decisions and blockers land here.</p>
        </div>
        <div className="cm-virgin-right">
          {slots.cap > 0 ? <SlotCells used={slots.used} cap={slots.cap} /> : null}
          {nextAction && (nextAction.kind !== "launch" || composer) ? (
            <ActionButton action={nextAction} primary onRun={(el) => runAction(nextAction, el)} />
          ) : null}
        </div>
      </div>
    );
  }

  const { away, moving, flowReady, nextAction } = summary;
  const hasAway = away.merges > 0 || away.starts > 0 || away.doneToSettle > 0;
  const hasMoving = moving.workers > 0 || moving.ciRunning > 0 || moving.prsReady > 0 || moving.prsFailing > 0 || moving.nextWake !== null;
  const canAct = !!nextAction && (nextAction.kind !== "launch" || !!composer);
  const showQueue = !filterOn && !offline && !!flowReady;

  if (phone) {
    return (
      <div className="cm-needs cm-brief" data-mode="clear" data-phone="" data-fit-row="">
        <div className="cm-brief-head">
          <div className="cm-verdict-wrap">
            <p className="all-clear cm-verdict" role="status" tabIndex={-1} {...freeMark}>
              <Icon name="clear" small />
              <span className="all-clear-text">No decisions due.</span>
            </p>
            {trail}
          </div>
          {filterOn ? <span className="cm-sub">Filter active</span> : null}
        </div>

        {hasAway ? (
          <section className="cm-band" aria-label={`Last ${away.windowMins === 60 ? "hour" : `${away.windowMins} minutes`}`}>
            <div className="cm-band-top">
              <span className="cm-band-k">Last {away.windowMins === 60 ? "hour" : `${away.windowMins}m`}</span>
              {away.events.length > 0 ? <AwayPulse events={away.events} /> : null}
            </div>
            <div className="cm-band-facts">
              {away.merges > 0 ? (
                <StatusChip state="done" text={`${away.merges} merged`} onClick={() => reveal("activity")} />
              ) : null}
              {away.starts > 0 ? (
                <StatusChip state="run" text={`${away.starts} started`} onClick={() => reveal("activity")} />
              ) : null}
              {away.doneToSettle > 0 ? (
                <StatusChip state="pr-green" text={`${away.doneToSettle} to settle`} onClick={() => reveal("finished")} />
              ) : null}
            </div>
            {away.landed.length > 0 ? (
              <p className="cm-refs">
                Merged <span className="num">{away.landed.join(" · ")}{away.merges > away.landed.length ? `\u00a0+${away.merges - away.landed.length}` : ""}</span>
              </p>
            ) : null}
          </section>
        ) : null}

        {hasMoving ? (
          <section className="cm-band" aria-label="Right now">
            <div className="cm-band-top">
              <span className="cm-band-k">Right now</span>
              {moving.nextWake ? (
                <span className="cm-wake num">
                  <Icon name="snooze" small />
                  Next wake {moving.nextWake.label}
                </span>
              ) : null}
            </div>
            <div className="cm-fact-grid">
              {moving.workers > 0 ? (
                <StatusChip state="run" text={`${moving.workers} ${moving.workers === 1 ? "worker" : "workers"} running`} onClick={() => reveal("issues")} />
              ) : null}
              {moving.prsFailing > 0 ? (
                <StatusChip state="fail" text={moving.broken} onClick={() => reveal("prs")} />
              ) : null}
              {moving.prsReady > 0 ? (
                <StatusChip state="pr-green" text={`${moving.prsReady} ${moving.prsReady === 1 ? "PR" : "PRs"} ${moving.prsPassed ? "passed CI" : "ready"}`} onClick={() => reveal("prs")} />
              ) : null}
              {moving.ciRunning > 0 ? (
                <StatusChip state="pr-review" text={`${moving.ciRunning} in CI`} onClick={() => reveal("prs")} />
              ) : null}
            </div>
          </section>
        ) : null}

        {showQueue && flowReady ? (
          <section className="cm-band" aria-label="Next in queue">
            <QueueNextBand queue={flowReady} multi onOpen={() => reveal("flow")} />
          </section>
        ) : null}

        {canAct && nextAction ? (
          <div className="cm-brief-act">
            <span className="cm-band-k">Worth doing now</span>
            <ActionButton action={nextAction} onRun={(el) => runAction(nextAction, el)} />
          </div>
        ) : null}
      </div>
    );
  }

  return (
    <div className="cm-needs cm-rail-wrap" data-mode="clear" data-has-queue={showQueue ? "" : undefined} data-fit-row="">
      <div className="cm-rail-top">
        <div className="cm-verdict-wrap">
          <p className="all-clear cm-verdict" role="status" tabIndex={-1} {...freeMark}>
            <Icon name="clear" small />
            <span className="all-clear-text">No decisions due.</span>
          </p>
          {trail}
        </div>
        {hasAway || hasMoving ? (
          <div className="cm-rail-facts" aria-label="Board summary">
            {away.merges > 0 ? (
              <button
                type="button"
                className="cm-chip is-link"
                data-tone="done"
                title={`${away.merges} pull ${away.merges === 1 ? "request" : "requests"} merged across all tickets in the last ${away.windowMins === 60 ? "hour" : `${away.windowMins} minutes`}`}
                aria-label={`${away.merges} merged${away.starts ? `, ${away.starts} started` : ""} in the last ${away.windowMins === 60 ? "hour" : `${away.windowMins} minutes`}`}
                onClick={() => reveal("activity")}
              >
                {away.events.length > 0 ? <AwayPulse events={away.events} /> : <Glyph state="done" />}
                <span className="num">{away.merges} merged · {away.windowMins === 60 ? "1h" : `${away.windowMins}m`}</span>
              </button>
            ) : null}
            {away.doneToSettle > 0 && nextAction?.kind !== "settle" ? (
              <StatusChip state="pr-green" text={`${away.doneToSettle} to settle`} onClick={() => reveal("finished")} />
            ) : null}
            {moving.workers > 0 ? (
              <StatusChip state="run" text={`${moving.workers} ${moving.workers === 1 ? "worker" : "workers"} running`} onClick={() => reveal("issues")} />
            ) : null}
            {moving.prsFailing > 0 ? (
              <StatusChip state="fail" text={moving.broken} onClick={() => reveal("prs")} />
            ) : null}
            {moving.prsReady > 0 ? (
              <span className="cm-extra">
                <StatusChip state="pr-green" text={`${moving.prsReady} ${moving.prsReady === 1 ? "PR" : "PRs"} ${moving.prsPassed ? "passed CI" : "ready"}`} onClick={() => reveal("prs")} />
              </span>
            ) : moving.ciRunning > 0 ? (
              <span className="cm-extra">
                <StatusChip state="pr-review" text={`${moving.ciRunning} in CI`} onClick={() => reveal("prs")} />
              </span>
            ) : null}
            {moving.nextWake ? (
              <span className="cm-chip" data-tone="pause">
                <Icon name="snooze" small />
                <span className="num">Wakes {moving.nextWake.label}</span>
              </span>
            ) : null}
          </div>
        ) : null}
        {filterOn && ctl ? (
          <button type="button" className="cm-btn cm-next-btn" onClick={() => ctl.pick("")}>
            Clear filter
          </button>
        ) : canAct && nextAction ? (
          <ActionButton action={nextAction} onRun={(el) => runAction(nextAction, el)} />
        ) : null}
      </div>
      {showQueue && flowReady ? (
        <div className="cm-rail-queue">
          <QueueNextBand queue={flowReady} multi={false} onOpen={() => reveal("flow")} />
        </div>
      ) : null}
    </div>
  );
}

export function NeedsSingleAside({ summary, offline }: { summary: CalmSummary; offline: boolean }) {
  const reveal = useRevealPane();
  const { away, moving, triageCount } = summary;
  const flowReady = offline ? null : summary.flowReady;
  const hasAway = away.merges > 0 || away.doneToSettle > 0;
  const hasFooter = hasAway || moving.prsFailing > 0 || triageCount > 0;
  if (!flowReady && !hasFooter) return null;
  return (
    <aside className="cm-aside" aria-label="Elsewhere on the board">
      {flowReady ? (
        <QueueNextBand queue={flowReady} multi onOpen={() => reveal("flow")} />
      ) : (
        <div className="cm-aside-head">
          <span className="cm-aside-k">Rest of the board</span>
        </div>
      )}
      {hasFooter ? (
        <div className="cm-aside-foot">
          <div className="cm-aside-facts">
            {away.merges > 0 ? (
              <button
                type="button"
                className="cm-chip is-link"
                data-tone="done"
                title={`${away.merges} pull ${away.merges === 1 ? "request" : "requests"} merged across all tickets in the last ${away.windowMins === 60 ? "hour" : `${away.windowMins} minutes`}`}
                onClick={() => reveal("activity")}
              >
                {away.events.length > 0 ? <AwayPulse events={away.events} /> : <Glyph state="done" />}
                <span className="num">{away.merges} merged · {away.windowMins === 60 ? "1h" : `${away.windowMins}m`}</span>
              </button>
            ) : null}
            {away.doneToSettle > 0 ? (
              <StatusChip state="pr-green" text={`${away.doneToSettle} to settle`} onClick={() => reveal("finished")} />
            ) : null}
            {moving.prsFailing > 0 ? (
              <StatusChip state="fail" text={moving.broken} onClick={() => reveal("prs")} />
            ) : null}
          </div>
          {triageCount > 0 ? (
            <button type="button" className="cm-btn cm-aside-act" onClick={() => reveal("newIssues")}>
              <span>{triageCount === 1 ? "Triage 1 report" : `Triage ${triageCount} reports`}</span>
              <Icon name="chevron" small />
            </button>
          ) : null}
        </div>
      ) : null}
    </aside>
  );
}
