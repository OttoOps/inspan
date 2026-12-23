import { useState, type MouseEvent } from "react";
import type { IssueStep } from "../api/board";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { onForge } from "../forge";
import { Icon } from "../layout/icons";
import type { RowMenuHandlers } from "../shell/RowMenu";
import { isInspected, useInspector } from "./inspect";
import { Mark } from "./Mark";
import { age, safeUrl } from "./needs";
import { ThreadLink } from "./NeedsYou";
import { actKey, coverPr, coversOf, newLabels } from "./newIssues";
import { CoverBadge, RouteAct, shapeOf, useRouteGo, type RouteShape } from "./NewIssues";
import { mergedAgain, type SortedPlace, type SortedReport, type SortedReports } from "./sortedTriage";
import "./sortedTriage.css";

const FOLD_AT = 10;

const TITLE: Readonly<Record<SortedPlace, string>> = {
  look: "Needs a second look",
  covered: "Covered on the board",
  closed: "Closed on GitHub",
  dismissed: "Dismissed here",
};

const short = (iso: string | null, now: number) => (iso ? age(iso, now).replace(/ \d+m$/, "") : "");

const ago = (iso: string | null, now: number) => {
  const a = short(iso, now);
  return a === "now" ? "just now" : a ? `${a} ago` : "";
};

const merged = (i: NewIssueView) => coversOf(i).some((c) => c.kind === "merged");

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function noteOf(place: SortedPlace, rows: readonly SortedReport[], above: number): string {
  const more = above ? `+${above} above` : "";
  const landed = place === "closed" ? `${rows.filter((r) => merged(r.i)).length || "None"} with a merged PR` : "";
  return [more, landed].filter(Boolean).join(" · ");
}

export interface SortedLive {
  now: number;
  busy: readonly string[];
  liveIds: ReadonlySet<string>;
  arriving: ReadonlySet<string>;
  revealed: readonly string[];
  menu: RowMenuHandlers;
  leftWord: (i: NewIssueView) => string | null;
  frozen: (i: NewIssueView) => RouteShape | null;
  onAct: (i: NewIssueView, step: IssueStep, said: string) => void;
  onInspect: (i: NewIssueView, from: HTMLElement | null) => void;
}

function Row({ r, live }: { r: SortedReport; live: SortedLive }) {
  const { i, place, mark, word, why, at } = r;
  const { now, busy, liveIds, arriving, onAct, onInspect } = live;
  const { current } = useInspector();
  const L = newLabels(i);
  const href = safeUrl(i.url);
  const thread = safeUrl(i.threadLink);
  const left = live.leftWord(i);
  const frozen = live.frozen(i);
  const restoring = busy.includes(actKey(i.id, "restore"));
  const toHop = useRouteGo();
  const named = !frozen && !!r.route && !!why?.endsWith(r.route.label) && shapeOf(r.route, toHop(r.route)).el === "text";
  const when = ago(at, now);
  const span = place === "closed" && at && r.exact ? short(i.at, Date.parse(at)) : "";
  const since = place === "look" && when ? `${r.exact ? "closed" : "seen closed"} ${when}` : span && span !== "now" ? `reported ${span} earlier` : `reported ${ago(i.at, now)}`;
  const covers = coversOf(i).filter((c) => c.kind === "merged" || (place === "look" && coverPr(c)?.url !== r.route?.href && c.kind === "pr"));
  const state = place === "dismissed" ? i.github.state : null;
  const open = (e: MouseEvent<HTMLLIElement>) => {
    if (e.defaultPrevented || e.button !== 0 || (e.target as HTMLElement).closest("a, button")) return;
    if (String(window.getSelection?.() ?? "")) return;
    onInspect(i, e.currentTarget.querySelector<HTMLElement>(".st-title"));
  };
  return (
    <li className="st-row peeks" data-key={i.id} data-place={place} data-inspected={isInspected(current, { kind: "new", key: i.id }) ? "true" : undefined} data-arrive={arriving.has(i.id) ? "" : undefined} data-left={left ? "" : undefined} onClick={open}>
      <span className="st-state">
        <Mark state={mark} word={when && place !== "look" ? `${word} ${when}` : word} />
      </span>
      <span className="st-main">
        <button type="button" className="st-title" aria-label={`Inspect ${i.label}${i.title ? `: ${i.title}` : ""}`} onClick={(e) => onInspect(i, e.currentTarget)}>
          {i.title || i.label}
        </button>
        <span className="st-meta peek-line">
          <span className="st-ref num" data-rest="">
            {href ? (
              <a href={href} target="_blank" rel="noopener noreferrer" aria-label={`Open issue ${i.label} ${onForge(href)}`}>
                {i.label}
              </a>
            ) : (
              i.label
            )}
          </span>
          {liveIds.has(i.id) ? (
            <span className="ni-live" data-rest="" title="Arrived live during this session">
              Live
            </span>
          ) : null}
          {why ? <span data-rest="">{why}</span> : null}
          {covers.map((c) => (
            <span key={`${c.kind}:${c.thread}`} data-rest="">
              <CoverBadge c={c} label={i.label} />
            </span>
          ))}
          {state === "open" || state === "closed" ? <span data-rest="">{`${state} on GitHub`}</span> : null}
          {i.github.stale?.reason === "failed" ? <span data-rest="">{`GitHub check failed${i.github.checkedAt ? `, last read ${ago(i.github.checkedAt, now)}` : ""}`}</span> : null}
          {place === "dismissed" ? null : (
            <span className="num" data-rest="" title={i.atLocal}>
              {since}
            </span>
          )}
          {thread ? (
            <ThreadLink href={thread} label={`Open the thread that filed ${i.label}`} className="st-thread">
              <Icon name="discuss" small />
              <span>{i.threadTitle || "filing thread"}</span>
            </ThreadLink>
          ) : i.threadTitle ? (
            <span className="st-thread">{i.threadTitle}</span>
          ) : null}
        </span>
      </span>
      <span className="st-acts">
        {left ? (
          <span className="st-left">{left}</span>
        ) : place === "dismissed" ? (
          <button
            type="button"
            className="ni-btn"
            data-quiet=""
            aria-label={L.flipSaid}
            aria-disabled={restoring || undefined}
            onClick={() => {
              if (!restoring) onAct(i, "restore", L.flipSaid);
            }}
          >
            {restoring ? "Restoring..." : "Restore"}
          </button>
        ) : named ? null : r.route && !mergedAgain(r) ? (
          <RouteAct i={i} route={r.route} className="ni-btn" stale={frozen !== null} frozen={frozen} />
        ) : place === "look" ? (
          <button type="button" className="ni-btn" aria-label={L.reviewSaid} onClick={(e) => onInspect(i, e.currentTarget)}>
            {L.review}
          </button>
        ) : null}
      </span>
    </li>
  );
}

