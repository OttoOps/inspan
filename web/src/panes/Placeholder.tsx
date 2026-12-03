import type { PaneSummary } from "../layout/registry";

const SUMMARY: PaneSummary = { count: null, text: "Not on /v2 yet", urgency: null };

export function usePlaceholderSummary(): PaneSummary {
  return SUMMARY;
}

export function placeholderBody(what: string) {
  return function Placeholder() {
    return (
      <p className="pane-note">
        {what} are not on /v2 yet. The board at <a href="/">/</a> shows them.
      </p>
    );
  };
}
