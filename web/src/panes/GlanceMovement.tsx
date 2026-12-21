import { useContext, useId, useLayoutEffect, useReducer, useRef, useState, type MouseEvent, type ReactNode } from "react";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { HistoryGap } from "../api/generated/HistoryGap";
import type { HistoryKind } from "../api/generated/HistoryKind";
import type { HistoryTally } from "../api/history";
import { forgeLabel, onForge } from "../forge";
import { useBoardFilter } from "../filter/FilterProvider";
import { GlanceContext } from "../layout/context";
import { Icon } from "../layout/icons";
import { age, refKey } from "./needs";
import { taskTitle } from "./glanceBrief";
import { loosePrs, prIdentity } from "./prs";
import { ticketsOf, titleOf } from "./tickets";
import type { DispatchView } from "./useDispatch";
import { periodsOf, GlanceTimeline } from "./GlanceTimeline";
import { hm, hmAt, stamp } from "../shell/time";
import { useBoardStore } from "../store/react";
import { keepSlots } from "./initiatives";
import { evidenceOf, leadTicket, moveKey, ticketName, type Evidence, type Links, type Moved, type Movement } from "./movement";
import "./movement.css";

function tallyText(t: HistoryTally, one: string, many = one): string {
  return `${t.count}${t.exact ? "" : "+"} ${t.count === 1 && t.exact ? one : many}`;
}

const checked = (m: Movement) => m.merges.exact && m.starts.exact;

export function moveSay(m: Movement): string {
  if (m.state === "unknown") return "Unknown";
  if (m.state === "empty") return m.hidden ? `No ${checked(m) ? "" : "listed "}changes match the filter · ${m.hidden} hidden` : "No recorded changes";
  return [m.merges.count ? tallyText(m.merges, "PR merged", "PRs merged") : "", m.starts.count ? tallyText(m.starts, "ticket started", "tickets started") : ""].filter(Boolean).join(" · ");
}

export function gapText(g: HistoryGap): string {
  const t = hm(g.since);
  if (g.kind === "recording") return t ? `Recording started at ${t}, so changes before then are not counted.` : "Inspan has not started recording this hour yet.";
  if (g.kind === "watcher") return t ? `Merges were last fully checked at ${t}, so later merges may be missing.` : "Merges have not been fully checked yet, so some may be missing.";
  return t ? `A merge failed to save at ${t}, so some merges may be missing.` : "A merge failed to save, so some merges may be missing.";
}

function listed(m: Movement): string[] {
  const out: string[] = [];
  for (const [kind, t, word] of [
    ["merge", m.merges, "merges"],
    ["start", m.starts, "ticket starts"],
  ] as const) {
    const n = m.events.filter((e) => e.kind === kind).length;
    if (!t.exact) out.push(m.filtered ? `The filter can check only the newest ${m.sent[kind]} ${word}, so more may match.` : `Listing the newest ${n} ${word}; older ones may still be inside the hour.`);
    else if (n < t.count) out.push(`Listing the newest ${n} of ${t.count} ${word}.`);
  }
  return out;
}

export function moveNotes(m: Movement): string[] {
  if (m.state === "unknown") return [`Inspan could not read what moved in the last hour${m.error ? `: ${m.error}` : ""}. Decisions and initiatives are not affected.`];
  const from = hmAt(m.from);
  const lead =
    m.state === "empty"
      ? [m.hidden ? `The filter hides all ${m.hidden} changes ${checked(m) ? "recorded" : "listed"} since ${from}.` : `No merges or ticket starts recorded since ${from}.`]
      : m.hidden
        ? [`${m.hidden} more hidden by the filter.`]
        : [];
  const offline = m.offline !== null ? [`The board has been offline since ${hmAt(m.offline)}; changes after ${hmAt(m.asOf ?? m.offline)} are not shown.`] : [];
  return [...lead, ...offline, ...m.gaps.map(gapText), ...listed(m)];
}

export const MOVE_WORD: Record<HistoryKind, string> = { merge: "Merged", start: "Started" };

export function whenTitle(e: HistoryEvent): string {
  const seen = stamp(e.observedAt) ?? e.observedAt;
  if (e.kind === "start") return `Started ${seen}`;
  const merged = e.mergedAt && e.mergedAt !== e.observedAt ? stamp(e.mergedAt) : null;
  return merged ? `Inspan saw it merged ${seen}; merged ${merged} ${onForge(e.pr?.url)}` : `Inspan saw it merged ${seen}`;
}

