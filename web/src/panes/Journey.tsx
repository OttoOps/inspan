import type { ReactNode } from "react";
import { Icon } from "../layout/icons";
import { LANDED, STAGES, stageWord } from "./journey";
import { Mark, type MarkState } from "./Mark";
import "./journey.css";

export function Journey({ at, tone }: { at: number; tone: MarkState }) {
  return (
    <span className={`jr s-${tone}`} data-at={at} data-landed={at >= LANDED ? "" : undefined} title={`${stageWord(at)}: ${STAGES.join(" › ")}`}>
      {STAGES.map((s, i) => (
        <i key={s} data-on={i < at ? "past" : i === at ? "now" : undefined} />
      ))}
      <span className="sr">{at >= LANDED ? "past every stage" : `${stageWord(at)} stage, ${at + 1} of ${LANDED}`}</span>
    </span>
  );
}

export function StoryToggle({ open, id, name, onToggle, className }: { open: boolean; id: string; name: string; onToggle: () => void; className: string }) {
  return (
    <button type="button" className={`story-btn ${className}`} aria-expanded={open} aria-controls={id} aria-label={`${open ? "Fold" : "Unfold"} ${name}`} onClick={onToggle}>
      <Icon name="chevron" small />
    </button>
  );
}

export function Story({ id, open, children }: { id: string; open: boolean; children: ReactNode }) {
  return (
    <div id={id} className="story" data-story={open ? "open" : "shut"} inert={!open}>
      <div className="story-in">
        <dl className="story-facts">{children}</dl>
      </div>
    </div>
  );
}

export function Fact({ name, children, wide }: { name: string; children: ReactNode; wide?: boolean }) {
  return (
    <div className="story-fact" data-wide={wide ? "" : undefined}>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </div>
  );
}

export function Checks({ list }: { list: readonly (readonly [MarkState, string])[] }) {
  return (
    <>
      {list.map(([state, word]) => (
        <Mark key={word} state={state} word={word} />
      ))}
    </>
  );
}
