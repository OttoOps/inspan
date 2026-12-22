import { Icon, type IconName } from "./icons";
import "./peek.css";

export function Cue({ icon, word }: { icon: IconName; word: string }) {
  return (
    <span className="cue">
      <Icon name={icon} small />
      <span className="cue-w peek">{word}</span>
    </span>
  );
}
