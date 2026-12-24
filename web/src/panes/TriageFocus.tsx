import { Fragment } from "react";
import type { IssueStep } from "../api/board";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { StaleReason } from "../api/generated/StaleReason";
import { onForge } from "../forge";
import { Icon } from "../layout/icons";
import { TaskTitle } from "../layout/TaskTitle";
import { useShortcutsOn } from "../shell/shortcuts";
import { clock, stamp } from "../shell/time";
import { useInspector } from "./inspect";
import { Glyph, Mark } from "./Mark";
import { age, plain, safeUrl } from "./needs";
import { actKey, coversOf, newLabels, refOf, rowWhy, statusOf, type NewLabels } from "./newIssues";
import { ThreadLink } from "./NeedsYou";
import { CoverBadge, RouteAct, STALE_SAID, type RouteShape } from "./NewIssues";
import type { ReportKind } from "./sense";
import { titleOf, type Ticket } from "./tickets";
import { ReportGlyph, SimilarGlyph, SlotCells } from "./TriageGlyphs";
import {
  overlapWord,
  reasonTooltip,
  repoPulseOf,
  severityOf,
  type AgeShape,
  type DuplicateCluster,
  type LaunchRoom,
  type RelatedTicket,
  type SeverityInfo,
} from "./triageJudge";

export interface UndoEntry {
  id: string;
  label: string;
  title: string | null;
}

export interface TriageFocusProps {
  item: NewIssueView;
  labels: NewLabels;
  index: number;
  total: number;
  rows: readonly NewIssueView[];
  by?: string;
  kinds?: Readonly<Record<string, ReportKind>>;
  senseBy?: string | null;
  now: number;
  busy: readonly string[];
  stale: boolean;
  frozen: RouteShape | null;
  severity: SeverityInfo;
  ageShape: AgeShape;
  cluster: DuplicateCluster | null;
  related: readonly RelatedTicket[];
  tickets: readonly Ticket[];
  cards: readonly PlacedCard[];
  room: LaunchRoom | null;
  undo: UndoEntry | null;
  gone?: ReadonlyMap<string, string>;
  left?: string | null;
  inline?: boolean;
  onAct: (i: NewIssueView, step: IssueStep, said: string) => void;
  onStep: (delta: -1 | 1) => void;
  onSelectId: (id: string) => void;
  onCollapse?: () => void;
  onInspect: (i: NewIssueView, from: HTMLElement | null) => void;
  onUndo: (u: UndoEntry) => void;
  onClearUndo: () => void;
}

