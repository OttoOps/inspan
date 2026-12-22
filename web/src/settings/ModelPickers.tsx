import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { ModelSlot } from "../api/board";
import { settleIn } from "../layout/grow";
import { formatModelChoice } from "../launch/refs";
import { Glyph } from "../panes/Mark";
import { routingOf, type Routing } from "../shell/routing";
import { useBoard, useBoardStore } from "../store/react";
import {
  asModelsData,
  BLANK_FORM,
  canClear,
  currentLine,
  formValid,
  latestModels,
  launchProblem,
  modelsErrors,
  overrideLines,
  PICKERS,
  poolInfo,
  savedSaid,
  savePayload,
  SLOTS,
  syncForm,
  type ModelsData,
  type Overlay,
  type PickerForm,
  type PickerMode,
} from "./models";
import { draftLine, launchLead, slotReadiness, type HealthKind, type SlotReadiness } from "./readiness";
import { stashTake, useAuthStash } from "./stash";
import { LaunchOverrides } from "./LaunchOverrides";
import { LineText, PickerFields } from "./PickerFields";
import { SectionLinks } from "./SectionLinks";
import "./models.css";

export interface ModelPickersProps {
  focus: ModelSlot | null;
  expand?: boolean;
  jump?: { slot: ModelSlot; seq: number } | null;
  opened?: number;
  askHeld: boolean;
  onEditState?: (slot: ModelSlot, dirty: boolean, busy: boolean) => void;
  onOverrideChange?: (dirty: boolean) => void;
  onAskSaving?: () => void;
  onAskSaved?: () => void | Promise<void>;
  keep?: boolean;
  full?: boolean;
}

export function UsageGauge({ usageLeft, reserve, kind }: { usageLeft: number; reserve: number | null; kind: HealthKind }) {
  const clamped = Math.max(0, Math.min(100, usageLeft));
  const fillW = Math.max(clamped > 0 ? 2 : 0, Math.round((clamped / 100) * 52));
  const resX = reserve != null && reserve > 0 && reserve < 100 ? Math.round((reserve / 100) * 52) : null;
  return (
    <svg className="md-meter" data-kind={kind} viewBox="0 0 52 6" aria-hidden="true" focusable="false">
      <rect x="0" y="1" width="52" height="4" rx="2" className="md-meter-track" />
      {fillW > 0 && <rect x="0" y="1" width={fillW} height="4" rx="2" className="md-meter-fill" />}
      {resX !== null && <rect x={resX} y="0" width="1.5" height="6" rx="0.5" className="md-meter-res" />}
    </svg>
  );
}

export function ModelPickers({
  focus,
  expand,
  jump = null,
  opened = 0,
  askHeld,
  onEditState,
  onOverrideChange,
  onAskSaving,
  onAskSaved,
  keep = false,
  full = true,
}: ModelPickersProps) {
  const store = useBoardStore();
  const snap = useBoard((s) => s.models);
  const rawRouting = useBoard((s) => s.board?.routing);
  const [overlay, setOverlay] = useState<Overlay | null>(null);
  const [said, setSaid] = useState("");
  const [dirtyMap, setDirtyMap] = useState<Partial<Record<ModelSlot, boolean>>>({});
  const overrides = useRef<HTMLDetailsElement>(null);
  const data = latestModels(snap.data, snap.at, overlay);
  const routing = routingOf(rawRouting, data?.instanceLabels);
  const refreshErr = snap.error ? `Could not refresh models: ${snap.error.message}` : null;
  const errs = modelsErrors(data, refreshErr);

  const reportEdit = useCallback(
    (slot: ModelSlot, dirty: boolean, busy: boolean) => {
      setDirtyMap((old) => (old[slot] === dirty ? old : { ...old, [slot]: dirty }));
      onEditState?.(slot, dirty, busy);
    },
    [onEditState],
  );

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

  const readinessList = SLOTS.map((slot) => slotReadiness(data, slot, routing));
  const lead = launchLead(readinessList, data);
  const unsavedCount = Object.values(dirtyMap).filter(Boolean).length;
  const shouldExpand = expand ?? focus !== null;

  return (
    <>
      <p className="sr" role="status">
        {said}
      </p>
      {errs ? <p className="md-msg bad">{errs}</p> : null}
      <div className="md-lead" data-tone={lead.tone}>
        <div className="md-lead-top">
          <p className="md-lead-h">
            {lead.headline}
            <strong>{lead.highlight}</strong>
            {lead.tail}
          </p>
          <div className="md-lead-tags">
            {unsavedCount > 0 && (
              <span className="md-pill" data-kind="reserve">
                <Glyph state="need" />
                <span>{unsavedCount === 1 ? "1 unsaved" : `${unsavedCount} unsaved`}</span>
              </span>
            )}
            {!full && <span className="md-scope-tag">Shared · Save to apply</span>}
          </div>
        </div>
        {!full && <p className="md-lead-sub">{lead.sub}</p>}
      </div>
      {!full && (
        <SectionLinks
          label="Jump to launch settings"
          links={[
            ["This browser", "#settings-browser-h"],
            ["Themes", "#settings-themes-h"],
          ]}
        />
      )}
      <div className="md-ledger">
        {SLOTS.map((slot, i) => (
          <PickerSection
            key={slot}
            slot={slot}
            data={data}
            routing={routing}
            readiness={readinessList[i]!}
            revealOverrides={full && data?.launchOverrides ? revealOverrides : null}
            focus={focus === slot}
            autoOpen={focus === slot && shouldExpand}
            jumpSeq={jump?.slot === slot ? jump.seq : 0}
            opened={opened}
            held={slot === "ask" && askHeld}
            keep={keep}
            applied={applied}
            announce={setSaid}
            onEditState={reportEdit}
            {...(slot === "ask" ? { onSaving: onAskSaving, onSaved: onAskSaved } : {})}
          />
        ))}
      </div>
      {full && <LaunchOverrides key={opened} onDirtyChange={onOverrideChange} container={overrides} data={data} keep={keep} applied={applied} />}
    </>
  );
}

