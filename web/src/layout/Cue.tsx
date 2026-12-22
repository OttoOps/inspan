import { Icon, type IconName } from "./icons";
import "./peek.css";

export function Cue({ icon, word, rest = false }: { icon: IconName; word: string; rest?: boolean }) {
  return (
    <span className="cue" data-rest={rest ? "" : undefined}>
      <Icon name={icon} small />
      <span className={rest ? "cue-w" : "cue-w peek"}>{word}</span>
    </span>
  );
}