function escapeRe(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function Highlighted({ text, terms, cls }: { text: string; terms: readonly string[]; cls: string }) {
  const clean = terms.map((t) => t.trim()).filter((t) => t.length >= 2);
  if (!clean.length) return <>{text}</>;
  const re = new RegExp(`(?<![A-Za-z0-9])(${clean.map(escapeRe).join("|")})(?![A-Za-z0-9])`, "gi");
  const parts = text.split(re);
  if (parts.length <= 1) return <>{text}</>;
  return (
    <>
      {parts.map((part, idx) =>
        idx % 2 === 1 ? (
          <mark key={idx} className={cls}>
            {part}
          </mark>
        ) : (
          <Fragment key={idx}>{part}</Fragment>
        ),
      )}
    </>
  );
}

const STALE_WORD: Readonly<Record<StaleReason, string>> = {
  failed: "The last GitHub check failed",
  notFound: "GitHub no longer finds this issue",
  identity: "GitHub now shows a different issue here",
};

function githubCheckLine(i: NewIssueView, now: number): { tone: "ok" | "warn" | "muted"; text: string } {
  const g = i.github;
  if (g?.stale) {
    return { tone: "warn", text: STALE_WORD[g.stale.reason] };
  }
  if (g?.state === "open") {
    const checked = g.checkedAt ? age(g.checkedAt, now) : "";
    return { tone: "ok", text: checked ? `Verified open · ${checked === "now" ? "just now" : `${checked} ago`}` : "Verified open on GitHub" };
  }
  if (g?.state === "closed") {
    return { tone: "muted", text: "Closed on GitHub" };
  }
  return { tone: "muted", text: "Not yet checked on GitHub" };
}

export function UndoBar({ undo, keyed, onUndo, onClose }: { undo: UndoEntry; keyed: boolean; onUndo: (u: UndoEntry) => void; onClose: () => void }) {
  return (
    <div className="nf-undo" role="group" aria-label="Undo dismissal">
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
  labels: L,
  index,
  total,
  rows,
  by,
  kinds,
  senseBy,
  now,
  busy,
  stale: changed,
  frozen,
  severity,
  ageShape,
  cluster,
  related,
  tickets,
  cards,
  room,
  undo,
  gone,
  left = null,
  inline = false,
  onAct,
  onStep,
  onSelectId,
  onCollapse,
  onInspect,
  onUndo,
  onClearUndo,
}: TriageFocusProps) {
  const { inspect } = useInspector();
  const stale = changed || left !== null;
  const atEnd = index >= (left === null ? total - 1 : total);
  const keysOn = useShortcutsOn();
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
  const here = new Set(rows.map((r) => r.id));
  const coverThreads = new Set(covers.flatMap((c) => [c.ticketThread, c.thread]));
  const overlaps = related.filter((r) => !r.ticket.thread || !coverThreads.has(r.ticket.thread));
  const relatedThreads = new Set(overlaps.map((r) => r.ticket.thread).filter((t): t is string => Boolean(t)));
  const pulse = repoPulseOf(i.repo, tickets, cards, rows, i.id, relatedThreads);
  const showWhy = Boolean(why && (i.disposition !== "triage" || i.reason !== "open" || covers.length > 0));
  const focusRoute = L.route ? { ...L.route, said: `Focused: ${L.route.said}` } : null;
  const ghCheck = githubCheckLine(i, now);
  const repoShort = i.repo ? i.repo.split("/").pop() ?? i.repo : "repo";
  const allSharedTerms = [...new Set(overlaps.flatMap((r) => (r.sharedWords.length ? r.sharedWords : r.shared).map((w) => w.toLowerCase())))].slice(0, 3);
  const sharedQuote = allSharedTerms.map((w) => `"${w}"`).join(", ");
  const otherNotSiblings = by === "repo" ? [] : pulse.otherReports.filter((r) => !siblings.some((s) => s.id === r.id));
  const tip = reasonTooltip(severity, senseBy);

  const openTicketSummary = [
    pulse.attentionBlocked ? `${pulse.attentionBlocked} blocked` : null,
    pulse.attentionNeedsYou ? `${pulse.attentionNeedsYou} needs you` : null,
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <div className={`nf-stack${inline ? " nf-stack-inline" : ""}`}>
      <aside
        className={`nf-deck${inline ? " nf-inline" : ""}`}
        aria-label={`Focused report: ${i.label}`}
        data-tier={severity.tier}
        data-stale={stale ? "" : undefined}
        onClick={(e) => e.stopPropagation()}
      >
        {!inline ? (
          <div className="nf-top">
            <span className="nf-pos num">
              <b>{left === null ? index + 1 : "-"}</b> / {total}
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
                disabled={atEnd}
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
                <ReportGlyph info={severity} decorative />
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
              <h3 className="nf-title">
                <Highlighted text={i.title || i.label} terms={severity.tier >= 2 && severity.matchedText ? [severity.matchedText] : []} cls="nf-hit" />
              </h3>
            </>
          ) : null}

          <p className="nf-reason" data-tier={left ? 0 : severity.tier} title={left ? undefined : tip}>
            {left ? `No longer in this list: ${left}` : severity.plainReason}
          </p>

          <div className="nf-prov">
            <span className="nf-gh" data-tone={ghCheck.tone}>
              {ghCheck.text}
            </span>
            {inline ? null : th ? (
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
            {!inline && (ageShape.band === "aging" || ageShape.band === "stale") ? <span className="nf-age-tag">{ageShape.word}</span> : null}
          </div>

          {i.note ? <p className="nf-note">{plain(i.note)}</p> : null}
          {showWhy ? <p className="nf-why">{why}</p> : null}

          {siblings.length ? (
            <section className="nf-box nf-sim" aria-label="Similar reports">
              <div className="nf-box-h">
                <span className="nf-box-title">
                  <SimilarGlyph />
                  <span>
                    {siblings.length === 1 ? "Possible duplicate" : `${siblings.length} similar reports`}
                    {cluster?.repo ? ` in ${cluster.repo.split("/").pop()}` : " across repositories"}
                  </span>
                </span>
                <span className="nf-hedged">similar wording · guess</span>
              </div>
              <ul className="nf-sim-list">
                {siblings.map((sib) => {
                  const sibAge = sib.at ? age(sib.at, now) : "";
                  const sibL = newLabels(sib);
                  const sibBusy = busy.includes(actKey(sib.id, sibL.flipStep));
                  return (
                    <li key={sib.id} className="nf-sim-row">
                      <button type="button" className="nf-sim-go" disabled={!here.has(sib.id)} onClick={() => onSelectId(sib.id)}>
                        <span className="nf-sim-l num">{sib.label}</span>
                        <span className="nf-sim-t">
                          {sib.title ? <TaskTitle text={sib.title} shared={cluster?.sharedPrefix ? `${cluster.sharedPrefix} ` : undefined} /> : sib.label}
                        </span>
                        {sibAge ? <span className="nf-sim-a num">{sibAge}</span> : null}
                      </button>
                      {!here.has(sib.id) ? (
                        <span className="nf-mini nf-mini-gone">{gone?.get(sib.id) ?? "gone"}</span>
                      ) : !i.dismissed ? (
                        <button
                          type="button"
                          className="nf-mini"
                          aria-label={`Dismiss similar report ${sib.label}`}
                          aria-disabled={sibBusy || left !== null || undefined}
                          onClick={() => {
                            if (!sibBusy && left === null) onAct(sib, sibL.flipStep, sibL.flipSaid);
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

          {covers.length && !inline ? (
            <section className="nf-box nf-cov" aria-label="Existing coverage">
              <div className="nf-box-h">
                <span className="nf-box-title">{i.disposition === "routed" ? "Already covered on the board" : "Work on this issue so far"}</span>
              </div>
              <div className="nf-cov-list">
                {covers.map((c) => (
                  <CoverBadge key={`${c.kind}:${c.thread}`} c={c} label={i.label} />
                ))}
              </div>
            </section>
          ) : null}
          {overlaps.length ? (
            <section className="nf-box nf-rel" aria-label="Possible overlapping work">
              <div className="nf-box-h">
                <span className="nf-box-title">
                  Possible overlap in {repoShort} <span className="nf-box-n num">{overlaps.length}</span>
                </span>
                <span className="nf-hedged">guess · shares {sharedQuote}</span>
              </div>
              <ul className="nf-rel-list">
                {overlaps.map((r) => {
                  const label = r.ticket.label;
                  const title = titleOf(r.ticket) || label;
                  const thread = r.ticket.thread;
                  const noteAge = r.latestIso ? age(r.latestIso, now) : "";
                  const stateWord = overlapWord(r.state);
                  const loud = r.state === "fail" || r.state === "need";
                  const inner = (
                    <div className="nf-rel-card">
                      <div className="nf-rel-top">
                        <span className={`nf-rel-g s-${r.state}`} title={stateWord}>
                          <Glyph state={r.state} />
                        </span>
                        <span className={loud ? "nf-state-word" : "sr"} data-state={r.state}>
                          {stateWord}
                        </span>
                        <span className="nf-rel-l num">{label}</span>
                        <span className="nf-rel-t">
                          <Highlighted text={title} terms={r.sharedWords} cls="nf-match" />
                        </span>
                        {r.openPrs.length ? (
                          <span className="nf-rel-prs">
                            {r.openPrs.slice(0, 2).map((n) => (
                              <span key={n} className="nf-pr-pill num">{n}</span>
                            ))}
                            {r.openPrs.length > 2 ? (
                              <span className="nf-pr-pill num" title={r.openPrs.slice(2).join(", ")}>{`+${r.openPrs.length - 2} more`}</span>
                            ) : null}
                          </span>
                        ) : null}
                      </div>
                      {(!inline || r.matchedIn === "note") && r.latestHead ? (
                        <div className="nf-rel-note">
                          <span className="nf-rel-note-t">
                            <Highlighted text={r.latestHead} terms={r.noteWords} cls="nf-match" />
                          </span>
                          {noteAge ? <span className="nf-rel-note-a num">{noteAge}</span> : null}
                        </div>
                      ) : null}
                    </div>
                  );
                  return (
                    <li key={thread ?? label}>
                      {thread ? (
                        <button
                          type="button"
                          className="nf-rel-btn"
                          aria-label={`Inspect related ${stateWord} ticket ${label}: ${title}`}
                          onClick={(e) => inspect({ kind: "ticket", key: thread, worker: null }, e.currentTarget)}
                        >
                          {inner}
                        </button>
                      ) : (
                        <div className="nf-rel-btn">{inner}</div>
                      )}
                    </li>
                  );
                })}
              </ul>
            </section>
          ) : covers.length ? null : (
            <div className="nf-clear-ctx">
              <span className="nf-clear-mark" aria-hidden="true" />
              <span>
                No matching active tickets in <b>{repoShort}</b>
                {!inline && pulse.open > 0
                  ? ` (${pulse.running ? `${pulse.running} running, ` : ""}${pulse.open} open on other topics)`
                  : !inline
                    ? " (no open tickets)"
                    : ""}
              </span>
            </div>
          )}
        </div>

        <div className="nf-foot">
          {room && !i.dismissed && L.primary === "launch" ? <SlotCells room={room} compact={inline} /> : null}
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
                data-cap-full={room?.free === 0 ? "" : undefined}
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
              aria-disabled={flipping || left !== null || undefined}
              onClick={() => {
                if (!flipping && left === null) onAct(i, L.flipStep, L.flipSaid);
              }}
            >
              <span>{L.flip}</span>
              {keysOn && !inline ? <kbd className="nf-kbd">e</kbd> : null}
            </button>
            {(total > 1 || left !== null) && !inline ? (
              <button
                type="button"
                className="nf-btn nf-btn-ghost"
                aria-label={`Leave ${i.label} and move to next report`}
                disabled={atEnd}
                onClick={() => onStep(1)}
              >
                <span>Next</span>
                {keysOn ? <kbd className="nf-kbd">j</kbd> : null}
              </button>
            ) : null}
            {inline ? (
              <>
                <button
                  type="button"
                  className="nf-btn nf-btn-ghost"
                  aria-label={`Open full details for ${i.label}`}
                  onClick={(e) => onInspect(i, e.currentTarget)}
                >
                  Details
                </button>
                {onCollapse ? (
                  <button
                    type="button"
                    className="nf-icon nf-inline-close"
                    aria-label={`Collapse ${i.label}`}
                    onClick={onCollapse}
                  >
                    <Icon name="collapse" small />
                  </button>
                ) : null}
              </>
            ) : null}
          </div>
          {undo ? <UndoBar undo={undo} keyed={keysOn && !inline} onUndo={onUndo} onClose={onClearUndo} /> : null}
        </div>
      </aside>

      {!inline && (pulse.attention.length > 0 || otherNotSiblings.length > 0) ? (
        <section className="nf-ctx-card" aria-label={`More in ${repoShort}`}>
          {pulse.attention.length > 0 ? (
            <div className="nf-ctx-sec">
              <div className="nf-repo-h">
                <span>Other open tickets in {repoShort}</span>
                <span className="nf-repo-stat num">{openTicketSummary}</span>
              </div>
              <ul className="nf-repo-list">
                {pulse.attention.map((att) => {
                  const label = att.ticket.label;
                  const title = titleOf(att.ticket) || label;
                  const thread = att.ticket.thread;
                  const row = (
                    <>
                      <span className={`nf-rel-g ${att.state === "fail" ? "s-fail" : "s-need"}`}>
                        <Glyph state={att.state} />
                      </span>
                      <span className="nf-state-word" data-state={att.state}>
                        {att.state === "fail" ? "blocked" : "needs you"}
                      </span>
                      <span className="nf-sim-l num">{label}</span>
                      <span className="nf-sim-t">{title}</span>
                    </>
                  );
                  return (
                    <li key={thread ?? label}>
                      {thread ? (
                        <button
                          type="button"
                          className="nf-repo-go"
                          aria-label={`Inspect ${att.state === "fail" ? "blocked" : "needs you"} ticket ${label}: ${title}`}
                          onClick={(e) => inspect({ kind: "ticket", key: thread, worker: null }, e.currentTarget)}
                        >
                          {row}
                        </button>
                      ) : (
                        <div className="nf-repo-go">{row}</div>
                      )}
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : null}
          {otherNotSiblings.length > 0 ? (
            <div className={pulse.attention.length > 0 ? "nf-ctx-sec nf-ctx-sub" : "nf-ctx-sec"}>
              <div className="nf-repo-h">
                <span>Other waiting reports in {repoShort}</span>
                <span className="nf-repo-stat num">{otherNotSiblings.length}</span>
              </div>
              <ul className="nf-repo-list">
                {otherNotSiblings.map((other) => {
                  const otherAge = other.at ? age(other.at, now) : "";
                  const oSev = severityOf(other, kinds?.[other.id]);
                  return (
                    <li key={other.id}>
                      <button type="button" className="nf-repo-go" onClick={() => onSelectId(other.id)}>
                        <ReportGlyph info={oSev} />
                        <span className="nf-sim-l num">{other.label}</span>
                        <span className="nf-sim-t">{other.title || other.label}</span>
                        {otherAge ? <span className="nf-sim-a num">{otherAge}</span> : null}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          ) : null}
        </section>
      ) : null}

      {keysOn && !inline ? (
        <p className="nf-keys" aria-hidden="true">
          <kbd>j</kbd>/<kbd>k</kbd> move · <kbd>s</kbd> launch · <kbd>e</kbd> dismiss · <kbd>x</kbd> select · <kbd>u</kbd> undo
        </p>
      ) : null}
    </div>
  );
}