function changeName(e: HistoryEvent, { board, d, fx }: DispatchView, match: (e: HistoryEvent, i: number) => boolean, brief?: boolean) {
  if (e.pr?.title) return taskTitle(e.pr.title);
  const tickets = [...d.tickets, ...ticketsOf(board.settled.tickets)];
  if (e.pr) {
    const id = prIdentity(e.pr.url);
    const prs = tickets.flatMap(t => [t, ...t.workers ?? []].flatMap(w => [w.pr, ...w.otherPrs ?? []]));
    const known = [...prs, ...loosePrs(board.loosePrs)].find(p => p?.title && p.url && prIdentity(p.url) === id);
    if (known?.title) return taskTitle(known.title);
  }
  const ref = e.tickets.find((t, i) => !t.missing && match(e, i));
  const ticket = ref && tickets.find(t => t.thread === ref.thread);
  const issue = ref?.issue && fx.nodes.get(refKey(ref.issue))?.title;
  const name = taskTitle(issue || (ticket && titleOf(ticket)) || ticketName(ref));
  if (!e.pr) return name || ticketName(leadTicket(e));
  if (!name || name === e.pr.reference || (brief && name.length > 48)) return e.pr.reference;
  return `${e.pr.reference} · ${name}`;
}

export function LastHour({ movement: m, view, onOpen, brief }: { movement: Movement | null; view: DispatchView; onOpen: () => void; brief?: boolean }) {
  const { historyTicket } = useBoardFilter();
  const last = m?.events[0];
  const elapsed = last && age(last.observedAt, view.now);
  const partial = m && m.state !== "unknown" && (m.gaps.length > 0 || m.offline !== null || !checked(m));
  const counts = m?.state === "moved" && !partial
    ? [m.merges.count ? null : "0 PRs merged", moveSay(m), m.starts.count ? null : "0 tickets started"].filter(Boolean).join(" · ")
    : m ? moveSay(m) : "Loading";
  return (
    <button type="button" className="pg-hour" onClick={onOpen}>
      <span className={brief && last && !partial ? "pg-counts sr" : "pg-counts"}>
        <strong>Last hour</strong>
        <span>{counts}</span>
        {partial ? <span>Partial</span> : null}
      </span>
      {last ? (
        <span className="pg-event" title={whenTitle(last)}>
          <Icon name={last.kind === "merge" ? "prs" : "resume"} />
          <b><strong>{MOVE_WORD[last.kind]}</strong> · {changeName(last, view, historyTicket, brief)}</b>
          <time dateTime={last.observedAt}>{elapsed && elapsed !== "now" ? `${elapsed} ago` : elapsed}</time>
        </span>
      ) : null}
      <Icon name="chevron" small />
    </button>
  );
}

function linkLabel(e: HistoryEvent, text: string, thread: boolean): string {
  if (e.kind === "merge") return `${forgeLabel(e.pr?.url).change} ${text} ${onForge(e.pr?.url)}`;
  return thread ? `Open the thread for ${text}` : `Issue ${text}`;
}

export function EvidenceLink({ e, ev, className, children, title }: { e: HistoryEvent; ev: Evidence; className: string; children?: ReactNode; title?: string }) {
  const label = linkLabel(e, ev.text, ev.thread);
  const store = useBoardStore();
  const open = (m: MouseEvent<HTMLAnchorElement>) => {
    if (!ev.thread || m.button !== 0 || m.ctrlKey || m.metaKey || m.shiftKey || m.altKey) return;
    if (store.openThread(ev.href)) m.preventDefault();
  };
  return (
    <a className={className} href={ev.href} target="_blank" rel="noopener noreferrer" aria-label={title && title !== ev.text ? `${title}, ${label}` : label} onClick={open}>
      {children ?? ev.text}
    </a>
  );
}

type Gone = "hour" | "listed" | null;

const GONE_TEXT = { hour: " · no longer in the last hour", listed: " · no longer listed" };

function Row({ e, links, gone }: { e: HistoryEvent; links: Links; gone: Gone }) {
  const ev = evidenceOf(e, links);
  const lead = leadTicket(e);
  const tickets = e.tickets.map(ticketName).filter(Boolean);
  const text = ev?.text ?? (e.kind === "merge" ? (e.pr?.reference ?? "a PR") : ticketName(lead) || "a ticket");
  const rest = e.kind === "merge" ? [e.pr?.title, tickets.join(", ")].filter(Boolean).join(" · ") : lead?.part ? `PR ${lead.part}` : "";
  return (
    <li className="mv-row" data-move={moveKey(e)} data-kind={e.kind} data-gone={gone ? "" : undefined} tabIndex={-1}>
      <time className="mv-t num" dateTime={e.observedAt} title={whenTitle(e)}>
        {hm(e.observedAt)}
      </time>
      <span className={`mv-k mv-k-${e.kind}`}>{MOVE_WORD[e.kind]}</span>
      <span className="mv-what">
        {ev ? (
          <EvidenceLink e={e} ev={ev} className="mv-a" />
        ) : (
          <span className="mv-plain" title="No link recorded">
            {text}
          </span>
        )}
        {rest ? <span className="mv-more"> · {rest}</span> : null}
        {gone ? <span className="mv-gone">{GONE_TEXT[gone]}</span> : null}
      </span>
    </li>
  );
}

