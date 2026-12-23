import { useRef } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardKey } from "../api/board";
import { feedKey, type FeedGroup } from "./activity";
import type { useAskJump } from "./AskLink";
import { LaneKey } from "./HourLanes";
import type { HourLane, LaneItem, LaneKind } from "./lanes";
import { useInUse } from "./liveEdge";
import { usePaneMemory } from "./memory";
import { ThreadLink } from "./NeedsYou";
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
    const ends = [steps[0], steps.at(-1)];
    for (const key of [g.key, ...g.rows.map(feedKey), ...ends.map((s) => s?.key)]) if (key) told.add(key);
    const card = g.ticket ? requests.get(g.ticket) : undefined;
    if (card) asked.add(cardKey(card));
  }
  const shows = (kind: LaneKind, it: LaneItem) => {
    if (it.card) return asked.has(cardKey(it.card));
    return kind === "fail" ? it.row !== null && told.has(it.row) : it.told.some((key) => told.has(key));
  };
  return lanes.flatMap(({ kind, label, items }) => {
    const left = items.filter((it) => !shows(kind, it));
    return left.length ? [{ kind, word: label.toLowerCase(), items: left, more: left.length < items.length }] : [];
  });
}

const REFS = 3;
const NONE_FULL: readonly LaneKind[] = [];

interface UntoldProps {
  untold: readonly UntoldLane[];
  lanes: readonly HourLane[];
  jump: ReturnType<typeof useAskJump>;
}

export function Untold({ untold, lanes, jump }: UntoldProps) {
  const box = useRef<HTMLLIElement>(null);
  const [full, setFull] = usePaneMemory("activity:untold", NONE_FULL);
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
        <button key={id} type="button" className="num" title={title} data-ask={card.id} data-request-key={cardKey(card)} aria-label={`Answer ${text}`} aria-disabled={gone || undefined} onClick={(e) => (gone ? undefined : jump(card, e.currentTarget))}>
          {text}
        </button>
      );
    }
    return href ? (
      <ThreadLink key={id} className="num" href={href} label={`Open ${text}`} title={title}>
        {text}
      </ThreadLink>
    ) : (
      <span key={id} className="num" title={title}>
        {text}
      </span>
    );
  };
  return (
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
}
