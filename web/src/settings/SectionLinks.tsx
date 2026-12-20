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
