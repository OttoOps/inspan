import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { ModelSlot } from "../api/board";
import { useBoard, useBoardStore } from "../store/react";
import {
  asModelsData,
  BLANK_FORM,
  canClear,
  currentLine,
  effortChoice,
  formValid,
  latestModels,
  modelChoice,
  modelOf,
  modelsErrors,
  overrideLines,
  PICKERS,
  poolChoice,
  poolInfo,
  providerChoice,
  savedSaid,
  savePayload,
  settle,
  SLOTS,
  syncForm,
  type Choice,
  type Line,
  type ModelsData,
  type Overlay,
  type PickerForm,
  type PickerMode,
} from "./models";
import { stashTake, useAuthStash } from "./stash";
import "./models.css";

export interface ModelPickersProps {
  focus: ModelSlot | null;
  opened?: number;
  askHeld: boolean;
  onAskSaving?: () => void;
  onAskSaved?: () => void | Promise<void>;
  keep?: boolean;
}

export function ModelPickers({ focus, opened = 0, askHeld, onAskSaving, onAskSaved, keep = false }: ModelPickersProps) {
  const store = useBoardStore();
  const snap = useBoard((s) => s.models);
  const [overlay, setOverlay] = useState<Overlay | null>(null);
  const [said, setSaid] = useState("");
  const data = latestModels(snap.data, snap.at, overlay);
  const refreshErr = snap.error ? `Could not refresh models: ${snap.error.message}` : null;
  const errs = modelsErrors(data, refreshErr);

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
      {SLOTS.map((slot) => (
        <PickerSection
          key={slot}
          slot={slot}
          data={data}
          focus={focus === slot}
          opened={opened}
          held={slot === "ask" && askHeld}
          keep={keep}
          applied={applied}
          announce={setSaid}
          {...(slot === "ask" ? { onSaving: onAskSaving, onSaved: onAskSaved } : {})}
        />
      ))}
    </>
  );
}

interface SectionProps {
  slot: ModelSlot;
  data: ModelsData | null;
  focus: boolean;
  opened: number;
  held: boolean;
  keep: boolean;
  applied: (reply: unknown) => ModelsData | null;
  announce: (text: string) => void;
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

function PickerSection({ slot, data, focus, opened, held, keep, applied, announce, onSaving, onSaved }: SectionProps) {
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
  useAuthStash(`models:${slot}`, () => (keep && cur.dirty ? { form: cur.form } : null));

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

  const edit = (next: (f: PickerForm) => PickerForm) => setSt((s) => ({ ...s, form: next(s.form), dirty: true }));
  const settled = (sent: string) => setSt((s) => (JSON.stringify(savePayload(s.form)) === sent ? { ...s, dirty: false } : s));
  const providers = providerChoice(data);
  const models = modelChoice(data, form.provider);
  const efforts = effortChoice(modelOf(data, form.provider, form.model));
  const pools = poolChoice(data);
  const saveOff = !data || busy || held || !formValid(data, form);
  const clearOff = !data || busy || !canClear(data, slot);
  const line = data ? currentLine(data, slot) : null;
  const ovrs = p.overrides ? overrideLines(data, p.overrides) : [];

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

  const modeBtn = (mode: PickerMode, label: string) => (
    <button
      ref={(el) => {
        modeBtns.current[mode] = el;
      }}
      className="pbtn"
      type="button"
      aria-pressed={form.mode === mode}
      onClick={() => edit((f) => ({ ...f, mode }))}
    >
      {label}
    </button>
  );

  return (
    <section className="md-sec" data-picker={slot} aria-labelledby={id("h")}>
      <div className="md-sec-h">
        <h3 id={id("h")}>{p.title}</h3>
        <span className={line?.bad ? "md-cur bad" : "md-cur"}>{line ? <LineText line={line} /> : null}</span>
      </div>
      <Blurb slot={slot} />
      <div className="md-modes" role="group" aria-label={p.group}>
        {modeBtn("model", "Specific model")}
        {modeBtn("pool", "Pool")}
      </div>
      <div className="md-fields" hidden={form.mode !== "model"}>
        <Field id={id("provider")} label="Instance" choice={providers} value={form.provider} onChange={(v) => edit((f) => settle(data, { ...f, provider: v }))} />
        <div className="md-grid">
          <Field id={id("model")} label="Model" choice={models} value={form.model} onChange={(v) => edit((f) => settle(data, { ...f, model: v }))} />
          <Field id={id("effort")} label="Effort" choice={efforts} value={form.effort} onChange={(v) => edit((f) => ({ ...f, effort: v }))} />
        </div>
      </div>
      <div className="md-fields" hidden={form.mode !== "pool"}>
        <Field id={id("pool")} label="Pool" choice={pools} value={form.pool} onChange={(v) => edit((f) => ({ ...f, pool: v }))} />
        <p className="meta">{data ? poolInfo(data, form.pool) : ""}</p>
      </div>
      {ovrs.length ? (
        <div className="md-ovr">
          <p className="meta">Repo overrides take precedence over the user setting above for those projects:</p>
          <ul>
            {ovrs.map((o, i) => (
              <li key={i} className={o.bad ? "bad" : undefined}>
                <LineText line={o} />
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <div className="md-acts">
        <button className="pbtn go" type="button" disabled={saveOff} onClick={() => void save()}>
          {p.save}
        </button>
        {slot === "worker" ? (
          <button className="pbtn" type="button" disabled={clearOff} onClick={() => void clear()}>
            Clear
          </button>
        ) : null}
        <span className={msg.tone ? `md-msg ${msg.tone}` : "md-msg"} aria-live="polite">
          {msg.text}
        </span>
      </div>
    </section>
  );
}

function LineText({ line }: { line: Line }) {
  if (!line.warn) return <>{line.text}</>;
  return (
    <>
      {line.text}
      {" · "}
      <span className="rwarn" data-part="reserve">
        <span className="rdot" data-status="reserve" aria-hidden="true" />
        {line.warn}
      </span>
    </>
  );
}

function Field({ id, label, choice, value, onChange }: { id: string; label: string; choice: Choice; value: string; onChange: (v: string) => void }) {
  return (
    <div className="md-field">
      <label htmlFor={id}>{label}</label>
      <select id={id} value={value} disabled={choice.disabled} onChange={(e) => onChange(e.target.value)}>
        {choice.options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}

function Blurb({ slot }: { slot: ModelSlot }) {
  if (slot === "ticket")
    return (
      <p className="meta">
        Writes the user-config layer of <code className="mono">models.ticket</code>. Takes effect on the next launch with no restart.
      </p>
    );
  if (slot === "worker")
    return (
      <p className="meta">
        Writes the user-config layer of <code className="mono">models.worker</code>, the model a ticket launches its PR workers with. Clear removes it, so workers get the workflow default again; a repo
        override below still wins for its project. Takes effect on the next worker launch with no restart.
      </p>
    );
  return (
    <p className="meta">
      Saves to Inspan&apos;s <code className="mono">board</code> config. Takes effect on the next question with no restart.
    </p>
  );
}
