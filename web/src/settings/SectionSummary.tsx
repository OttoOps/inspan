import type { ReactNode, Ref } from "react";
import { Icon } from "../layout/icons";

interface Props {
  id: string;
  title: string;
  description?: string;
  ref?: Ref<HTMLElement>;
  children: ReactNode;
}

export function SectionSummary({ id, title, description, children, ref }: Props) {
  return (
    <summary className="conf-summary" ref={ref}>
      <span className="conf-summary-name">
        <span id={id} role="heading" aria-level={4} tabIndex={-1}>{title}</span>
        {description && <span className="meta">{description}</span>}
      </span>
      <span className="conf-summary-value">{children}</span>
      <Icon name="chevron" />
    </summary>
  );
}
