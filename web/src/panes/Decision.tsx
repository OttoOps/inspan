import { useLayoutEffect, useMemo, useRef } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { Icon, type IconName } from "../layout/icons";
import { still, timing } from "../layout/spring";
import "./decision.css";
import { hmAt } from "../shell/time";
import { useBoard } from "../store/react";
import { factsOf, type Behind, type Check, type Facts, type Fate, type Sign, type Verdict } from "./decisionFacts";
import { Glyph, type MarkState } from "./Mark";

const SIGN: Readonly<Record<Exclude<Sign, "unknown" | "plain">, MarkState>> = { pass: "done", fail: "fail", run: "pr-review" };

function Unknown() {
  return (
    <svg className="mark-ico" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
      <path d="M3.6 4a2.4 2.4 0 1 1 3.5 2.1c-.8.4-1.1.8-1.1 1.6M6 10.2v.1" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
    </svg>
  );
}

type Tree = readonly JsonValue[];

export function useDecisionSnapshot() {
  const at = useBoard(s => s.connection === "live" ? undefined : s.boardAt);
  return typeof at === "number" ? hmAt(at) : at;
}

export function useDecisionFacts(card: PlacedCard, url: string | null, tree: Tree): Facts;
export function useDecisionFacts(card: PlacedCard | null, url: string | null, tree: Tree | null | undefined): Facts | null;
export function useDecisionFacts(card: PlacedCard | null, url: string | null, tree: Tree | null | undefined) {
  const snapshot = useDecisionSnapshot();
  return useMemo(() => {
    if (!card || !tree) return null;
    return factsOf(card, url, tree, snapshot);
  }, [card, url, tree, snapshot]);
}

export function VerdictMark({ verdict }: { verdict: Verdict }) {
  return (
    <span className={`dc-verdict s-${verdict.mark}`} data-verdict={verdict.mark}>
      {verdict.mark === "unknown" ? <Unknown /> : <Glyph state={verdict.mark} />}
      {verdict.word}
    </span>
  );
}

export function Checks({ checks }: { checks: readonly Check[] }) {
  if (!checks.length) return null;
  return (
    <span className="dc-checks">
      {checks.map(({ sign, word }) => (
        <span key={word} className="dc-check" data-sign={sign}>
          {sign === "plain" ? null : sign === "unknown" ? <Unknown /> : <Glyph state={SIGN[sign]} />}
          {word}
        </span>
      ))}
    </span>
  );
}

const CELLS = 16;

export function BehindLine({ behind, broken }: { behind: Behind; broken: boolean }) {
  const { name, done, total, open, holds, heldHere } = behind;
  const left = total === null ? 0 : Math.max(0, total - done);
  const cells = total !== null && total <= CELLS ? Array.from({ length: total }, (_, i) => (i < done ? "done" : i === done ? "here" : i <= done + heldHere ? "held" : "left")) : [];
  return (
    <span className="dc-behind">
      {holds ? <b className="dc-holds num">Holds up {holds}</b> : null}
      {name ? <span className="dc-line">{name}</span> : null}
      {cells.length ? (
        <span className="dc-cells" data-tone={broken ? "fail" : undefined} aria-hidden="true">
          {cells.map((c, i) => <i key={i} data-cell={c} />)}
        </span>
      ) : null}
      {name ? <span className="dc-left num">{total === null ? `${open} open` : `${left} ${left === 1 ? "issue" : "issues"} left`}</span> : null}
    </span>
  );
}

const FATE_ICON: Readonly<Record<Exclude<Fate, "main">, IconName>> = { hold: "pause", worker: "replyArrow", drop: "drop", dismiss: "dismiss" };

export function FateGlyph({ fate }: { fate: Fate }) {
  return (
    <span className="dc-fate" data-fate={fate} aria-hidden="true">
      {fate === "main" ? <Glyph state="pr-merged" /> : <Icon name={FATE_ICON[fate]} small />}
    </span>
  );
}

export interface Sent {
  key: string;
  what: string;
  fate: Fate;
  landed: boolean;
}

