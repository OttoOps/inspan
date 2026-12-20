import type { ReactNode } from "react";
import type { ActiveTheme } from "../api/generated/ActiveTheme";
import { Icon } from "../layout/icons";
import { currentModes, entryModes, MODES, type Mode, type PickTarget, type ThemeEntry } from "./picker";
import { BoardPreview, Wireframe } from "./Wireframe";

const MODE_WORD: Record<Mode, string> = { light: "Light", dark: "Dark" };

interface Props {
  entry: ThemeEntry;
  active: ActiveTheme;
  target: PickTarget;
  group?: string;
  feedback: ReactNode;
  children: ReactNode;
}

export function ThemeRow({ entry, active, target, group, feedback, children }: Props) {
  const now = currentModes(active, entry.key);
  const modes = entryModes(entry);
  const generated = MODES.find((m) => !modes.includes(m) && (target === "both" || m === target));
  const name = (
    <span className="tl-text">
      <span className="tl-name">
        {entry.name}
        {entry.detail && <span className="tp-detail">{entry.group === "default" ? `Follows layout (${entry.detail})` : entry.detail}</span>}
      </span>
      <span className="tl-tags">
        <span className={group && modes.length === 2 ? "sr" : "tl-tag"}>
          {modes.length === 2 ? "Light and dark" : MODE_WORD[modes[0]!]}
        </span>
        {generated && <span className="tl-derived">Generated {generated} colors</span>}
        {now.length > 0 && (
          <span className="tl-tag is-current">
            <Icon name="clear" small />
            {now.length === 2 ? "Current" : `Current for ${now[0]} mode`}
          </span>
        )}
      </span>
    </span>
  );
  if (!group) {
    const preview = target === "both" ? (entry.file?.appearance ?? "dark") : target;
    return (
      <li className="tl-row" data-theme-key={entry.key} data-current={now.length ? "" : undefined}>
        <Wireframe palette={entry.theme[preview]} />
        {name}
        {children}
        {feedback}
      </li>
    );
  }

  const scope = target === "both" ? "Both modes" : `${MODE_WORD[target]} mode`;
  return (
    <li data-theme-key={entry.key} data-current={now.length ? "" : undefined}>
      <details
        className="tl-choice"
        name={group}
        onToggle={({ currentTarget }) => {
          if (currentTarget.open && document.activeElement === currentTarget.firstElementChild) {
            currentTarget.scrollIntoView?.({ block: "nearest" });
          }
        }}
      >
        <summary>
          <span className="tl-samples" aria-hidden="true">
            {MODES.map((m) => (
              <span key={m}>
                <BoardPreview palette={entry.theme[m]} />
                <span>{MODE_WORD[m]}</span>
              </span>
            ))}
          </span>
          {name}
          <Icon name="chevron" />
        </summary>
        <div className="tl-actions" role="group" aria-label={`${entry.name} · ${scope} for everyone`}>
          <span className="meta">{scope} for everyone</span>
          {children}
        </div>
      </details>
      {feedback}
    </li>
  );
}
