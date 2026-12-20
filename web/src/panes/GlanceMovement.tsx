import { useId, useLayoutEffect, useReducer, useRef, useState, type MouseEvent, type ReactNode } from "react";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { HistoryGap } from "../api/generated/HistoryGap";
import type { HistoryKind } from "../api/generated/HistoryKind";
import type { HistoryTally } from "../api/history";
import { forgeLabel, onForge } from "../forge";
import { useBoardFilter } from "../filter/FilterProvider";
import { hm, hmAt, stamp } from "../shell/time";
import { useBoardStore } from "../store/react";
import { keepSlots } from "./initiatives";
import { evidenceOf, leadTicket, moveKey, ticketName, type Evidence, type Links, type Moved, type Movement } from "./movement";
import "./movement.css";

function tallyText(t: HistoryTally, one: string, many: string): string {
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

function linkLabel(e: HistoryEvent, text: string, thread: boolean): string {
  if (e.kind === "merge") return `${forgeLabel(e.pr?.url).change} ${text} ${onForge(e.pr?.url)}`;
  return thread ? `Open the thread for ${text}` : `Issue ${text}`;
}

export function EvidenceLink({ e, ev, className, children }: { e: HistoryEvent; ev: Evidence; className: string; children?: ReactNode }) {
  const store = useBoardStore();
  const open = (m: MouseEvent<HTMLAnchorElement>) => {
    if (!ev.thread || m.button !== 0 || m.ctrlKey || m.metaKey || m.shiftKey || m.altKey) return;
    if (store.openThread(ev.href)) m.preventDefault();
  };
  return (
    <a className={className} href={ev.href} target="_blank" rel="noopener noreferrer" aria-label={linkLabel(e, ev.text, ev.thread)} onClick={open}>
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
  const rest = e.kind === "merge" ? tickets.join(", ") : lead?.part ? `PR ${lead.part}` : "";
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

export function GlanceMovement({ held, moved }: { held: boolean; moved: Moved }) {
  const { movement: m, links } = moved;
  const { sig } = useBoardFilter();
  const [open, setOpen] = useState(false);
  const seenSig = useRef(sig);
  const id = useId();
  const section = useRef<HTMLElement>(null);
  const frame = useRef<string[] | null>(null);
  const last = useRef(new Map<string, HistoryEvent>());
  const land = useRef<string | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  useLayoutEffect(() => {
    const to = land.current;
    if (to === null) return;
    land.current = null;
    const row = [...(section.current?.querySelectorAll<HTMLElement>("[data-move]") ?? [])].find((el) => el.dataset.move === to);
    (row?.querySelector<HTMLElement>("a") ?? row)?.focus();
  });
  if (!m) return null;
  if (seenSig.current !== sig) {
    seenSig.current = sig;
    frame.current = null;
  }
  const was = open && held && m.state !== "unknown" ? frame.current : null;
  if (was) for (const e of m.events) if (last.current.has(moveKey(e))) last.current.set(moveKey(e), e);
  const slots = keepSlots(m.events, was, moveKey, last.current);
  const placed = new Set(slots.map((x) => x.key));
  const arrived = m.events.map(moveKey).filter((k) => !placed.has(k));
  frame.current = open ? slots.map((x) => x.key) : null;
  if (!was) last.current = new Map(m.events.map((e) => [moveKey(e), e]));
  const goneOf = (e: HistoryEvent): Gone => (Date.parse(e.observedAt) < m.from ? "hour" : "listed");
  const partial = m.gaps.length > 0 || m.offline !== null;
  const say = moveSay(m);
  const asOf = m.asOf !== null ? hmAt(m.asOf) : "";
  const from = hmAt(m.from);
  const title =
    m.state === "unknown"
      ? "Inspan could not read its record of the last hour."
      : `Merges inspan saw and tickets that started since ${from}. Each time is when inspan saw the change${asOf ? `, read at ${asOf}` : ""}.`;
  const showNew = () => {
    land.current = arrived[0] ?? null;
    frame.current = null;
    bump();
  };
  return (
    <section ref={section} className="mv" aria-label="Last hour" data-state={m.state} data-partial={partial ? "" : undefined}>
      <div className="mv-line">
        <button type="button" className="mv-head" aria-expanded={open} aria-controls={open ? id : undefined} title={title} onClick={() => setOpen((o) => !o)}>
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
          {partial ? <span className="mv-part">{"\u00a0· partial"}</span> : null}
          {asOf ? <span className="mv-at num">{`\u00a0· as of ${asOf}`}</span> : null}
        </button>
        {arrived.length ? (
          <button type="button" className="mv-new" aria-label={`Show ${arrived.length} new in Last hour`} onClick={showNew}>
            {arrived.length} new
          </button>
        ) : null}
      </div>
      {open ? (
        <div id={id} className="mv-body">
          {slots.length ? (
            <ol className="mv-list" aria-label="Changes in the last hour">
              {slots.map(({ key, x, gone }) => (
                <Row key={key} e={x} links={links} gone={gone ? goneOf(x) : null} />
              ))}
            </ol>
          ) : null}
          {moveNotes(m).map((n) => (
            <p key={n} className="mv-note">
              {n}
            </p>
          ))}
        </div>
      ) : null}
    </section>
  );
}
