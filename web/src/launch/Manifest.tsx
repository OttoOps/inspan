import { useState } from "react";
import { Icon } from "../layout/icons";
import { Lead } from "../layout/Lead";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { Glyph } from "../panes/Mark";
import { age, agoText } from "../panes/needs";
import { SeverityBars } from "../panes/TriageGlyphs";
import "../panes/newIssues.css";
import { verdictOf, type Line, type Offer, type Offers, type Plan } from "./manifest";

const CELLS = 48;

export function Seats({ plan }: { plan: Plan }) {
  const { room, starts } = plan;
  if (!room) return null;
  return (
    <div className="seats">
      {room.cap <= CELLS ? (
        <span className="seats-row" aria-hidden="true">
          {Array.from({ length: room.cap }, (_, i) => (
            <span key={i} data-seat={i < room.used ? "busy" : i < room.used + starts ? "yours" : undefined} />
          ))}
        </span>
      ) : null}
      <p className="seats-key num">
        <span>
          <b>{room.used}</b> of {room.cap} tickets open
        </span>
        {room.slots ? (
          <span className="seats-slots">
            <b>{room.slots.used}</b> of {room.slots.cap} worker slots busy
          </span>
        ) : null}
        {starts ? (
          <span className="seats-yours">
            <b>+{starts}</b> with this launch, {room.free > starts ? `${room.free - starts} left` : "then full"}
          </span>
        ) : null}
      </p>
    </div>
  );
}

export function PlanLead({ plan }: { plan: Plan }) {
  const v = verdictOf(plan);
  return <Lead tone={v.tone} focus={v.focus} rest={v.rest} sub={v.sub} />;
}

function ManifestRow({ line, onDrop }: { line: Line; onDrop: (line: Line) => void }) {
  return (
    <li className="mf-row" data-key={line.key} data-fate={line.fate}>
      <span className={`mf-g s-${line.mark}`}>
        <Glyph state={line.mark} />
      </span>
      <span className="mf-raw">{line.raw}</span>
      <span className={`mf-w s-${line.mark}`}>{line.word}</span>
      <p className="mf-s">
        {line.ref !== line.raw ? <span className="mf-ref">{line.ref}</span> : null}
        {line.title ? (
          <span className="mf-t" title={line.title}>
            {line.title}
          </span>
        ) : line.fate !== "read" ? (
          <span className="mf-new">
            <b aria-hidden="true">?</b> New to this board, no title yet
          </span>
        ) : null}
      </p>
      {line.notes.length ? <p className="mf-n" data-check={line.fate === "starts" || undefined}>{line.notes.join(" · ")}</p> : null}
      <button type="button" className="mf-x" aria-label={`Take ${line.raw} off this launch`} title="Take off this launch" onClick={() => onDrop(line)}>
        <Icon name="dismiss" small />
      </button>
    </li>
  );
}

export function ManifestList({ plan, inline, onDrop }: { plan: Plan; inline: boolean; onDrop: (line: Line) => void }) {
  if (!plan.lines.length) return null;
  return (
    <ul className="mf" data-inline={inline || undefined} aria-label="This launch">
      {plan.lines.map((l) => (
        <ManifestRow key={l.key} line={l} onDrop={onDrop} />
      ))}
    </ul>
  );
}

function OfferRow({ o, now, onAdd }: { o: Offer; now: number; onAdd: (o: Offer) => void }) {
  const cue = o.severity?.shortCue;
  const filed = o.at ? age(o.at, now) : "";
  const facts = cue || filed || o.near;
  const said = [o.title, cue, o.at && filed ? `filed ${agoText(o.at, now)}` : "", o.near ? `${o.near} may already cover it` : ""].filter(Boolean).join(", ");
  return (
    <li className="nx-row" data-key={o.key}>
      <button type="button" className="nx-b" data-offer={o.ref} data-facts={facts ? "" : undefined} aria-label={`Add ${o.label}, ${said}, to this launch`} onClick={() => onAdd(o)}>
        {o.severity ? (
          <SeverityBars info={o.severity} />
        ) : (
          <span className="mf-g s-pr-green">
            <Glyph state="pr-green" />
          </span>
        )}
        <span className="nx-t">{o.title}</span>
        <span className="mf-ref">{o.label}</span>
        {facts ? (
          <span className="nx-f">
            {filed ? <span className="num">{filed}</span> : null}
            {cue ? (
              <span className="ni-cue" data-topic={cue === "billing" ? "" : undefined}>
                {cue}
              </span>
            ) : null}
            {o.near ? (
              <span className="nx-near s-run">
                <Glyph state="run" />
                {o.near} running
              </span>
            ) : null}
          </span>
        ) : null}
        <span className="nx-add">
          <Icon name="launch" small />
        </span>
      </button>
    </li>
  );
}

const SHOWN = 5;

function OfferGroup({ id, name, why, rows, onAdd }: { id: string; name: string; why: string; rows: Offer[]; onAdd: (o: Offer) => void }) {
  const [all, setAll] = useState(false);
  const now = useNow(AGE_TICK_MS);
  if (!rows.length) return null;
  const more = rows.length - SHOWN;
  return (
    <section className="nx-g" aria-labelledby={id}>
      <h4 className="nx-h" id={id}>
        {name} <b className="num">{rows.length}</b>
        {why ? <span>{why}</span> : null}
      </h4>
      <ul>
        {(all ? rows : rows.slice(0, SHOWN)).map((o) => (
          <OfferRow key={o.key} o={o} now={now} onAdd={onAdd} />
        ))}
      </ul>
      {more > 0 ? (
        <button type="button" className="nx-more" aria-expanded={all} onClick={() => setAll((v) => !v)}>
          {all ? "Show fewer" : `${more} more`}
          <Icon name={all ? "collapse" : "chevron"} small />
        </button>
      ) : null}
    </section>
  );
}

export function NextUp({ offers, onAdd }: { offers: Offers; onAdd: (o: Offer) => void }) {
  if (!offers.ready.length && !offers.reports.length) return null;
  return (
    <div className="nx">
      <OfferGroup id="nx-ready" name="Ready in the queue" why={offers.why} rows={offers.ready} onAdd={onAdd} />
      <OfferGroup id="nx-reports" name="Reports to sort" why="Worst first" rows={offers.reports} onAdd={onAdd} />
    </div>
  );
}
