import { useEffect, useId, useRef } from "react";
import { setShortcutsOn, useShortcutsOn } from "./shortcuts";
import { VIEWS } from "./views";

const DIGITS = `${VIEWS[0]?.digit ?? ""} to ${VIEWS[VIEWS.length - 1]?.digit ?? ""}`;
const TITLES = VIEWS.map((v) => v.title).join(", ");

export const KEYS: readonly (readonly [string, string])[] = [
  ["j / k", "Next or previous card, row, group header or graph issue"],
  [DIGITS, TITLES],
  [VIEWS.map((v) => `g ${v.go}`).join(", "), `Go to ${TITLES}`],
  ["g t, g p", "Go to Issues in progress, PRs in progress"],
  ["g i, g s, g r", "Group Issues in progress by initiative, state or repository"],
  ["Arrows", "Move between rows, view tabs, other tabs or graph issues once one has focus"],
  ["Home, End", "First or last row of the focused list"],
  ["Arrows on a divider", "Resize the panes beside it; Shift moves further, Home and End go all the way, Enter resets"],
  ["l", "Open Launch"],
  ["a", "Open Ask"],
  ["t", "Switch the mode: dark, system or light"],
  ["Shift+T", "Pick a theme; arrows preview, Enter applies, Esc cancels"],
  ["Shift+D", "Describe a theme change for an agent; Enter asks"],
  ["f", "Focus on Needs you and the selected card's details, or go back"],
  ["[", "Fold the Workspace sidebar to icons, or open it again"],
  ["/", "Focus search; Esc clears it"],
  ["r", "Reply to the focused card"],
  ["1 to 9 on a card", "Focus that answer; Enter sends it"],
  ["Enter, Space", "Open the focused card's or row's details, or fold the focused group"],
  ["Shift+F10", "Actions for the focused card, row or graph issue"],
  ["Ctrl or Cmd+click, Shift+click", "Add a graph issue to the selection or take it out, or add the issues of its lane from the last one picked"],
  ["x, Shift+x on a graph issue", "Select or unselect the focused graph issue, or add the issues of its lane from the last one picked"],
  ["s, e, u in Triage", "Launch the chosen report, dismiss it, or undo"],
  ["x in Triage", "Select or unselect the chosen report"],
  ["Ctrl+Enter in Launch", "Launch the issues you typed"],
  ["Enter in Ask", "Ask; Shift+Enter adds a line"],
  ["Esc", "Close details, Launch or Ask, leave focus, restore a maximized pane, leave Edit layout, go from a field back to its list, clear the graph's selection, then clear search"],
  ["Esc while dictating", "Cancel the dictation; your text stays"],
  ["?", "This list"],
];

export function ShortcutsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const on = useShortcutsOn();
  const heading = useId();

  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (open && !d.open) {
      if (typeof d.showModal === "function") d.showModal();
      else d.setAttribute("open", "");
      d.querySelector<HTMLInputElement>(".keys-switch input")?.focus();
    } else if (!open && d.open) {
      if (typeof d.close === "function") d.close();
      else d.removeAttribute("open");
    }
  }, [open]);

  return (
    <dialog
      ref={dialog}
      className="keys-dlg"
      aria-labelledby={heading}
      onClose={onClose}
      onKeyDown={(e) => {
        if (e.key === "Escape") e.stopPropagation();
      }}
    >
      <h2 id={heading}>Keyboard shortcuts</h2>
      <dl>
        {KEYS.map(([key, what]) => (
          <div className="keys-row" key={key}>
            <dt>{key}</dt>
            <dd>{what}</dd>
          </div>
        ))}
      </dl>
      <div className="keys-foot">
        <label className="keys-switch">
          <input type="checkbox" checked={on} onChange={(e) => setShortcutsOn(e.target.checked)} /> Single-key shortcuts
        </label>
        <button type="button" className="pbtn" onClick={onClose}>
          Close
        </button>
      </div>
    </dialog>
  );
}
