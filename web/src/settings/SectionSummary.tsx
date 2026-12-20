import type { ReactNode } from "react";
import { Icon } from "../layout/icons";

interface Props {
  id: string;
  title: string;
  description: string;
  children: ReactNode;
}

export function SectionSummary({ id, title, description, children }: Props) {
  return (
    <summary className="conf-summary">
      <span className="conf-summary-name">
        <span id={id} role="heading" aria-level={4} tabIndex={-1}>{title}</span>
        {description && <span className="meta">{description}</span>}
      </span>
      <span className="conf-summary-value">{children}</span>
      <Icon name="chevron" />
    </summary>
  );
}
