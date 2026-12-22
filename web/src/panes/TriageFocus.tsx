import type { IssueStep } from "../api/board";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { onForge } from "../forge";
import { Icon } from "../layout/icons";
import { useShortcutsOn } from "../shell/shortcuts";
import { clock, stamp } from "../shell/time";
import { useInspector } from "./inspect";
import { Glyph, Mark } from "./Mark";
import { age, safeUrl } from "./needs";
import { actKey, coversOf, newLabels, refOf, rowWhy, statusOf } from "./newIssues";
import { ThreadLink } from "./NeedsYou";
import { CoverBadge, RouteAct, STALE_SAID, type RouteShape } from "./NewIssues";
import { taskTitle } from "./glanceBrief";
import { titleOf, type Ticket } from "./tickets";
import { RoomMeter, SeverityBars, SimilarGlyph } from "./TriageGlyphs";
import { repoActiveCounts, type AgeShape, type DuplicateCluster, type LaunchRoom, type RelatedTicket, type SeverityInfo } from "./triageJudge";

export interface UndoEntry {
  id: string;
  label: string;
  title: string | null;
}

export interface TriageFocusProps {
  item: NewIssueView;
  index: number;
  total: number;
  now: number;
  busy: readonly string[];
  stale: boolean;
  frozen: RouteShape | null;
  severity: SeverityInfo;
  ageShape: AgeShape;
  cluster: DuplicateCluster | null;
  related: readonly RelatedTicket[];
  tickets: readonly Ticket[];
  room: LaunchRoom | null;
  undo: UndoEntry | null;
  inline?: boolean;
  onAct: (i: NewIssueView, step: IssueStep, said: string) => void;
  onStep: (delta: -1 | 1) => void;
  onSelectId: (id: string) => void;
  onInspect: (i: NewIssueView, from: HTMLElement | null) => void;
  onUndo: (u: UndoEntry) => void;
  onClearUndo: () => void;
}

export function UndoBar({ undo, keyed, onUndo, onClose }: { undo: UndoEntry; keyed: boolean; onUndo: (u: UndoEntry) => void; onClose: () => void }) {
  return (
    <div className="nf-undo" role="status">
      <span className="nf-undo-t">
        Dismissed <b className="num">{undo.label}</b> locally
      </span>
      <span className="nf-undo-acts">
        <button type="button" className="nf-mini nf-mini-go" onClick={() => onUndo(undo)}>
          Undo{keyed ? " (u)" : ""}
        </button>
        <button type="button" className="nf-mini" aria-label="Close undo bar" onClick={onClose}>
          <Icon name="dismiss" small />
        </button>
      </span>
    </div>
  );
}