interface SectionProps {
  slot: ModelSlot;
  data: ModelsData | null;
  routing: Routing | null;
  readiness: SlotReadiness;
  revealOverrides: ((target?: string) => void) | null;
  focus: boolean;
  autoOpen: boolean;
  jumpSeq: number;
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

function PickerSection({
  slot,
  data,
  readiness,
  revealOverrides,
  focus,
  autoOpen,
  jumpSeq,
  opened,
  held,
  keep,
  applied,
  announce,
  onEditState,
  onSaving,
  onSaved,
}: SectionProps) {
  const store = useBoardStore();
  const p = PICKERS[slot];
  const ids = useId();
  const id = (part: string) => `${ids}-${part}`;
  const [back] = useState(() => restored(slot, data));
  const [st, setSt] = useState<SectionState>(() => back ?? { seen: data, form: data ? syncForm(data, slot, BLANK_FORM, false) : BLANK_FORM, dirty: false });
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ text: string; tone: Tone }>({ text: back ? "Unsaved. Kept from before you signed in." : "", tone: "" });
  const [open, setOpen] = useState(() => Boolean(back || autoOpen));
  const [flashed, setFlashed] = useState(false);
  const modeBtns = useRef<Record<PickerMode, HTMLButtonElement | null>>({ model: null, pool: null });
  const toggleBtn = useRef<HTMLButtonElement>(null);
  const drawerRef = useRef<HTMLDivElement>(null);

  const [seenOpen, setSeenOpen] = useState(opened);
  const [seenJump, setSeenJump] = useState(jumpSeq);
  let cur = st;
  if (seenOpen !== opened) {
    setSeenOpen(opened);
    cur = { seen: data, form: data ? syncForm(data, slot, BLANK_FORM, false) : st.form, dirty: false };
    setSt(cur);
    setMsg({ text: "", tone: "" });
    setOpen(Boolean(autoOpen || busy));
  } else if (data && st.seen !== data) {
    cur = { seen: data, form: syncForm(data, slot, st.form, st.dirty), dirty: st.dirty };
    setSt(cur);
  }
  if (jumpSeq !== seenJump) {
    setSeenJump(jumpSeq);
    if (jumpSeq > 0) setOpen(true);
  }
  const { form } = cur;
  const expanded = open || cur.dirty || busy || msg.tone === "bad";

  useLayoutEffect(() => {
    onEditState?.(slot, cur.dirty, busy);
  }, [slot, cur.dirty, busy, onEditState]);
  useAuthStash(`models:${slot}`, () => (keep && cur.dirty ? { form: cur.form } : null));

  const modeNow = useRef(form.mode);
  modeNow.current = form.mode;
  useEffect(() => {
    if (!focus) return;
    if (autoOpen) setOpen(true);
    let live = true;
    queueMicrotask(() => {
      if (!live) return;
      if (autoOpen) modeBtns.current[modeNow.current]?.focus();
      else toggleBtn.current?.focus();
    });
    return () => {
      live = false;
    };
  }, [focus, autoOpen, opened]);

