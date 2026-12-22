import { Mark, type MarkState } from "./Mark";
import { minsText } from "./tickets";

export function ProjectStatus({ x }: { x: { mark: MarkState; word: string; silent: number | null } }) {
  return (
    <span className="mark-line">
      <Mark state={x.mark} word={x.word} />
      {x.silent !== null ? <span className="mark-for num">{` ${minsText(x.silent)}`}</span> : null}
    </span>
  );
}
