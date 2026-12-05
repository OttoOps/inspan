import { useEffect, useId, useRef } from "react";
import { setShortcutsOn, useShortcutsOn } from "./shortcuts";

const KEYS: readonly (readonly [string, string])[] = [
  ["1 to 4", "Dispatch, New issues, Queue & graph, Activity & Settled"],
  ["g d, g n, g q, g a", "Go to Dispatch, New issues, Queue & graph, Activity & Settled"],
  ["/", "Focus search; Esc clears it"],
  ["j / k", "Next or previous card, row or graph issue"],
  ["Shift+F10", "Actions for the focused New issues or Flow queue row, or graph issue"],
  ["Enter, Space", "Open the focused card's or row's details, or fold the focused group"],
  ["Esc", "Close details, restore a maximized pane, leave Edit layout, then clear search"],
  ["[", "Fold the Workspace sidebar to icons, or open it again"],
  ["l", "Launch tickets"],
  ["a", "Ask your agent"],
  ["t", "Switch the theme"],
  ["d", "Compact or comfortable rows"],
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
      <p className="keys-note">
        Settings and its keys are on the <a href="/">full board</a>.
      </p>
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