function Place({ place, rows, above = 0, live }: { place: SortedPlace; rows: readonly SortedReport[]; above?: number; live: SortedLive }) {
  const [all, setAll] = useState(false);
  const [opened, setOpened] = useState<readonly string[]>([]);
  const folds = place !== "look" && rows.length > FOLD_AT + 1;
  if (opened !== live.revealed) {
    setOpened(live.revealed);
    if (folds && rows.slice(FOLD_AT).some((r) => live.revealed.includes(r.i.id))) setAll(true);
  }
  if (!rows.length) return null;
  const shown = folds && !all ? rows.slice(0, FOLD_AT) : rows;
  const more = rows.length - shown.length;
  const note = noteOf(place, rows, above);
  return (
    <section className="st-place" data-place={place} aria-label={`${TITLE[place]}, ${plural(rows.length, "report", "reports")}`}>
      <header className="st-hd">
        <h4>{TITLE[place]}</h4>
        <span className="st-n num">{rows.length}</span>
        {note ? <span className="st-note">{note}</span> : null}
      </header>
      <ul>
        {shown.map((r) => (
          <Row key={r.i.id} r={r} live={live} />
        ))}
      </ul>
      {folds ? (
        <button type="button" className="ni-btn st-more" data-quiet="" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show ${more} earlier`}
        </button>
      ) : null}
    </section>
  );
}

export function SortedLead({ reports, unverified }: { reports: SortedReports; unverified: number }) {
  const n = reports.look.length;
  const any = n + reports.covered.length + reports.closed.length + reports.dismissed.length > 0;
  return (
    <div className="lead st-lead" data-look={n ? "" : undefined}>
      <h3 className="lead-h">
        {any ? <Icon name={n ? "warning" : "clear"} small /> : null}
        <span>0 to triage</span>
      </h3>
      <p className="lead-s">
        {!any ? "No reports on the list" : n ? <b>{`${n} ${n === 1 ? "needs" : "need"} a second look`}</b> : "None need a second look"}
        {unverified ? ` · ${unverified} unverified` : null}
      </p>
    </div>
  );
}

export function SortedTriage({ reports, live }: { reports: SortedReports; live: SortedLive }) {
  const { look, covered, closed, dismissed } = reports;
  const board = covered.length + dismissed.length > 0;
  const above = (disposition: string) => look.filter((r) => r.i.disposition === disposition).length;
  return (
    <div className="st-board" data-split={board && closed.length ? "" : undefined} {...live.menu}>
      <Place place="look" rows={look} live={live} />
      {board ? (
        <div className="st-col">
          <Place place="covered" rows={covered} above={above("routed")} live={live} />
          <Place place="dismissed" rows={dismissed} live={live} />
        </div>
      ) : null}
      {closed.length ? (
        <div className="st-col">
          <Place place="closed" rows={closed} above={above("closed")} live={live} />
        </div>
      ) : null}
    </div>
  );
}

export function TriageStart({ onLaunch }: { onLaunch: ((from: HTMLElement) => void) | null }) {
  return (
    <div className="st-start ni-empty">
      <p>Issues filed by workers or watchdogs land here for review.</p>
      {onLaunch ? (
        <button type="button" className="ni-btn" onClick={(e) => onLaunch(e.currentTarget)}>
          <Icon name="launch" small />
          <span>Launch an issue</span>
        </button>
      ) : null}
    </div>
  );
}