  const wasExpanded = useRef(expanded);
  useLayoutEffect(() => {
    const justOpened = expanded && !wasExpanded.current;
    wasExpanded.current = expanded;
    if (justOpened) settleIn(drawerRef.current);
  }, [expanded]);

  useEffect(() => {
    if (!flashed) return;
    const t = setTimeout(() => setFlashed(false), 800);
    return () => clearTimeout(t);
  }, [flashed]);

  const edit = (next: (f: PickerForm) => PickerForm) => {
    if (msg.tone === "good") setMsg({ text: "", tone: "" });
    setSt((s) => ({ ...s, form: next(s.form), dirty: true }));
  };
  const discard = () => {
    if (!data || busy) return;
    setSt({ seen: data, form: syncForm(data, slot, BLANK_FORM, false), dirty: false });
    setMsg({ text: "", tone: "" });
  };
  const settled = (sent: string) => setSt((s) => (JSON.stringify(savePayload(s.form)) === sent ? { ...s, dirty: false } : s));
  const saveOff = !data || busy || held || !formValid(data, form);
  const clearOff = !data || busy || !canClear(data, slot);
  const line = data ? currentLine(data, slot) : null;
  const ovrs = !revealOverrides && p.overrides ? overrideLines(data, p.overrides) : [];
  const exceptions = !revealOverrides || slot === "ask"
    ? []
    : data?.launchOverrides?.targets.filter((t) => !t.missing && (t[slot].saved || (t.kind === "repo" && t[slot].checkedIn))) ?? [];