function Recent({ e, links, now, gone }: { e: HistoryEvent; links: Links; now: number; gone: Gone }) {
  const ev = evidenceOf(e, links);
  const lead = leadTicket(e);
  const name = e.pr?.title || ticketName(lead) || ev?.text || e.pr?.reference || "a PR";
  return (
    <li className="pg-recent" data-move={moveKey(e)} data-kind={e.kind} data-gone={gone ? "" : undefined} tabIndex={-1}>
      <Icon name={e.kind === "merge" ? "prs" : "resume"} />
      <span>
        {ev ? <EvidenceLink e={e} ev={ev} className="pg-evidence" title={name}>{name}</EvidenceLink> : <b>{name}</b>}
        <span>{MOVE_WORD[e.kind]}{gone ? GONE_TEXT[gone] : lead?.initiative ? ` · ${lead.initiative}` : ""}</span>
      </span>
      <time dateTime={e.observedAt} title={whenTitle(e)}>{age(e.observedAt, now)}</time>
    </li>
  );
}

function PhoneTotals({ m }: { m: Movement }) {
  return (
    <span className="mv-say">
      <b>Last hour <Icon name="chevron" small /></b>
      {m.state === "moved" ? (
        <span className="pg-totals">
          <span><Icon name="prs" /> {tallyText(m.merges, "merged")}</span>
          <span><Icon name="resume" /> {tallyText(m.starts, "started")}</span>
        </span>
      ) : <span className="mv-n">{moveSay(m)}</span>}
    </span>
  );
}

