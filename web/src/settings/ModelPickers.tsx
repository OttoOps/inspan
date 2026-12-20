import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { ModelSlot } from "../api/board";
import { useBoard, useBoardStore } from "../store/react";
import {
  asModelsData,
  BLANK_FORM,
  canClear,
  currentLine,
  formValid,
  latestModels,
  modelsErrors,
  overrideLines,
  PICKERS,
  savedSaid,
  savePayload,
  SLOTS,
  syncForm,
  type ModelsData,
  type Overlay,
  type PickerForm,
  type PickerMode,
} from "./models";
import { stashTake, useAuthStash } from "./stash";
import { LaunchOverrides } from "./LaunchOverrides";
import { LineText, PickerFields } from "./PickerFields";
import { SectionLinks } from "./SectionLinks";
import { SectionSummary } from "./SectionSummary";
import { useCompactModels } from "./phone";
import "./models.css";

export interface ModelPickersProps {
  focus: ModelSlot | null;
  opened?: number;
  askHeld: boolean;
  onEditState?: (slot: ModelSlot, dirty: boolean, busy: boolean) => void;
  onOverrideChange?: (dirty: boolean) => void;
  onAskSaving?: () => void;
  onAskSaved?: () => void | Promise<void>;
  keep?: boolean;
  full?: boolean;
}

export function ModelPickers({ focus, opened = 0, askHeld, onEditState, onOverrideChange, onAskSaving, onAskSaved, keep = false, full = true }: ModelPickersProps) {
  const store = useBoardStore();
  const compact = useCompactModels();
  const snap = useBoard((s) => s.models);
  const [overlay, setOverlay] = useState<Overlay | null>(null);
  const [said, setSaid] = useState("");
  const overrides = useRef<HTMLDetailsElement>(null);
  const data = latestModels(snap.data, snap.at, overlay);
  const refreshErr = snap.error ? `Could not refresh models: ${snap.error.message}` : null;
  const errs = modelsErrors(data, refreshErr);

  const revealOverrides = (target?: string) => {
    const box = overrides.current;
    if (!box) return;
    box.open = true;
    const match = [...box.querySelectorAll<HTMLButtonElement>(".md-pair:enabled")].find((row) => row.dataset.target === target);
    const el = match ?? box.querySelector("summary");
    el?.focus({ preventScroll: true });
    el?.scrollIntoView?.({ block: "center" });
  };

  useEffect(() => {
    void store.refreshModels();
  }, [store, opened]);

  const applied = useCallback(
    (reply: unknown): ModelsData | null => {
      const d = asModelsData(reply);
      const usable = d && SLOTS.some((s) => d[s] && typeof d[s] === "object") ? d : null;
      if (usable) {
        setOverlay({ data: usable, base: store.getState().models.at });
        store.acceptModels(usable);
      }
      void store.refreshModels();
      return usable;
    },
    [store],
  );

  return (
    <>
      <p className="sr" role="status">
        {said}
      </p>
      {errs ? <p className="md-msg bad">{errs}</p> : null}
      {(!compact || !full) && (
        <SectionLinks
          label="Jump to launch settings"
          links={[
            ...(!compact ? [
              ["Ticket", '[data-picker="ticket"] h4'],
              ["Worker", '[data-picker="worker"] h4'],
              ["Ask", '[data-picker="ask"] h4'],
            ] as const : []),
            ...(full ? [["Launch permissions", '[data-conf="board.runtimeMode"]'] as const] : [["This browser", "#settings-browser-h"] as const, ["Themes", "#settings-themes-h"] as const]),
          ]}
        />
      )}
      {full && <LaunchOverrides key={opened} onDirtyChange={onOverrideChange} container={overrides} data={data} keep={keep} applied={applied} />}
      {SLOTS.map((slot) => (
        <PickerSection
          key={slot}
          slot={slot}
          compact={compact}
          data={data}
          revealOverrides={full && data?.launchOverrides ? revealOverrides : null}
          focus={focus === slot}
          opened={opened}
          held={slot === "ask" && askHeld}
          keep={keep}
          applied={applied}
          announce={setSaid}
          onEditState={onEditState}
          {...(slot === "ask" ? { onSaving: onAskSaving, onSaved: onAskSaved } : {})}
        />
      ))}
    </>
  );
}