const SENT_WORD: Readonly<Record<Fate, [string, string]>> = {
  main: ["Merge sent", "Merged"],
  hold: ["Held", "Held"],
  worker: ["Back to worker", "Back to worker"],
  drop: ["Drop sent", "Dropped"],
  dismiss: ["Dismissed", "Dismissed"],
};

const TRAIL = 3;

export function sentWord(s: Pick<Sent, "fate" | "landed">): string {
  return SENT_WORD[s.fate][s.landed ? 1 : 0];
}

export interface Flight {
  x: number;
  y: number;
  scale: number;
  bar?: boolean;
}

export type Flights = Map<string, Flight>;

export const TAKEOFF = 1.5;

function fromBar(el: HTMLElement, end: DOMRect): Flight | null {
  const pane = el.closest(".pane");
  if (!pane) return null;
  const slot = pane.querySelector(":scope > .pane-bar > .pane-slot")?.getBoundingClientRect();
  if (!slot) return { x: end.left, y: pane.getBoundingClientRect().top - end.height, scale: 1 };
  const inset = end.left - el.parentElement!.getBoundingClientRect().left;
  return { x: slot.left + inset, y: slot.top + (slot.height - end.height) / 2, scale: 1 };
}

function fly(seen: Flight, to: HTMLElement, row: boolean): (() => void) | null {
  const end = to.getBoundingClientRect();
  if (still() || typeof to.animate !== "function" || !end.width) return null;
  const from = row && !seen.bar ? fromBar(to, end) : seen;
  if (!from) return null;
  const ghost = to.cloneNode(true) as HTMLElement;
  ghost.classList.add("dc-ghost");
  ghost.setAttribute("aria-hidden", "true");
  document.body.append(ghost);
  ghost.style.setProperty("--x", `${end.left}px`);
  ghost.style.setProperty("--y", `${end.top}px`);
  const flight = ghost.animate([{ transform: `translate(${from.x - end.left}px, ${from.y - end.top}px) scale(${from.scale})` }, { transform: "none" }], timing("slow"));
  to.animate([{ opacity: 0 }, { opacity: 0 }], timing("slow"));
  flight.onfinish = flight.oncancel = () => ghost.remove();
  return () => ghost.remove();
}

function TrailItem({ sent, flights, row }: { sent: Sent; flights: Flights; row: boolean }) {
  const el = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    const { key } = sent;
    const li = el.current!;
    let stop: (() => void) | null = null;
    let live = true;
    let flown = false;
    // The pane refits right after it lets go, so the landing spot is only final once this task ends.
    queueMicrotask(() => {
      if (!live) return;
      flown = true;
      const seen = flights.get(key);
      flights.delete(key);
      if (seen) stop = fly(seen, li, row);
    });
    return () => {
      live = false;
      stop?.();
      if (!flown || row) return;
      const at = li.getBoundingClientRect();
      if (at.width) flights.set(key, { x: at.left, y: at.top, scale: 1, bar: !!li.closest(".pane-bar") });
    };
  }, []);
  return (
    <li ref={el} className="dc-sent" data-fate={sent.fate} data-landed={sent.landed ? "" : undefined}>
      <FateGlyph fate={sent.fate} />
      <span>{sentWord(sent)}</span> <span className="dc-sent-what num">{sent.what}</span>
    </li>
  );
}

export function Trail({ sent, flights, row = false }: { sent: readonly Sent[]; flights: Flights; row?: boolean }) {
  if (!sent.length) return null;
  const older = sent.slice(0, -TRAIL);
  return (
    <ol className="dc-trail" aria-label="Your answers">
      {older.length ? <li className="dc-more num" title={older.map((s) => `${sentWord(s)} ${s.what}`).join(", ")}>+{older.length}<span className="sr"> earlier: {older.map((s) => `${sentWord(s)} ${s.what}`).join(", ")}</span></li> : null}
      {sent.slice(-TRAIL).map((s) => <TrailItem key={s.key} sent={s} flights={flights} row={row} />)}
    </ol>
  );
}
