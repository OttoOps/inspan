import { useId, useState, type FormEvent } from "react";
import { useWorkbenchValue } from "./context";
import type { PaneSpec } from "./registry";
import type { LayoutStore } from "./useLayoutStore";

function PaneToggle({ spec, onToggle }: { spec: PaneSpec; onToggle: (id: string) => void }) {
  const shown = useWorkbenchValue((c) => c.isShown(spec.id));
  const locked = useWorkbenchValue((c) => c.isShown(spec.id) && !c.canHide(spec.id));
  return (
    <button
      type="button"
      className="edit-toggle"
      aria-pressed={shown}
      disabled={locked}
      title={locked ? "The board keeps at least one pane" : shown ? `Hide ${spec.title}` : `Show ${spec.title}`}
      onClick={() => onToggle(spec.id)}
    >
      {spec.title}
    </button>
  );
}

function SaveForm({ layout, onClose }: { layout: LayoutStore; onClose: () => void }) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const errorId = useId();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    const failed = await layout.savePreset(name);
    setBusy(false);
    if (failed) setProblem(failed);
    else onClose();
  };

  return (
    <form className="edit-save" onSubmit={(e) => void submit(e)}>
      <input
        className="edit-input"
        aria-label="Preset name"
        placeholder="Preset name"
        maxLength={60}
        value={name}
        autoFocus
        aria-invalid={problem ? true : undefined}
        aria-describedby={problem ? errorId : undefined}
        onChange={(e) => {
          setName(e.target.value);
          setProblem(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onClose();
          }
        }}
      />
      <button type="submit" className="edit-btn is-primary" disabled={busy || name.trim() === ""}>
        Save
      </button>
      <button type="button" className="edit-btn" onClick={onClose}>
        Cancel
      </button>
      {problem ? (
        <p className="edit-problem" id={errorId} role="alert">
          {problem}
        </p>
      ) : null}
    </form>
  );
}

export function EditBar({ panes, dock = [], layout, onDone }: { panes: readonly PaneSpec[]; dock?: readonly PaneSpec[]; layout: LayoutStore; onDone: () => void }) {
  const [saving, setSaving] = useState(false);
  const presetId = useId();
  return (
    <div className="edit-bar" role="toolbar" aria-label="Edit layout">
      <div className="edit-row">
        <label className="edit-field" htmlFor={presetId}>
          <span className="edit-label">Presets</span>
          <select id={presetId} className="edit-select" value={layout.active} onChange={(e) => layout.apply(e.target.value)}>
            {layout.presets.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="edit-btn" aria-expanded={saving} onClick={() => setSaving((s) => !s)}>
          Save preset
        </button>
        <button type="button" className="edit-btn" onClick={layout.reset} disabled={!layout.resettable}>
          Reset
        </button>
        <div className="edit-panes" role="group" aria-label="Panes on the board">
          {panes.map((spec) => (
            <PaneToggle key={spec.id} spec={spec} onToggle={layout.toggle} />
          ))}
        </div>
        {dock.length ? (
          <div className="edit-panes edit-dock" role="group" aria-label="Dock panes from other views">
            <span className="edit-label">Dock</span>
            {dock.map((spec) => (
              <PaneToggle key={spec.id} spec={spec} onToggle={layout.toggle} />
            ))}
          </div>
        ) : null}
        <button type="button" className="edit-btn is-primary edit-done" onClick={onDone}>
          Done
        </button>
      </div>
      {layout.loadError ? (
        <div className="edit-save">
          <p className="edit-problem" role="alert">
            Reset waits for the saved layouts, which did not load: {layout.loadError}
          </p>
          <button type="button" className="edit-btn" onClick={layout.reload}>
            Try again
          </button>
        </div>
      ) : null}
      {saving ? <SaveForm layout={layout} onClose={() => setSaving(false)} /> : null}
    </div>
  );
}