interface SectionProps {
  compact: boolean;
  slot: ModelSlot;
  data: ModelsData | null;
  revealOverrides: ((target?: string) => void) | null;
  focus: boolean;
  opened: number;
  held: boolean;
  keep: boolean;
  applied: (reply: unknown) => ModelsData | null;
  announce: (text: string) => void;
  onEditState: ModelPickersProps["onEditState"];
  onSaving?: (() => void) | undefined;
  onSaved?: (() => void | Promise<void>) | undefined;
}

interface SectionState {
  seen: ModelsData | null;
  form: PickerForm;
  dirty: boolean;
}

type Tone = "" | "good" | "bad";

function errText(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function restored(slot: ModelSlot, data: ModelsData | null): SectionState | null {
  const back = stashTake<{ form: PickerForm }>(`models:${slot}`);
  if (!back?.form || typeof back.form !== "object") return null;
  const form = { ...BLANK_FORM, ...back.form };
  return { seen: data, form: data ? syncForm(data, slot, form, true) : form, dirty: true };
}

function PickerSection({ slot, compact, data, revealOverrides, focus, opened, held, keep, applied, announce, onEditState, onSaving, onSaved }: SectionProps) {
  const store = useBoardStore();
  const p = PICKERS[slot];
  const ids = useId();
  const id = (part: string) => `${ids}-${part}`;
  const [back] = useState(() => restored(slot, data));
  const [st, setSt] = useState<SectionState>(() => back ?? { seen: data, form: data ? syncForm(data, slot, BLANK_FORM, false) : BLANK_FORM, dirty: false });
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ text: string; tone: Tone }>({ text: back ? "Unsaved. Kept from before you signed in." : "", tone: "" });
  const modeBtns = useRef<Record<PickerMode, HTMLButtonElement | null>>({ model: null, pool: null });

  const [seenOpen, setSeenOpen] = useState(opened);
  let cur = st;
  if (seenOpen !== opened) {
    setSeenOpen(opened);
    cur = { seen: data, form: data ? syncForm(data, slot, BLANK_FORM, false) : st.form, dirty: false };
    setSt(cur);
    setMsg({ text: "", tone: "" });
  } else if (data && st.seen !== data) {
    cur = { seen: data, form: syncForm(data, slot, st.form, st.dirty), dirty: st.dirty };
    setSt(cur);
  }
  const { form } = cur;
  useLayoutEffect(() => {
    onEditState?.(slot, cur.dirty, busy);
  }, [slot, cur.dirty, busy, onEditState]);
  useAuthStash(`models:${slot}`, () => (keep && cur.dirty ? { form: cur.form } : null));

  const fold = useRef<HTMLDetailsElement>(null);
  const modeNow = useRef(form.mode);
  modeNow.current = form.mode;
  useEffect(() => {
    if (!focus) return;
    let live = true;
    queueMicrotask(() => {
      if (live) modeBtns.current[modeNow.current]?.focus();
    });
    return () => {
      live = false;
    };
  }, [focus, opened]);

  const edit = (next: (f: PickerForm) => PickerForm) => {
    if (msg.tone === "good") setMsg({ text: "", tone: "" });
    setSt((s) => ({ ...s, form: next(s.form), dirty: true }));
  };
  const settled = (sent: string) => setSt((s) => (JSON.stringify(savePayload(s.form)) === sent ? { ...s, dirty: false } : s));
  const saveOff = !data || busy || held || !formValid(data, form);
  const clearOff = !data || busy || !canClear(data, slot);
  const line = data ? currentLine(data, slot) : null;
  const ovrs = !revealOverrides && p.overrides ? overrideLines(data, p.overrides) : [];
  const exceptions = !revealOverrides || slot === "ask" ? [] : data?.launchOverrides?.targets.filter((t) =>
    !t.missing && (t[slot].saved || (t.kind === "repo" && t[slot].checkedIn))
  ) ?? [];

  useLayoutEffect(() => {
    if (fold.current) fold.current.open = focus;
  }, [compact, focus, opened]);
  useLayoutEffect(() => {
    const row = fold.current;
    if (!row || row.open || row.closest("dialog")?.querySelector(".md-fold[open]")) return;
    if (cur.dirty || line?.bad || msg.tone === "bad") row.open = true;
  }, [compact, cur.dirty, line?.bad, msg.tone]);

  async function save() {
    if (saveOff) return;
    setBusy(true);
    onSaving?.();
    setMsg({ text: "Saving...", tone: "" });
    const body = savePayload(form);
    try {
      const reply = await store.settings.putModel(slot, body);
      settled(JSON.stringify(body));
      const d = applied(reply);
      setMsg({ text: "Saved.", tone: "good" });
      announce(savedSaid(slot, d, "saved"));
    } catch (e) {
      setMsg({ text: errText(e), tone: "bad" });
    } finally {
      setBusy(false);
      if (onSaved) await Promise.resolve().then(onSaved).catch(() => undefined);
    }
  }

  async function clear() {
    if (clearOff) return;
    setBusy(true);
    setMsg({ text: "Clearing...", tone: "" });
    const before = JSON.stringify(savePayload(form));
    try {
      const reply = await store.settings.clearModel("worker");
      settled(before);
      const d = applied(reply);
      setMsg({ text: "Cleared.", tone: "good" });
      announce(savedSaid(slot, d, "cleared"));
    } catch (e) {
      setMsg({ text: errText(e), tone: "bad" });
    } finally {
      setBusy(false);
    }
  }

  const editor = (
    <div className="md-editor">
      {compact ? <p className="meta">{PURPOSE[slot]}</p> : (
        <div className="md-sec-h">
          <div className="md-title">
            <h4 id={id("h")} tabIndex={-1}>{p.title}</h4>
            {cur.dirty && !busy && <span className="md-pending">Unsaved</span>}
          </div>
          <p className="meta">{PURPOSE[slot]}</p>
        </div>
      )}
      <PickerFields data={data} group={p.group} form={form} edit={edit} modeBtns={modeBtns} />
      {ovrs.length ? (
        <div className="md-ovr">
          <p className="meta">These projects use a repository or project choice instead of the global setting.</p>
          <ul>
            {ovrs.map((o, i) => (
              <li key={i} className={o.bad ? "bad" : undefined}>
                <LineText line={o} />
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {held && <p className="meta" id="settings-ask-hold">Save or discard pending settings changes before saving the Ask model.</p>}
      <div className="md-acts">
        {line && (!compact || exceptions.length > 0) && (
          <span className={line.bad ? "md-cur bad" : "md-cur"}>
            {!compact && <><span>{line.bad ? "Check model" : "Current"}</span> <span><LineText line={line} /></span></>}
            {revealOverrides && exceptions.length > 0 && (
              <a
                href="#launch-overrides"
                className="linkish"
                onClick={(e) => {
                  e.preventDefault();
                  revealOverrides(exceptions.length === 1 ? exceptions[0]?.id : undefined);
                }}
              >
                {exceptions.length === 1 ? `Override for ${exceptions[0]?.label}` : `${exceptions.length} overrides`}
              </a>
            )}
          </span>
        )}
        {slot === "worker" && (
          <button className="pbtn quiet" type="button" disabled={clearOff} onClick={() => void clear()}>
            Use workflow default
          </button>
        )}
        <button className={cur.dirty && !saveOff ? "pbtn go" : "pbtn"} type="button" disabled={saveOff} aria-describedby={held ? "settings-ask-hold" : undefined} onClick={() => void save()}>
          {p.save}
        </button>
      </div>
      <span className={msg.tone ? `md-msg ${msg.tone}` : "md-msg"} aria-live="polite">
        {msg.text}
      </span>
    </div>
  );

  return (
    <section className="md-sec conf-inset" data-picker={slot} aria-labelledby={id("h")}>
      {compact ? (
        <details className="md-fold" name="launch-model" ref={fold}>
          <SectionSummary id={id("h")} title={p.title}>
            {line && <span className={line.bad ? "bad" : undefined}>{cur.dirty && !line.bad && "Saved · "}<LineText line={line} /></span>}
            {exceptions.length > 0 && <span className="meta">{exceptions.length === 1 ? "1 override" : `${exceptions.length} overrides`}</span>}
            {busy ? <span className="md-msg">Saving…</span> : msg.tone === "bad"
              ? <span className="md-msg bad">Couldn’t save</span>
              : cur.dirty && <span className="md-pending">Unsaved</span>}
          </SectionSummary>
          {editor}
        </details>
      ) : editor}
    </section>
  );
}

const PURPOSE: Record<ModelSlot, string> = {
  ticket: "Coordinates work on a new ticket.",
  worker: "Works on pull requests. Project and repository overrides still apply.",
  ask: "Answers new questions that start a thread.",
};