export function TriageFocus({
  item: i,
  index,
  total,
  now,
  busy,
  stale,
  frozen,
  severity,
  ageShape,
  cluster,
  related,
  tickets,
  room,
  undo,
  inline = false,
  onAct,
  onStep,
  onSelectId,
  onInspect,
  onUndo,
  onClearUndo,
}: TriageFocusProps) {
  const { inspect } = useInspector();
  const keysOn = useShortcutsOn();
  const L = newLabels(i);
  const st = statusOf(i);
  const covers = coversOf(i);
  const why = rowWhy(i);
  const gh = safeUrl(i.url);
  const th = safeUrl(i.threadLink);
  const when = i.dismissed ? i.dismissedAt : i.at;
  const ago = when ? age(when, now) : "";
  const local = i.dismissed ? i.dismissedAtLocal : i.atLocal;
  const launching = busy.includes(actKey(i.id, "launch"));
  const flipping = busy.includes(actKey(i.id, L.flipStep));
  const siblings = cluster ? cluster.members.filter((m) => m.id !== i.id) : [];
  const repoCounts = repoActiveCounts(i.repo, tickets);
  const showWhy = Boolean(why && (i.disposition !== "triage" || i.reason !== "open" || covers.length > 0));
  const pct = total > 0 ? Math.round(((index + 1) / total) * 100) : 0;
  const focusRoute = L.route ? { ...L.route, said: `Focused: ${L.route.said}` } : null;

  return (
    <aside
      className={`nf-deck${inline ? " nf-inline" : ""}`}
      aria-label={`Focused report: ${i.label}`}
      data-tier={severity.tier}
      data-stale={stale ? "" : undefined}
      onClick={(e) => e.stopPropagation()}
    >
      {!inline ? (
        <div className="nf-top">
          <svg className="nf-prog" viewBox="0 0 100 2" preserveAspectRatio="none" aria-hidden="true">
            <rect x="0" y="0" width="100" height="2" className="nf-prog-track" />
            <rect x="0" y="0" width={pct} height="2" className="nf-prog-fill" />
          </svg>
          <span className="nf-pos num">
            <b>{index + 1}</b> / {total}
          </span>
          <span className="nf-nav">
            <button
              type="button"
              className="nf-icon"
              aria-label="Previous report"
              title={keysOn ? "Previous report (k)" : "Previous report"}
              disabled={index <= 0}
              onClick={() => onStep(-1)}
            >
              <Icon name="collapse" small />
            </button>
            <button
              type="button"
              className="nf-icon"
              aria-label="Next report"
              title={keysOn ? "Next report (j)" : "Next report"}
              disabled={index >= total - 1}
              onClick={() => onStep(1)}
            >
              <Icon name="expand" small />
            </button>
            <button
              type="button"
              className="nf-detail-btn"
              aria-label={`Open full details for ${i.label}`}
              title={keysOn ? "Full details (Enter)" : "Full details"}
              onClick={(e) => onInspect(i, e.currentTarget)}
            >
              Details
              <Icon name="open" small />
            </button>
          </span>
        </div>
      ) : null}

      <div key={i.id} className="nf-body">
        {!inline ? (
          <>
            <div className="nf-meta">
              <SeverityBars info={severity} />
              <span className="nf-ref" title={refOf(i)}>
                {gh ? (
                  <a href={gh} target="_blank" rel="noopener noreferrer" aria-label={`Open ${refOf(i)} ${onForge(gh)}`}>
                    {refOf(i)}
                  </a>
                ) : (
                  refOf(i)
                )}
              </span>
              {st.word !== "open" || covers.length > 0 ? <Mark state={st.mark} word={st.word} pill /> : null}
              <span className="nf-age num" data-band={ageShape.band} title={stamp(when) ?? local ?? undefined}>
                {i.dismissed ? `Dismissed ${ago || clock(local)}` : ago ? `Filed ${ago === "now" ? "just now" : `${ago} ago`}` : clock(local)}
              </span>
            </div>
            <h3 className="nf-title">{i.title || i.label}</h3>
          </>
        ) : null}

        <div className="nf-signals">
          <span className="nf-sig" data-tier={severity.tier} data-kind={severity.kind}>
            {severity.reason}
          </span>
          {ageShape.band === "aging" || ageShape.band === "stale" ? (
            <span className="nf-sig nf-sig-age">{ageShape.word}</span>
          ) : null}
          {th ? (
            <ThreadLink href={th} label={`Open the filing thread for ${i.label}`} className="nf-thread">
              <Icon name="discuss" small />
              <span>{i.threadTitle || "Filing thread"}</span>
            </ThreadLink>
          ) : i.threadTitle ? (
            <span className="nf-thread">
              <Icon name="discuss" small />
              <span>{i.threadTitle}</span>
            </span>
          ) : null}
        </div>

        {i.note ? <p className="nf-note">{i.note}</p> : null}
        {showWhy ? <p className="nf-why">{why}</p> : null}

        {siblings.length ? (
          <section className="nf-box nf-sim" aria-label="Similar reports">
            <div className="nf-box-h">
              <SimilarGlyph />
              <span>
                {siblings.length === 1 ? "1 similar report in " : `${siblings.length} similar reports in `}
                {cluster?.repo ? cluster.repo.split("/").pop() : "list"}
              </span>
            </div>
            <p className="nf-box-sub">Similar title wording. Check before launching both.</p>
            <ul className="nf-sim-list">
              {siblings.map((sib) => {
                const sibAge = sib.at ? age(sib.at, now) : "";
                const sibL = newLabels(sib);
                const sibBusy = busy.includes(actKey(sib.id, sibL.flipStep));
                return (
                  <li key={sib.id} className="nf-sim-row">
                    <button type="button" className="nf-sim-go" onClick={() => onSelectId(sib.id)}>
                      <span className="nf-sim-l num">{sib.label}</span>
                      <span className="nf-sim-t">{taskTitle(sib.title ?? sib.label)}</span>
                      {sibAge ? <span className="nf-sim-a num">{sibAge}</span> : null}
                    </button>
                    {!i.dismissed ? (
                      <button
                        type="button"
                        className="nf-mini"
                        aria-label={`Dismiss similar report ${sib.label}`}
                        aria-disabled={sibBusy || undefined}
                        onClick={() => {
                          if (!sibBusy) onAct(sib, sibL.flipStep, sibL.flipSaid);
                        }}
                      >
                        Dismiss
                      </button>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          </section>
        ) : null}

        {covers.length ? (
          <section className="nf-box nf-cov" aria-label="Existing coverage">
            <div className="nf-box-h">Already covered on the board</div>
            <div className="nf-cov-list">
              {covers.map((c) => (
                <CoverBadge key={`${c.kind}:${c.thread}`} c={c} label={i.label} />
              ))}
            </div>
          </section>
        ) : related.length ? (
          <section className="nf-box nf-rel" aria-label="Related active work">
            <div className="nf-box-h">
              Active in {i.repo.split("/").pop()} <span className="nf-hedged">(may overlap)</span>
            </div>
            <ul className="nf-rel-list">
              {related.slice(0, 3).map((r) => {
                const label = r.ticket.label;
                const title = titleOf(r.ticket) || label;
                const thread = r.ticket.thread;
                const inner = (
                  <>
                    <span className={`nf-rel-g ${r.running ? "s-run" : "s-idle"}`}>
                      <Glyph state={r.running ? "run" : "idle"} />
                    </span>
                    <span className="nf-rel-l num">{label}</span>
                    <span className="nf-rel-t">{title}</span>
                    <span className="nf-rel-w">{r.shared.slice(0, 2).join(", ")}</span>
                  </>
                );
                return (
                  <li key={thread ?? label}>
                    {thread ? (
                      <button
                        type="button"
                        className="nf-rel-btn"
                        aria-label={`Inspect related ${r.running ? "running" : "open"} ticket ${label}: ${title}`}
                        onClick={(e) => inspect({ kind: "ticket", key: thread, worker: null }, e.currentTarget)}
                      >
                        {inner}
                      </button>
                    ) : (
                      <span className="nf-rel-btn">{inner}</span>
                    )}
                  </li>
                );
              })}
            </ul>
          </section>
        ) : repoCounts.open > 0 ? (
          <p className="nf-quiet-ctx">
            {repoCounts.running
              ? `${repoCounts.running} running, ${repoCounts.open} open in ${i.repo.split("/").pop()} · none match this title`
              : `${repoCounts.open} open in ${i.repo.split("/").pop()} · none match this title`}
          </p>
        ) : null}
      </div>

      <div className="nf-foot">
        {room && !i.dismissed && L.primary === "launch" ? (
          <div className="nf-room-bar">
            <RoomMeter room={room} />
          </div>
        ) : null}
        <div className="nf-acts">
          {L.primary === "route" && focusRoute ? (
            <RouteAct i={i} route={focusRoute} className="nf-btn nf-btn-go" stale={stale} frozen={frozen} />
          ) : L.primary === "review" ? (
            <button
              type="button"
              className="nf-btn nf-btn-go"
              aria-label={stale ? `Review status of focused report ${i.label}. ${STALE_SAID}` : `Review status of focused report ${i.label}`}
              aria-disabled={stale || undefined}
              title={stale ? STALE_SAID : why ?? undefined}
              onClick={(e) => {
                if (!stale) onInspect(i, e.currentTarget);
              }}
            >
              {L.review}
            </button>
          ) : L.primary === "launch" ? (
            <button
              type="button"
              className="nf-btn nf-btn-go"
              data-cap-full={room?.ticketFree === 0 ? "" : undefined}
              aria-label={stale ? `Launch focused report ${i.label}. ${STALE_SAID}` : `Launch focused report ${i.label}`}
              aria-disabled={launching || stale || undefined}
              title={stale ? STALE_SAID : room?.detail ?? undefined}
              onClick={() => {
                if (!launching && !stale) onAct(i, "launch", L.launchSaid);
              }}
            >
              <span>{launching ? "Launching..." : L.launch}</span>
              {keysOn && !inline ? <kbd className="nf-kbd">s</kbd> : null}
            </button>
          ) : null}
          <button
            type="button"
            className="nf-btn nf-btn-quiet"
            aria-label={`${L.flip} focused report ${i.label}`}
            aria-disabled={flipping || undefined}
            onClick={() => {
              if (!flipping) onAct(i, L.flipStep, L.flipSaid);
            }}
          >
            <span>{L.flip}</span>
            {keysOn && !inline ? <kbd className="nf-kbd">e</kbd> : null}
          </button>
          {total > 1 ? (
            <button
              type="button"
              className="nf-btn nf-btn-ghost"
              aria-label={`Leave ${i.label} and move to next report`}
              disabled={index >= total - 1}
              onClick={() => onStep(1)}
            >
              <span>Next</span>
              {keysOn && !inline ? <kbd className="nf-kbd">j</kbd> : null}
            </button>
          ) : null}
          {inline ? (
            <button
              type="button"
              className="nf-btn nf-btn-ghost"
              aria-label={`Open full details for ${i.label}`}
              onClick={(e) => onInspect(i, e.currentTarget)}
            >
              Details
            </button>
          ) : null}
        </div>
        {undo ? <UndoBar undo={undo} keyed={keysOn && !inline} onUndo={onUndo} onClose={onClearUndo} /> : null}
      </div>
    </aside>
  );
}