export function GlanceMovement({ held, moved }: { held: boolean; moved: Moved }) {
  const { movement: m, links } = moved;
  const { sig } = useBoardFilter();
  const phone = useContext(GlanceContext) === "phone";
  const [open, setOpen] = useState(false);
  const [wide, setWide] = useState(false);
  const ready = !!m;
  const [selected, setSelected] = useState<number | null>(null);
  const seenSig = useRef(sig);
  const id = useId();
  const section = useRef<HTMLElement>(null);
  const focusedRow = useRef<HTMLElement | null>(null);
  const frame = useRef<{ keys: string[]; from: number } | null>(null);
  const last = useRef(new Map<string, HistoryEvent>());
  const land = useRef<string | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  useLayoutEffect(() => {
    const focused = focusedRow.current;
    if (phone && focused?.isConnected && document.activeElement === document.body && !focused.querySelector("a")) {
      focused.focus({ preventScroll: true });
    }
    const to = land.current;
    if (to === null) return;
    land.current = null;
    const row = [...(section.current?.querySelectorAll<HTMLElement>("[data-move]") ?? [])].find((el) => el.dataset.move === to);
    (row?.querySelector<HTMLElement>("a") ?? row)?.focus();
  });
  useLayoutEffect(() => {
    const root = section.current;
    const pane = root?.closest(".pane");
    if (!root || !pane || phone || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([size]) => {
      if (!size) return;
      const fits = size.contentRect.width > 760;
      if (!fits && root.querySelector(".pg-timeline:focus, .mv-period ~ .mv-list:focus-within")) {
        root.querySelector<HTMLButtonElement>(".mv-head")?.focus({ preventScroll: true });
      }
      setWide(fits);
    });
    observer.observe(pane);
    return () => observer.disconnect();
  }, [phone, ready]);
  if (!m) return null;
  const filterChanged = seenSig.current !== sig;
  if (filterChanged) {
    seenSig.current = sig;
    frame.current = null;
  }
  const showList = open || phone || selected !== null;
  const was = showList && held && m.state !== "unknown" ? frame.current : null;
  if (was) for (const e of m.events) if (last.current.has(moveKey(e))) last.current.set(moveKey(e), e);
  const slots = keepSlots(m.events, was?.keys ?? null, moveKey, last.current);
  const placed = new Set(slots.map((x) => x.key));
  const arrived = m.events.map(moveKey).filter((k) => !placed.has(k));
  const windowFrom = was?.from ?? m.from;
  const heldFrom = windowFrom !== m.from ? windowFrom : null;
  const timeline = phone ? slots.length > 0 : wide && m.state !== "unknown";
  const periods = timeline ? periodsOf(windowFrom, slots, heldFrom !== null) : null;
  if ((!periods || filterChanged) && selected !== null) setSelected(null);
  const period = selected !== null ? periods?.[selected] : undefined;
  frame.current = showList ? { keys: slots.map((x) => x.key), from: windowFrom } : null;
  if (!was) last.current = new Map(m.events.map((e) => [moveKey(e), e]));
  const goneOf = (e: HistoryEvent): Gone => (Date.parse(e.observedAt) < m.from ? "hour" : "listed");
  const partial = m.gaps.length > 0 || m.offline !== null;
  const capped = m.state !== "unknown" && (!checked(m) || m.events.length < m.merges.count + m.starts.count);
  const say = moveSay(m);
  const notes = showList ? moveNotes(m) : [];
  const toggle = () => {
    setSelected(null);
    setOpen((o) => !o);
  };
  const visible = open ? slots : period ? slots.filter((s) => period.keys.has(s.key)) : slots.slice(0, 3);
  const asOf = m.asOf !== null ? hmAt(m.asOf) : "";
  const from = hmAt(m.from);
  const title =
    m.state === "unknown"
      ? "Inspan could not read its record of the last hour."
      : `Merges inspan saw and tickets that started since ${from}. Each time is when inspan saw the change${asOf ? `, read at ${asOf}` : ""}.`;
  const showNew = () => {
    if (phone || period) {
      setOpen(true);
      setSelected(null);
    }
    land.current = arrived[0] ?? null;
    frame.current = null;
    bump();
  };
  const chart = periods ? (
    <GlanceTimeline key={sig} periods={periods} heldFrom={heldFrom} selected={selected} choose={(i) => {
      setSelected(i);
      if (i !== null) setOpen(false);
    }} />
  ) : null;
  const details = showList ? (
    <div id={id} className="mv-body">
      {!phone && period ? <strong className="mv-period">{period.label}</strong> : null}
      {phone && slots.length ? (
        <div className="pg-latest">
          <div className={period ? "pg-interval" : undefined}>
            {period && selected !== null ? (
              <button type="button" aria-label="Previous interval" aria-disabled={selected === 0} onClick={() => setSelected(Math.max(0, selected - 1))}>‹</button>
            ) : null}
            <div aria-live="polite" aria-atomic="true">
              <h3>{period?.label ?? (open ? "All changes" : "Latest")}</h3>
              {period ? <span>{period.merge} merged · {period.start} started</span> : null}
            </div>
            {period && selected !== null && periods ? (
              <button type="button" aria-label="Next interval" aria-disabled={selected === periods.length - 1} onClick={() => setSelected(Math.min(periods.length - 1, selected + 1))}>›</button>
            ) : null}
          </div>
          <button type="button" onClick={toggle}>{open ? "Show less" : "See all"}</button>
        </div>
      ) : null}
      {period && !visible.length ? <p className="mv-note">No listed changes in this interval.</p> : null}
      {visible.length ? (
        <ol
          className="mv-list"
          aria-label="Changes in the last hour"
          onFocus={(e) => { focusedRow.current = e.target.closest("a")?.closest("[data-move]") ?? null; }}
          onBlur={(e) => { if (e.target.isConnected) focusedRow.current = null; }}
        >
          {visible.map(({ key, x, gone }) => phone && !open ? (
            <Recent key={key} e={x} links={links} now={m.from + 60 * 60_000} gone={gone ? goneOf(x) : null} />
          ) : (
            <Row key={key} e={x} links={links} gone={gone ? goneOf(x) : null} />
          ))}
        </ol>
      ) : null}
      {notes.map((n) => (
        <p key={n} className="mv-note">
          {n}
        </p>
      ))}
    </div>
  ) : null;
  return (
    <section ref={section} className="mv" aria-label="Last hour" data-state={m.state} data-partial={partial ? "" : undefined}>
      <div className="mv-line">
        <button type="button" className="mv-head" aria-expanded={open} aria-controls={showList ? id : undefined} title={title} onClick={toggle}>
          {phone ? <PhoneTotals m={m} /> : (
            <>
              <span className="mv-chev" aria-hidden="true">
                ▸
              </span>
              <span className="mv-say">
                <b>Last hour</b> ·{" "}
                <span className="mv-n num">
                  {say.split(" · ").map((p, i) => (
                    <span key={p} className="mv-p">
                      {i ? ` · ${p}` : p}
                    </span>
                  ))}
                </span>
              </span>
            </>
          )}
          {partial ? <span className="mv-part">{"\u00a0· partial"}</span> : null}
          {capped ? <span className="mv-part">{"\u00a0· list capped"}</span> : null}
          {asOf ? <span className="mv-at num">{`\u00a0· as of ${asOf}`}</span> : null}
        </button>
        {arrived.length ? (
          <button type="button" className="mv-new" aria-label={`Show ${arrived.length} new in Last hour`} onClick={showNew}>
            {arrived.length} new
          </button>
        ) : null}
      </div>
      {!phone && open ? details : null}
      {chart}
      {phone || !open ? details : null}
    </section>
  );
}
