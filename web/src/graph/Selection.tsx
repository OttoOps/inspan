import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import type { BulkAsk, BulkShown } from "./select";

export type SelField = "track" | "priority";

export interface SelBarProps {
  count: number;
  selecting: boolean;
  busy: boolean;
  canOptIn: boolean;
  canEdit: boolean;
  launchCount: number;
  tracks: readonly string[];
  field: { field: SelField; n: number } | null;
  onField: (f: SelField | null) => void;
  onRun: (ask: BulkAsk) => void;
  onDone: () => void;
  onClear: () => void;
}

const stopEsc = (e: KeyboardEvent<HTMLElement>, close: () => void) => {
  if (e.key !== "Escape") return;
  e.preventDefault();
  e.stopPropagation();
  close();
};

export function SelBar({ count, selecting, busy, canOptIn, canEdit, launchCount, tracks, field, onField, onRun, onDone, onClear }: SelBarProps) {
  const uid = useId();
  const input = useRef<HTMLInputElement & HTMLSelectElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const back = useRef<SelField | null>(null);
  const [track, setTrack] = useState("");
  const [prio, setPrio] = useState("");
  const none = count === 0;
  const off = busy || none;
  const n = `${count} selected ${count === 1 ? "issue" : "issues"}`;

  useEffect(() => {
    if (field) {
      back.current = field.field;
      input.current?.focus();
      return;
    }
    const was = back.current;
    back.current = null;
    if (was && (!document.activeElement || document.activeElement === document.body)) bar.current?.querySelector<HTMLElement>(`[data-act="${was}"]`)?.focus();
  }, [field]);

  const once = { onKeyDown: (e: KeyboardEvent<HTMLElement>) => e.repeat && e.preventDefault() };
  const act = (label: string, name: string, ask: BulkAsk | (() => void), disabled = off, id?: SelField) => (
    <button
      type="button"
      data-act={id}
      className="ni-btn"
      data-quiet=""
      aria-label={name}
      aria-disabled={disabled || undefined}
      {...(typeof ask !== "function" && ask.action === "launch" ? once : null)}
      onClick={() => {
        if (disabled) return;
        if (typeof ask === "function") ask();
        else onRun(ask);
      }}
    >
      {label}
    </button>
  );
  const close = () => onField(null);

  return (
    <div ref={bar} className="gsel" role="group" aria-label="Selected issues">
      <span className="gsel-n">{none ? "Click or tap issues to select them" : `${count} selected`}</span>
      {field?.field === "track" ? (
        <form
          className="gsel-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (off) return;
            onRun({ action: "setTrack", track: track.trim() || null });
            close();
          }}
          onKeyDown={(e) => stopEsc(e, close)}
        >
          <datalist id={`${uid}-tracks`}>
            {tracks.map((t) => (
              <option key={t} value={t} />
            ))}
          </datalist>
          <input ref={input} type="text" aria-label={`Track for ${n}`} placeholder="track slug, empty clears" list={`${uid}-tracks`} autoComplete="off" value={track} onChange={(e) => setTrack(e.target.value)} />
          <button type="submit" className="ni-btn" aria-disabled={off || undefined}>
            {track.trim() ? "Set track" : "Clear track"}
          </button>
          <button type="button" className="ni-btn" data-quiet="" onClick={close}>
            Cancel
          </button>
        </form>
      ) : field?.field === "priority" ? (
        <form
          className="gsel-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (off) return;
            onRun({ action: "setPriority", priority: prio || null });
            close();
          }}
          onKeyDown={(e) => stopEsc(e, close)}
        >
          <select ref={input} aria-label={`Priority for ${n}`} value={prio} onChange={(e) => setPrio(e.target.value)}>
            <option value="">None</option>
            <option value="high">high</option>
            <option value="medium">medium</option>
            <option value="low">low</option>
          </select>
          <button type="submit" className="ni-btn" aria-disabled={off || undefined}>
            {prio ? "Set priority" : "Clear priority"}
          </button>
          <button type="button" className="ni-btn" data-quiet="" onClick={close}>
            Cancel
          </button>
        </form>
      ) : (
        <span className="gsel-acts">
          {canOptIn ? act("Add to flow", `Add ${n} to the flow`, { action: "addToFlow" }) : null}
          {canOptIn ? act("Remove from flow", `Remove ${n} from the flow`, { action: "removeFromFlow" }) : null}
          {canEdit ? act("Set track…", `Set the track on ${n}`, () => onField("track"), off, "track") : null}
          {canEdit ? act("Set priority…", `Set the priority on ${n}`, () => onField("priority"), off, "priority") : null}
          {act(launchCount && launchCount !== count ? `Launch ${launchCount} now` : "Launch now", `Launch ${launchCount} of the ${n} now`, { action: "launch" }, off || !launchCount)}
        </span>
      )}
      <span className="gsel-end">
        {none ? null : (
          <button type="button" className="ni-btn" data-quiet="" onClick={onClear}>
            Clear selection
          </button>
        )}
        {selecting ? (
          <button type="button" className="ni-btn" data-quiet="" onClick={onDone}>
            Done
          </button>
        ) : null}
      </span>
    </div>
  );
}

export function BulkResult({ shown, onSelectFailed, onClose }: { shown: BulkShown; onSelectFailed: () => void; onClose: () => void }) {
  const err = "err" in shown;
  return (
    <div className="gsync-res gbulk-res" data-tone={err || !shown.ok ? "err" : "ok"} role="status">
      <div className="gsync-head">
        <span className="gsync-msg">{err ? `Could not apply the change: ${shown.err}` : shown.text}</span>
        <span className="gsel-acts">
          {!err && shown.failed.length ? (
            <button type="button" className="ni-btn" data-quiet="" onClick={onSelectFailed}>
              Select failed
            </button>
          ) : null}
          <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
            Close
          </button>
        </span>
      </div>
      {!err && shown.failed.length ? (
        <ul>
          {shown.failed.map((f) => (
            <li key={f.id} data-issue={f.id}>{`${f.name}: ${f.error}`}</li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
