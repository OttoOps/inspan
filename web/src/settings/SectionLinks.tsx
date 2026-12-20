import { createContext, useContext } from "react";
import type { Destination } from "./search";

export const SettingsJump = createContext<((destination: Destination) => void) | null>(null);

export function SettingLink({ label, to }: { label: string; to: Destination }) {
  const jump = useContext(SettingsJump);
  return jump ? <button className="linkish" type="button" onClick={() => jump(to)}>{label}</button> : null;
}

export function revealGroup(el: HTMLElement) {
  for (let group = el.closest("details"); group; group = group.parentElement?.closest("details") ?? null) {
    group.open = true;
  }
}

export function revealField(field: HTMLElement): HTMLElement {
  revealGroup(field);
  if (field.classList.contains("conf-choices")) return field.querySelector("input:checked") ?? field;
  if (field.classList.contains("conf-checks")) return field.querySelector("input") ?? field;
  return field;
}

interface Props {
  label: string;
  links: readonly (readonly [label: string, selector: string])[];
}

export function SectionLinks({ label, links }: Props) {
  return (
    <nav className="conf-jumps" aria-label={label}>
      {links.map(([text, selector]) => (
        <button
          key={selector}
          className="linkish"
          type="button"
          onClick={(e) => {
            const root = e.currentTarget.closest(".conf-panel, #settings-models");
            const target = root?.querySelector<HTMLElement>(selector);
            if (target) revealGroup(target);
            target?.focus({ preventScroll: true });
            target?.scrollIntoView?.({ block: "start" });
          }}
        >
          {text}
        </button>
      ))}
    </nav>
  );
}