  const wasText = data ? formatModelChoice(data[slot], data) : "unset";
  const nowText = draftLine(data, form);
  const draftLaunchErr = form.mode === "model" && form.provider ? launchProblem(data, form.provider) : null;
  const poolDesc = readiness.isPool && data && data[slot]?.pool ? poolInfo(data, data[slot]!.pool!) : "";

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
      setFlashed(true);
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
      setFlashed(true);
      announce(savedSaid(slot, d, "cleared"));
    } catch (e) {
      setMsg({ text: errText(e), tone: "bad" });
    } finally {
      setBusy(false);
    }
  }

  const toggle = () => {
    if (busy) return;
    if (expanded) {
      if (cur.dirty) return;
      setOpen(false);
    } else {
      setOpen(true);
    }
  };

  return (
    <section
      className="md-sec md-job"
      data-picker={slot}
      data-health={readiness.kind}
      data-open={expanded || undefined}
      data-dirty={cur.dirty || undefined}
      data-flash={flashed || undefined}
      aria-labelledby={id("h")}
    >
      <div className="md-row">
        <div className="md-job-meta">
          <div className="md-title">
            <h4 id={id("h")} tabIndex={-1}>{p.title}</h4>
            {cur.dirty && !busy && !expanded && <span className="md-pending">Unsaved</span>}
          </div>
          <p className="md-affects">{readiness.affects}</p>
        </div>

        <div className="md-answer">
          {line ? (
            <p className={line.bad ? "md-answer-line bad" : "md-answer-line"}>
              {readiness.kind === "unset" ? (
                <span className="md-unset-val">Not set</span>
              ) : line.bad ? (
                <span className="md-cause-inline">
                  <Glyph state="fail" />
                  <span>{readiness.cause || line.text}</span>
                </span>
              ) : (
                <span className="md-ans-main">{formatModelChoice(data?.[slot], data)}</span>
              )}
            </p>
          ) : (
            <p className="md-answer-line md-loading-val">Loading…</p>
          )}

          {!line?.bad && readiness.cause && (
            <p className="md-cause">
              <Glyph state="fail" />
              <span>{readiness.cause}</span>
            </p>
          )}

          {!readiness.cause && readiness.isPool && readiness.poolPips.length > 0 && (
            <div className="md-pips" aria-label="Pool members">
              {readiness.poolPips.map((pip) => (
                <span className="md-pip" key={pip.id} data-kind={pip.kind}>
                  <Glyph state={pip.mark} />
                  <span className="md-pip-name">{pip.name}</span>
                  <span className="md-pip-note">{pip.note}</span>
                </span>
              ))}
              {readiness.source && <span className="md-ans-src">{readiness.source}</span>}
            </div>
          )}

          {!readiness.cause && readiness.isPool && readiness.poolPips.length === 0 && (poolDesc || readiness.source) && (
            <p className="md-sub">
              {[poolDesc, readiness.source].filter(Boolean).join(" · ")}
            </p>
          )}

          {!readiness.isPool && (readiness.detail || readiness.source) && (
            <p className="md-sub" data-kind={readiness.kind}>
              {!readiness.cause && readiness.detail
                ? (readiness.kind === "reserve" ? `At reserve: ${readiness.detail}` : readiness.detail)
                : null}
              {!readiness.cause && readiness.detail && readiness.source ? " · " : null}
              {readiness.source && <span className="md-ans-src">{readiness.source}</span>}
            </p>
          )}

          {revealOverrides && exceptions.length > 0 && (
            <a
              href="#launch-overrides"
              className="linkish md-ovr-link"
              onClick={(e) => {
                e.preventDefault();
                revealOverrides(exceptions.length === 1 ? exceptions[0]?.id : undefined);
              }}
            >
              {exceptions.length === 1 ? `Override for ${exceptions[0]?.label}` : `${exceptions.length} overrides`}
            </a>
          )}
        </div>

        <div className="md-status-col">
          <div className="md-health-stack">
            <span className="md-pill" data-kind={readiness.kind}>
              <Glyph state={readiness.mark} />
              <span>{readiness.badge}</span>
            </span>
            {readiness.usageLeft !== null && (
              <UsageGauge usageLeft={readiness.usageLeft} reserve={readiness.reserve} kind={readiness.kind} />
            )}
          </div>
          <button
            ref={toggleBtn}
            type="button"
            className={expanded ? "pbtn quiet md-change-btn" : "pbtn md-change-btn"}
            data-picker-toggle=""
            aria-expanded={expanded}
            aria-controls={id("drawer")}
            disabled={busy || (expanded && cur.dirty)}
            onClick={toggle}
          >
            {expanded ? (cur.dirty ? "Editing" : "Done") : "Change"}
          </button>
        </div>
      </div>

      {ovrs.length > 0 && (
        <div className="md-ovr">
          <span className="md-ovr-k">Overrides</span>
          <ul>
            {ovrs.map((o, i) => (
              <li key={i} className={o.bad ? "bad" : undefined}>
                <LineText line={o} />
              </li>
            ))}
          </ul>
        </div>
      )}

      {expanded && (
        <div className="md-drawer" id={id("drawer")} ref={drawerRef}>
          <div className="md-editor">
            <PickerFields data={data} group={p.group} form={form} edit={edit} modeBtns={modeBtns} />

            {draftLaunchErr && (
              <p className="md-cause">
                <Glyph state="fail" />
                <span>{draftLaunchErr}.</span>
              </p>
            )}

            {held && <p className="meta" id="settings-ask-hold">Save or discard pending settings changes before saving the Ask model.</p>}

            {cur.dirty ? (
              <div className="md-diff" role="region" aria-label="Unsaved change">
                <div className="md-diff-copy">
                  <div className="md-diff-stack">
                    <span className="md-diff-tag">
                      <Glyph state="need" />
                      <span>Unsaved</span>
                    </span>
                    <span className="md-diff-pair">
                      <span className="md-diff-was">{wasText}</span>
                      <span className="md-diff-to">
                        <span className="md-diff-arrow" aria-hidden="true">→</span>
                        <span className="md-diff-now">{nowText}</span>
                      </span>
                    </span>
                  </div>
                  <span className="md-diff-scope">{readiness.affects}</span>
                </div>
                <div className="md-acts">
                  <button className="pbtn quiet" type="button" disabled={busy} onClick={discard}>
                    Discard
                  </button>
                  {slot === "worker" && (
                    <button className="pbtn quiet" type="button" disabled={clearOff} onClick={() => void clear()}>
                      Use workflow default
                    </button>
                  )}
                  <button
                    className={saveOff ? "pbtn" : "pbtn go"}
                    type="button"
                    disabled={saveOff}
                    aria-describedby={held ? "settings-ask-hold" : undefined}
                    onClick={() => void save()}
                  >
                    {p.save}
                  </button>
                </div>
              </div>
            ) : (
              <div className="md-acts">
                {slot === "worker" && (
                  <button className="pbtn quiet" type="button" disabled={clearOff} onClick={() => void clear()}>
                    Use workflow default
                  </button>
                )}
                <button
                  className="pbtn"
                  type="button"
                  disabled={saveOff}
                  aria-describedby={held ? "settings-ask-hold" : undefined}
                  onClick={() => void save()}
                >
                  {p.save}
                </button>
              </div>
            )}

            <span className={msg.tone ? `md-msg ${msg.tone}` : "md-msg"} aria-live="polite">
              {msg.text}
            </span>
          </div>
        </div>
      )}

      {!expanded && msg.text && (
        <span className={msg.tone ? `md-msg md-row-msg ${msg.tone}` : "md-msg md-row-msg"} aria-live="polite">
          {msg.text}
        </span>
      )}
    </section>
  );
}
