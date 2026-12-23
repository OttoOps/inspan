import { useContext, useEffect, useId, useRef } from "react";
import { HapticsContext } from "../layout/haptics";
import { LEAVING, useLeaving } from "../layout/leaving";
import { Keys } from "./Keys";
import { setShortcutsOn, useShortcutsOn } from "./shortcuts";
import { VIEWS } from "./views";

export interface Shortcut {
  keys: string;
  does: string;
  single?: boolean;
}

export interface ShortcutGroup {
  goal: string;
  where?: string;
  rows: readonly Shortcut[];
}

export const GROUPS: readonly ShortcutGroup[] = [
  {
    goal: "Go somewhere",
    rows: [
      ...VIEWS.map((v) => ({ keys: `${v.digit}, g ${v.go}`, does: v.title, single: true })),
      { keys: "g t, g p", does: "Issues or PRs in progress", single: true },
      { keys: "/", does: "Search; Esc clears it", single: true },
      { keys: "f", does: "Only Needs you and the selected card, or back", single: true },
      { keys: "?", does: "This list", single: true },
    ],
  },
  {
    goal: "Answer a decision",
    where: "on a card",
    rows: [
      { keys: "1 to 9", does: "Focus that answer; Enter sends it", single: true },
      { keys: "r", does: "Reply", single: true },
    ],
  },
  {
    goal: "Start work or ask",
    rows: [
      { keys: "l", does: "Open Launch", single: true },
      { keys: "Ctrl+Enter", does: "Launch the issues you typed" },
      { keys: "a", does: "Open Ask", single: true },
      { keys: "Enter", does: "Send the question; Shift+Enter adds a line" },
      { keys: "Esc", does: "While dictating, cancel it; your text stays" },
    ],
  },
  {
    goal: "Move, open, back out",
    rows: [
      { keys: "j / k", does: "Next or previous card, row, group or graph issue", single: true },
      { keys: "Arrows", does: "Move between rows, tabs or graph issues" },
      { keys: "Home, End", does: "First or last row" },
      { keys: "Enter, Space", does: "Open the details, or fold the group" },
      { keys: "Shift+F10", does: "Actions for the focused card, row or graph issue" },
      { keys: "Esc", does: "One step back: details, Launch or Ask, focus, maximized pane, Edit layout, field to its list, graph selection, search" },
    ],
  },
  {
    goal: "Sort reports",
    where: "in Triage",
    rows: [
      { keys: "s, e, u", does: "Launch, dismiss, undo", single: true },
      { keys: "x", does: "Select or unselect", single: true },
    ],
  },
  {
    goal: "Pick issues",
    where: "in the graph",
    rows: [
      { keys: "x", does: "Select or unselect", single: true },
      { keys: "Shift+x", does: "Add its lane, from the last pick", single: true },
      { keys: "Ctrl or Cmd+click", does: "Select or unselect" },
      { keys: "Shift+click", does: "Add its lane, from the last pick" },
    ],
  },
  {
    goal: "Arrange the board",
    rows: [
      { keys: "g i, g s, g r", does: "Group issues by initiative, state or repository", single: true },
      { keys: "[", does: "Fold or open the Workspace sidebar", single: true },
      { keys: "Arrows", does: "On a divider, resize; Shift goes further, Home and End all the way, Enter resets" },
      { keys: "t", does: "Dark, system or light", single: true },
      { keys: "Shift+T", does: "Pick a theme; arrows preview, Enter applies, Esc cancels", single: true },
      { keys: "Shift+D", does: "Describe a theme change to an agent; Enter asks", single: true },
    ],
  },
];

export function ShortcutsDialog({ open, onClose, phone }: { open: boolean; onClose: () => void; phone?: boolean }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const on = useShortcutsOn();
  const haptics = useContext(HapticsContext);
  const heading = useId();

  const leaving = useLeaving(open, dialog);

  useEffect(() => {
    if (open) dialog.current?.querySelector<HTMLInputElement>(".keys-switch input")?.focus();
  }, [open]);

  return (
    <dialog
      ref={dialog}
      className="keys-dlg"
      aria-labelledby={heading}
      onClose={(e) => {
        if (!e.currentTarget.open) onClose();
      }}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") e.stopPropagation();
      }}
      {...(leaving ? LEAVING : null)}
    >
      <header className="keys-top">
        <h2 id={heading}>Keyboard shortcuts</h2>
        <label className="keys-switch">
          <input type="checkbox" checked={on} onChange={(e) => setShortcutsOn(e.target.checked)} /> Single-key shortcuts
        </label>
        <button type="button" className="pbtn" onClick={onClose}>
          Close
        </button>
      </header>
      {on ? null : <p className="keys-off">Off: the crossed-out keys do nothing.</p>}
      <div className="keys-groups">
        {phone ? (
          <section className="keys-group" aria-labelledby={heading + "-touch"}>
            <h3 id={heading + "-touch"}>Touch gestures</h3>
            <dl>
              <div className="keys-row"><dt>Change views</dt><dd>Swipe across the middle. Over a Triage report, use two fingers together.</dd></div>
              <div className="keys-row"><dt>Triage a report</dt><dd>Drag left to dismiss or restore. Drag right to launch when available.</dd></div>
              <div className="keys-row"><dt>Release</dt><dd>Drag halfway until the color fills in, then release. Drag back to cancel or flick to act sooner.</dd></div>
              <div className="keys-row"><dt>Undo</dt><dd>Tap Undo above the tabs before the countdown ends.</dd></div>
              <div className="keys-row"><dt>Close a sheet</dt><dd>Tap the handle or pull it down.</dd></div>
            </dl>
            {haptics && (
              <label className="keys-switch">
                <input type="checkbox" checked={!!haptics.play} onChange={(e) => haptics.setEnabled(e.target.checked)} /> Haptic feedback
              </label>
            )}
          </section>
        ) : null}
        {GROUPS.map((g, n) => (
          <section className="keys-group" key={g.goal} aria-labelledby={`${heading}-${n}`}>
            <h3 id={`${heading}-${n}`}>
              {g.goal} {g.where ? <span>{g.where}</span> : null}
            </h3>
            <dl>
              {g.rows.map((r) => (
                <div className="keys-row" key={`${r.keys} ${r.does}`} data-off={r.single && !on ? "" : undefined}>
                  <dt>
                    <Keys of={r.keys} />
                  </dt>
                  <dd>{r.does}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </dialog>
  );
}
