import type { CSSProperties } from "react";
import type { ResolvedPalette } from "./roles";

function wireStyle(p: ResolvedPalette): CSSProperties {
  return {
    "--tw-canvas": p.canvas,
    "--tw-header": p.header,
    "--tw-surface": p.surface,
    "--tw-border": p.border,
    "--tw-text": p.text,
    "--tw-text-2": p["text-3"],
    "--tw-interrupt": p["interrupt-fill"],
    "--tw-active": p["active-fill"],
    "--tw-done": p["done-fill"],
    "--tw-blocker": p["blocker-fill"],
    "--tw-go": p.go,
  } as CSSProperties;
}

export function Wireframe({ palette }: { palette: ResolvedPalette }) {
  return (
    <span className="tp-wire" style={wireStyle(palette)} aria-hidden="true">
      <span className="tp-wire-head">
        <span className="tp-wire-go" />
      </span>
      <span className="tp-wire-body">
        <span className="tp-wire-card">
          <span className="tp-wire-line" />
          <span className="tp-wire-line is-short" />
        </span>
        <span className="tp-wire-marks">
          <span className="tp-wire-dot is-interrupt" />
          <span className="tp-wire-dot is-active" />
          <span className="tp-wire-dot is-done" />
          <span className="tp-wire-dot is-blocker" />
        </span>
      </span>
    </span>
  );
}

export function BoardPreview({ palette }: { palette: ResolvedPalette }) {
  return (
    <span className="tl-preview" style={wireStyle(palette)} aria-hidden="true">
      <span className="tl-bar"><span className="tp-wire-go" /></span>
      <span className="tl-board">
        <span className="tl-lane">
          <span className="tl-item is-alert" />
          <span className="tl-item is-working" />
        </span>
        <span className="tl-lane">
          <span className="tl-item is-done" />
          <span className="tl-item is-blocked" />
        </span>
      </span>
    </span>
  );
}
