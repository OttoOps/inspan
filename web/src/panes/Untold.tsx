import { useRef, useState } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardKey } from "../api/board";
import { feedKey, type FeedGroup } from "./activity";
import type { useAskJump } from "./AskLink";
import { LaneKey } from "./HourLanes";
import type { HourLane, LaneItem, LaneKind } from "./lanes";
import { useInUse } from "./liveEdge";
import type { StoryRowMeta } from "./story";

export interface UntoldLane {
  kind: LaneKind;
  word: string;
  items: readonly LaneItem[];
  more: boolean;
}

export function untoldOf(lanes: readonly HourLane[], recent: readonly FeedGroup[], rows: ReadonlyMap<string, StoryRowMeta>, requests: ReadonlyMap<string, PlacedCard | undefined>): UntoldLane[] {
  const told = new Set<string>();
  const asked = new Set<string>();
  for (const g of recent) {
    const steps = rows.get(g.key)?.steps ?? [];
    for (const key of [g.key, ...g.rows.map(feedKey), steps[0]?.key, steps.at(-1)?.key]) if (key) told.add(key);
    const card = g.ticket ? requests.get(g.ticket) : undefined;
    if (card) asked.add(cardKey(card));
  }
  const shows = (kind: LaneKind, it: LaneItem) => {
    if (it.card) return asked.has(cardKey(it.card));
    return kind === "done" ? it.told.some((key) => told.has(key)) : it.row !== null && told.has(it.row);
  };
  return lanes.flatMap(({ kind, label, items }) => {
    const left = items.filter((it) => !shows(kind, it));
    return left.length ? [{ kind, word: label.toLowerCase(), items: left, more: left.length < items.length }] : [];
  });
}

const REFS = 3;

interface UntoldProps {
  untold: readonly UntoldLane[];
  lanes: readonly HourLane[];
  alone?: boolean;
  jump: ReturnType<typeof useAskJump>;
}

export function Untold({ untold, lanes, alone = false, jump }: UntoldProps) {
  const box = useRef<HTMLLIElement>(null);
  const [full, setFull] = useState<readonly LaneKind[]>([]);
  const inUse = useInUse(() => box.current);
  const held = useRef(untold);
  if (!inUse) held.current = untold;
  if (!held.current.length) return null;
  const open = new Set(lanes.flatMap((l) => l.items.map((it) => it.id)));
  const refOf = (it: LaneItem) => {
    const { id, card, href, title } = it;
    const text = it.ref || title;
    if (card) {
      const gone = !open.has(id);
      return (
        <button key={id} type="button" className="num" title={title} aria-label={`Answer ${text}`} aria-disabled={gone || undefined} onClick={(e) => (gone ? undefined : jump(card, e.currentTarget))}>
          {text}
        </button>
      );
    }
    return href ? (
      <a key={id} className="num" href={href} target="_blank" rel="noopener noreferrer" title={title}>
        {text}
      </a>
    ) : (
      <span key={id} className="num" title={title}>
        {text}
      </span>
    );
  };
  const line = (
    <li ref={box} className="af-also" data-key="af-also">
      {held.current.map(({ kind, word, items, more }) => {
        const all = full.includes(kind);
        const rest = items.length - REFS;
        return (
          <span key={kind} className="af-also-k" data-kind={kind}>
            <LaneKey kind={kind} />
            <b className="num">{`${items.length} ${more ? "more " : ""}${word}`}</b>
            {(all ? items : items.slice(0, REFS)).map(refOf)}
            {rest > 0 ? (
              <button
                type="button"
                className="num"
                aria-expanded={all}
                aria-label={all ? `Show fewer ${word}` : `Show ${rest} more ${word}`}
                onClick={() => setFull(all ? full.filter((k) => k !== kind) : [...full, kind])}
              >
                {all ? "Less" : `+${rest}`}
              </button>
            ) : null}
          </span>
        );
      })}
    </li>
  );
  return alone ? <ul className="af-list" aria-label="Last hour, no updates">{line}</ul> : line;
}
