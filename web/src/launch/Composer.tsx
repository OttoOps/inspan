import { useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent as ReactFocusEvent, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { RefTime } from "../panes/RefChip";
import type { LaunchItem, LaunchModel, LaunchResult, ModelOverrides } from "../api/board";
import { askRefAt, asksOf, isClosedAsk, longAnswer, type Ask } from "../panes/activity";
import { Icon } from "../layout/icons";
import { useGlide } from "../layout/glide";
import { LEAVING, Leaving, useLeaving } from "../layout/leaving";
import { Glyph, Mark, type MarkState } from "../panes/Mark";
import { Markdown } from "../panes/Markdown";
import { mdBlocks } from "../panes/markdown";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { age, plain, safeUrl } from "../panes/needs";
import { ThreadLink } from "../panes/NeedsYou";
import { asModelsData, BLANK_FORM, configForm, effortChoice, launchLists, launchProblems, launchProviderChoice, modelChoice, modelOf, pick, poolChoice, poolInfo, settle, settleLaunch, type Choice, type ModelsData, type PickerForm } from "../settings/models";
import { useOptionalSettings } from "../settings/SettingsProvider";
import { useSense } from "../panes/sense";
import { useBoard, useBoardStore } from "../store/react";
import { DictBox, MicButton, useDictation, useDictSlot } from "../voice/Voice";
import { hasNonGithub, launchPayload, launchSaid, SLOTS, useComposer, type ComposerMode, type OutRow } from "./ComposerProvider";
import { INHERIT, LAUNCH_ROLES, launchBadges, onceLine, onceProblem, onceRefusal, onceRoles, onceWire, type Badge, type LaunchRole, type OncePair } from "./badges";
import { AskReads, AskStart } from "./AskStart";
import { addEntry, dropEntry, inlineLines, offersOf, planOf, type Line, type Offer } from "./manifest";
import { ManifestList, NextUp, PlanLead, Seats } from "./Manifest";
import { askModelLine, instanceName, launchEntries, launchRef, projectOptions, sourceLabel, unresolvedRefs, type ModelPart, type ModelState } from "./refs";
import "./composer.css";

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
const HEAD: Record<ComposerMode, string> = { launch: "Launch tickets", ask: "Ask your agent" };

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

function useModels(): ModelState {
  const snap = useBoard((s) => s.models);
  return useMemo(() => ({ data: snap.data, error: snap.error ? `Could not refresh models: ${snap.error.message}` : null }), [snap]);
}

function Parts({ parts }: { parts: ModelPart[] }) {
  return (
    <>
      {parts.map((p, i) =>
        p.t === "warn" ? (
          <span key={i} className="rwarn" data-part="reserve">
            <span className="rdot" data-status="reserve" aria-hidden="true" />
            {p.s}
          </span>
        ) : (
          <span key={i} className={p.t === "text" ? undefined : `ml-${p.t}`}>
            {p.s}
          </span>
        ),
      )}
    </>
  );
}

function AskModelLine({ parts }: { parts: ModelPart[] }) {
  const settings = useOptionalSettings();
  return (
    <div className="model-line" data-model="ask">
      <span>
        <Parts parts={parts} />
      </span>
      <button
        type="button"
        className="cmp-link"
        aria-haspopup="dialog"
        aria-label="Change the Ask model in Settings"
        onClick={(e) => settings?.show("ask", e.currentTarget)}
      >
        Change
      </button>
    </div>
  );
}

function placeTip(el: HTMLElement) {
  el.style.left = "";
  el.removeAttribute("data-place");
  const line = el.closest(".model-line")?.getBoundingClientRect();
  const port = el.closest(".cmp")?.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  if (line && r.right > line.right) el.style.left = `${-Math.min(r.right - line.right, r.left - line.left)}px`;
  if (!port || r.bottom <= port.bottom) return;
  const anchor = el.parentElement?.getBoundingClientRect();
  if (anchor && anchor.top - port.top >= r.height) el.setAttribute("data-place", "above");
}

function ModelBadge({ b, shown, show, touch }: { b: Badge; shown: boolean; show: (on: boolean) => void; touch: React.RefObject<boolean> }) {
  const tip = useId();
  const box = useRef<HTMLSpanElement>(null);
  const text = b.tip.join("\n");
  useLayoutEffect(() => {
    const el = box.current;
    if (!shown || !el) return;
    placeTip(el);
    const again = () => placeTip(el);
    window.addEventListener("resize", again);
    return () => window.removeEventListener("resize", again);
  }, [shown, text]);
  return (
    <span
      className="mbadge-wrap"
      onPointerEnter={(e) => {
        if (e.pointerType === "mouse") show(true);
      }}
      onPointerLeave={(e) => {
        if (e.pointerType === "mouse") show(false);
      }}
    >
      <button
        type="button"
        className="mbadge"
        data-role={b.role}
        data-override={b.override || undefined}
        data-status={b.status ?? undefined}
        data-temp={b.temp || undefined}
        aria-label={`${b.name} model: ${b.summary}${b.temp ? ", this launch only" : ""}`}
        aria-describedby={tip}
        aria-expanded={shown}
        onPointerDown={(e) => {
          touch.current = e.pointerType !== "mouse";
        }}
        onFocus={() => {
          if (!touch.current) show(true);
        }}
        onBlur={() => show(false)}
        onClick={(e) => {
          if (touch.current || e.detail === 0) show(!shown);
        }}
      >
        <span className="mb-role">{b.name}</span>
        <span className="mb-sep" aria-hidden="true">
          ·
        </span>
        <span className="mb-sum">{b.summary}</span>
        {b.temp ? <span className="mb-dot" data-mark="temp" aria-hidden="true" /> : null}
        {b.override ? <span className="mb-dot" data-mark="override" aria-hidden="true" /> : null}
        {b.status ? <span className="mb-dot" data-mark={b.status} aria-hidden="true" /> : null}
      </button>
      <span ref={box} className="mb-tip" role="tooltip" id={tip} hidden={!shown}>
        <span className="mb-tip-box">{text}</span>
      </span>
    </span>
  );
}

const ROLE_NAME: Record<LaunchRole, string> = { ticket: "Ticket", worker: "Worker" };
const ONCE_ID = "launch-once";

interface Once {
  editing: boolean;
  toggle: () => void;
  toggler: React.RefObject<HTMLButtonElement | null>;
}

function LaunchModels({ badges, active, once }: { badges: Badge[]; active: boolean; once: Once }) {
  const settings = useOptionalSettings();
  const [open, setOpen] = useState<LaunchRole | null>(null);
  const touch = useRef(false);
  const live = active ? open : null;
  useEffect(() => {
    if (!active) setOpen(null);
  }, [active]);
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      touch.current = false;
      if (e.key !== "Escape" || e.isComposing || !live) return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [live]);
  return (
    <div className="model-line" data-model="launch">
      {badges.map((b) => (
        <ModelBadge key={b.role} b={b} touch={touch} shown={live === b.role} show={(on) => setOpen((cur) => (on ? b.role : cur === b.role ? null : cur))} />
      ))}
      <button type="button" className="cmp-link" aria-haspopup="dialog" aria-label="Change the launch model in Settings" onClick={(e) => settings?.show("ticket", e.currentTarget)}>
        Change
      </button>
      <button ref={once.toggler} type="button" className="lo-toggle" id="launch-once-btn" aria-expanded={once.editing} aria-controls={ONCE_ID} onClick={once.toggle}>
        This launch only
      </button>
    </div>
  );
}

function scopeText(pair: OncePair, count: number): string {
  const roles = onceRoles(pair).map((r) => ROLE_NAME[r]);
  if (!roles.length) return "";
  return `This launch only${count > 1 ? `, for all ${count} issues` : ""}: ${roles.join(" and ")}. Saved settings stay as they are.`;
}

function refusalText(r: NonNullable<ReturnType<typeof onceRefusal>>, next = "Pick another or reset it before launching."): string {
  return `${ROLE_NAME[r.role]} for this launch is unavailable: ${r.why}. ${next}`;
}

function onceForm(m: LaunchModel, base: ModelsData[LaunchRole] | null | undefined): PickerForm {
  if (m.mode === "model") return { ...BLANK_FORM, provider: m.provider, model: m.model, effort: m.effort ?? "" };
  return configForm(base);
}

function asModel(f: PickerForm): LaunchModel {
  return { mode: "model", provider: f.provider, model: f.model, ...(f.effort ? { effort: f.effort } : {}) };
}

function exactModel(d: ModelsData | null, provider: string, model: string) {
  const m = modelOf(d, provider, model);
  return m?.id === model ? m : null;
}

function keep(choice: Choice, value: string, label: string, blank?: string): Choice {
  if (!value || choice.options.some((o) => o.value === value)) return choice;
  const rest = choice.disabled ? (blank ? [{ value: "", label: blank }] : []) : choice.options;
  return { options: [...rest, { value, label: `${label} (unavailable)` }], disabled: false };
}

function OnceField({ id, label, choice, value, note, onChange }: { id: string; label: string; choice: Choice; value: string; note?: string; onChange: (v: string) => void }) {
  return (
    <div className="lo-field">
      <label htmlFor={id}>{label}</label>
      <select id={id} value={value} disabled={choice.disabled} aria-describedby={note} onChange={(e) => onChange(e.target.value)}>
        {choice.options.map((o) => (
          <option key={o.value} value={o.value} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}

function OnceEditor({ badges, models, role, setRole, onDone }: { badges: Badge[]; models: ModelState; role: LaunchRole; setRole: (r: LaunchRole) => void; onDone: () => void }) {
  const c = useComposer();
  const d = launchLists(asModelsData(models.data));
  const m = c.once[role];
  const name = ROLE_NAME[role];
  const base = d?.[role];
  const providers = launchProviderChoice(d);
  const pools = poolChoice(d);
  const problem = onceProblem(m, d);
  const blocked = m.mode === "model" ? launchProblems(d).filter((p) => p.id !== m.provider) : [];
  const normal = badges.find((b) => b.role === role);
  const inherit = useRef<HTMLButtonElement>(null);
  const set = (next: LaunchModel) => c.setOnce(role, next);
  const toMode = (mode: LaunchModel["mode"]) => {
    if (mode === m.mode) return;
    if (mode === "inherit") return set(INHERIT);
    if (mode === "pool") return set({ mode: "pool", pool: pick(pools.options, base?.mode === "pool" ? (base.pool ?? "") : "") });
    set(asModel(settleLaunch(d, onceForm(m, base))));
  };
  const mode = (value: LaunchModel["mode"], label: string, off: boolean) => (
    <button ref={value === "inherit" ? inherit : undefined} type="button" className="cmp-btn" aria-pressed={m.mode === value} disabled={off && m.mode !== value} onClick={() => toMode(value)}>
      {label}
    </button>
  );
  const unknown = badges.find((b) => !b.temp && b.unknown)?.unknown;
  const pair = badges.map((b) => (b.temp ? `${b.name}: ${onceLine(c.once[b.role], d)} (this launch only)` : `${b.name}: ${b.summary} (inherited)`)).join(" · ");
  return (
    <div
      className="launch-once"
      id={ONCE_ID}
      role="group"
      aria-labelledby="launch-once-h"
      aria-describedby="launch-once-note"
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
        e.preventDefault();
        e.stopPropagation();
        onDone();
      }}
    >
      <div className="lo-head">
        <h4 id="launch-once-h">This launch only</h4>
        <button type="button" className="cmp-btn" onClick={onDone}>
          Done
        </button>
      </div>
      <p className="lo-note" id="launch-once-note">
        Applies to every issue in this launch and its PR workers. Nothing is saved: the next launch uses your saved settings.
      </p>
      <div className="lo-roles" role="group" aria-label="Role">
        {LAUNCH_ROLES.map((r) => (
          <button
            key={r}
            type="button"
            className="cmp-btn"
            data-role={r}
            aria-pressed={role === r}
            aria-label={c.once[r].mode !== "inherit" ? `${ROLE_NAME[r]}, changed for this launch` : undefined}
            onClick={() => setRole(r)}
          >
            {ROLE_NAME[r]}
            {c.once[r].mode !== "inherit" ? <span className="mb-dot" data-mark="temp" aria-hidden="true" /> : null}
          </button>
        ))}
      </div>
      <div className="lo-modes" role="group" aria-label={`${name} model for this launch`}>
        {mode("inherit", "Inherit", false)}
        {mode("pool", "Pool", pools.disabled)}
        {mode("model", "Specific model", providers.disabled)}
      </div>
      {m.mode === "inherit" ? <p className="lo-note">{`Uses the usual ${name.toLowerCase()} model for each issue: ${normal?.summary ?? "unknown"}.`}</p> : null}
      {m.mode === "pool" ? (
        <div className="lo-fields">
          <OnceField id="launch-once-pool" label={`${name} pool`} choice={keep(pools, m.pool, m.pool)} value={m.pool} onChange={(v) => set({ mode: "pool", pool: v })} />
          <p className="lo-note">{(d?.pools ?? []).some((p) => p.name === m.pool) ? poolInfo(d, m.pool) : ""}</p>
        </div>
      ) : null}
      {m.mode === "model" ? (
        <div className="lo-fields lo-grid">
          <OnceField
            id="launch-once-instance"
            label={`${name} instance`}
            choice={keep(providers, m.provider, instanceName(m.provider, d, true))}
            value={m.provider}
            note={blocked.length ? "launch-once-blocked" : undefined}
            onChange={(v) => set(asModel(settle(d, { ...BLANK_FORM, provider: v })))}
          />
          <OnceField
            id="launch-once-model"
            label={`${name} model`}
            choice={keep(modelChoice(d, m.provider), m.model, m.model)}
            value={m.model}
            onChange={(v) => set(asModel(settle(d, { ...BLANK_FORM, provider: m.provider, model: v, effort: m.effort ?? "" })))}
          />
          <OnceField
            id="launch-once-effort"
            label={`${name} effort`}
            choice={keep(effortChoice(exactModel(d, m.provider, m.model)), m.effort ?? "", m.effort ?? "", "Default")}
            value={m.effort ?? ""}
            onChange={(v) => set({ mode: "model", provider: m.provider, model: m.model, ...(v ? { effort: v } : {}) })}
          />
        </div>
      ) : null}
      {blocked.length ? (
        <div className="lo-note" id="launch-once-blocked">
          {blocked.map((p) => (
            <p key={p.id}>{`${p.text}.`}</p>
          ))}
        </div>
      ) : null}
      {problem ? <p className="lo-msg bad">{`Unavailable: ${problem}. Pick another or reset ${name}.`}</p> : null}
      <p className="lo-pair" aria-live="polite">{`Launches with ${pair}`}</p>
      {unknown ? <p className="lo-note">{`${unknown}.`}</p> : null}
      <div className="lo-acts">
        <button
          type="button"
          className="cmp-btn"
          disabled={m.mode === "inherit"}
          onClick={() => {
            c.resetOnce(role);
            inherit.current?.focus();
          }}
        >
          {`Reset ${name}`}
        </button>
      </div>
    </div>
  );
}

interface FieldHandle {
  el: React.RefObject<HTMLTextAreaElement | null>;
  write(value: string, caret: number): void;
}

function useField(value: string, set: (v: string) => void): FieldHandle {
  const el = useRef<HTMLTextAreaElement>(null);
  const caret = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (caret.current === null || !el.current) return;
    const at = caret.current;
    caret.current = null;
    try {
      el.current.setSelectionRange(at, at);
    } catch {
      return;
    }
  }, [value]);
  return {
    el,
    write(v, c) {
      caret.current = c;
      if (el.current) el.current.value = v;
      set(v);
    },
  };
}

function useFit(field: FieldHandle, text: string, shown: boolean, most: number) {
  useLayoutEffect(() => {
    const f = field.el.current;
    if (!f || !shown || typeof f.scrollHeight !== "number") return;
    f.style.height = "auto";
    f.style.height = `${Math.min(f.scrollHeight + 2, most)}px`;
  }, [field.el, text, shown, most]);
}

function useSlot(id: string, label: string, field: FieldHandle, box: React.RefObject<HTMLElement | null>, submit: () => void, later: string, words: () => string[] = () => []) {
  useDictSlot(id, {
    label,
    later,
    read: () => {
      const f = field.el.current;
      if (!f) return null;
      const n = f.value.length;
      const a = typeof f.selectionStart === "number" ? Math.min(f.selectionStart, n) : n;
      const b = typeof f.selectionEnd === "number" ? Math.min(Math.max(f.selectionEnd, a), n) : a;
      return { value: f.value, start: a, end: b };
    },
    write: (v, c) => field.write(v, c),
    submit,
    focus: () => field.el.current?.focus(),
    holds: (el) => !!box.current?.contains(el),
    words,
  });
}

function useLock<T>(capture: () => T, run: (v: T) => Promise<void>) {
  const fns = useRef({ capture, run });
  useLayoutEffect(() => {
    fns.current = { capture, run };
  });
  const [lock] = useState(() => ({
    busy: false,
    owed: null as { v: T } | null,
    async go(v: T): Promise<void> {
      if (lock.busy) return;
      lock.busy = true;
      try {
        await fns.current.run(v);
      } finally {
        lock.busy = false;
        const owed = lock.owed;
        lock.owed = null;
        if (owed) void lock.go(owed.v);
      }
    },
    submit() {
      const v = fns.current.capture();
      if (lock.busy) lock.owed = { v };
      else void lock.go(v);
    },
  }));
  return lock;
}

function ProjectPicker({ refs, models, err }: { refs: string[]; models: ModelState; err: string }) {
  const c = useComposer();
  const store = useBoardStore();
  const d = models.data;
  const need = unresolvedRefs(refs, c.picks, d);
  if (!need.length) return null;
  const refresh = (word: string) => (
    <button type="button" className="cmp-link" id="launch-projects-refresh" onClick={() => void store.refreshModels()}>
      {word}
    </button>
  );
  if (!d || d.projectsError || !(d.projects ?? []).length) {
    const msg = !d ? (models.error ?? "Loading T3 projects...") : d.projectsError ? `Could not load T3 projects: ${d.projectsError}` : "No active T3 projects found.";
    const bad = (!d && !!models.error) || !!d?.projectsError;
    return (
      <div className="launch-picks" id="launch-projects">
        <div className="lp-head">
          <span className={bad ? "lp-msg bad" : "lp-msg"}>{msg}</span>
          {!d && !models.error ? null : refresh(d && !d.projectsError ? "Refresh" : "Retry")}
        </div>
      </div>
    );
  }
  const opts = projectOptions(d.projects ?? []);
  const counts = new Map<string, number>();
  for (const x of need) counts.set(x.parsed.label, (counts.get(x.parsed.label) ?? 0) + 1);
  return (
    <div className="launch-picks" id="launch-projects">
      <div className="lp-head">
        <span>{need.length === 1 ? "Choose a T3 project" : "Choose a T3 project for each ref"}</span>
        {refresh("Refresh")}
      </div>
      <div className="lp-list">
        {need.map((x, i) => {
          const shown = (counts.get(x.parsed.label) ?? 0) > 1 ? x.raw : x.parsed.label;
          const id = `lp-sel-${i}`;
          const value = c.picks.get(x.raw) ?? "";
          return (
            <div className="lp-row" key={x.raw}>
              <label className="mono clip" htmlFor={id} title={shown !== x.raw ? x.raw : undefined}>
                {shown}
              </label>
              <select id={id} data-ref={x.raw} aria-label={`Project for ${shown}`} aria-invalid={err && !value ? "true" : undefined} value={value} onChange={(e) => c.setPick(x.raw, e.target.value)}>
                {opts.map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </div>
          );
        })}
      </div>
      {err ? (
        <p className="lp-msg bad" id="launch-projects-err">
          {err}
        </p>
      ) : null}
    </div>
  );
}

interface Sent {
  text: string;
  picks: ReadonlyMap<string, string>;
  once: OncePair;
  edited?: boolean;
}

function LaunchForm({ hidden }: { hidden: boolean }) {
  const c = useComposer();
  const store = useBoardStore();
  const dict = useDictation();
  const models = useModels();
  const [busy, setBusy] = useState<"" | "loading" | "checking" | "launching">("");
  const [err, setErr] = useState("");
  const draft = c.drafts.launch;
  const field = useField(draft, (v) => c.setDraft("launch", v));
  const inline = inlineLines(draft);
  useFit(field, draft, c.open && !hidden && inline === null, 168);
  useLayoutEffect(() => {
    if (inline === null) return;
    const f = field.el.current;
    f?.style.removeProperty("height");
    f?.style.setProperty("--lines", `${inline}`);
  }, [inline, field.el]);
  const go = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLDivElement>(null);
  const form = useRef<HTMLFormElement>(null);
  const refs = useMemo(() => launchEntries(draft), [draft]);
  const projects = models.data && !models.data.projectsError && Array.isArray(models.data.projects) ? models.data.projects : null;
  const picks = useMemo(() => {
    const typed = new Set(refs);
    const active = projects ? new Set(projects.map((p) => p.id)) : null;
    return new Map([...c.picks].filter(([k, pid]) => typed.has(k) && (!active || active.has(pid))));
  }, [c.picks, refs, projects]);
  const [editing, setEditing] = useState(false);
  const [onceRole, setOnceRole] = useState<LaunchRole>("ticket");
  const [refused, setRefused] = useState<OncePair | null>(null);
  const [held, setHeld] = useState("");
  const toggler = useRef<HTMLButtonElement>(null);
  const onceNow = useRef(c.once);
  onceNow.current = c.once;
  const picksNow = useRef(c.picks);
  picksNow.current = c.picks;
  const owed = useRef<{ once: OncePair; edited: boolean } | null>(null);

  const capture = (): Sent => {
    const o = owed.current;
    owed.current = null;
    return { text: field.el.current?.value ?? draft, picks, once: o?.once ?? c.once, edited: o?.edited };
  };
  const lock = useLock(capture, (v: Sent) => launch(v));
  useSlot(SLOTS.launch, "Dictate issues to launch", field, box, lock.submit, "Launches once the text is in.");

  useEffect(() => setErr(""), [draft, c.picks]);
  useEffect(() => {
    if (owed.current) owed.current.edited = true;
  }, [draft, c.picks]);
  const leaving = useContext(Leaving);
  const heldAtClose = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!c.open) heldAtClose.current ??= held;
    const said = heldAtClose.current;
    if (said === null || (leaving && !c.open)) return;
    heldAtClose.current = null;
    setEditing(false);
    setHeld((h) => (h === said ? "" : h));
  }, [c.open, leaving]);

  const { picks: stored, replacePicks } = c;
  useEffect(() => {
    if (picks.size !== stored.size) replacePicks(picks);
  }, [picks, stored, replacePicks]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    owed.current = null;
    setHeld("");
    if (dict.submitLater(SLOTS.launch)) {
      owed.current = { once: c.once, edited: false };
      return;
    }
    await lock.go(capture());
  };

  const launch = async ({ text: now, picks, once, edited }: Sent) => {
    const issues = launchEntries(now);
    if (!issues.length) return;
    if (edited) {
      const text = "The issues changed while the transcript came in, so nothing launched. Press Launch to send them.";
      setHeld(text);
      c.announce(text);
      return;
    }
    const first = onceRefusal(once, asModelsData(store.getState().models.data));
    if (first || (onceRoles(once).length && store.getState().models.loading)) {
      setBusy("checking");
      try {
        await (first ? store.refreshModels() : store.modelsSettled());
      } finally {
        setBusy("");
      }
      if (onceNow.current !== once || picksNow.current !== c.picks || (field.el.current?.value ?? now) !== now) {
        const text = "The launch changed while its models were checked, so nothing launched. Press Launch to send it.";
        setHeld(text);
        c.announce(text);
        return;
      }
      const still = onceRefusal(once, asModelsData(store.getState().models.data));
      if (still) {
        c.announce(refusalText(still), true);
        setRefused(once);
        setOnceRole(still.role);
        setEditing(true);
        return;
      }
    }
    const pair: ModelOverrides | null = onceWire(once);
    const other = hasNonGithub(issues);
    let d = models.data;
    if (other && !d) {
      setBusy("loading");
      try {
        await store.refreshModels();
      } finally {
        setBusy("");
      }
      d = store.getState().models.data;
      if (field.el.current && field.el.current.value !== now) return;
    }
    if (other) {
      if (!d || d.projectsError) return;
      const missing = unresolvedRefs(issues, picks, d).filter((x) => !picks.get(x.raw));
      if (missing.length) {
        if ((d.projects ?? []).length) {
          const text = `Choose a project for ${missing.map((x) => x.parsed.label).join(", ")} before launching.`;
          setErr(text);
          c.announce(text, true);
          requestAnimationFrame(() => picker.current?.querySelector<HTMLSelectElement>("select[aria-invalid='true'], select")?.focus());
        }
        return;
      }
    }
    const payload: LaunchItem[] = launchPayload(issues, new Map([...picks].filter(([k]) => issues.includes(k))));
    setBusy("launching");
    let refresh = false;
    try {
      const at = new Date();
      const sent = pair ? await store.launch(payload, pair) : await store.launch(payload);
      const kept = issues.filter((raw) => raw.trim());
      const r = { ...sent, results: sent.results.map((x, i) => (kept[i] !== undefined && launchRef(kept[i]) === x.issue ? { ...x, issue: kept[i] } : x)) };
      c.launched(r, pair, at);
      const said = launchSaid(r.results);
      if (said.ok) c.announce(said.ok);
      if (said.bad) c.announce(said.bad, true);
      if (!said.bad && (field.el.current?.value ?? now) === now) {
        c.setDraft("launch", "");
        c.clearPicks();
      }
      if (!said.bad && pair && onceNow.current === once) {
        c.resetOnce();
        setEditing(false);
      }
      refresh = r.results.some((x) => !x.ok && !x.pending && x.resolution !== "clarify" && (!!pair || hasNonGithub([x.issue])));
    } catch (error) {
      c.failed(errText(error));
      c.announce(`Launch failed: ${errText(error)}`, true);
    } finally {
      setBusy("");
      if (refresh) void store.refreshModels();
    }
  };

  const board = useBoard((s) => s.board);
  const flow = useBoard((s) => s.flow.data);
  const live = useBoard((s) => s.connection === "live");
  const kinds = useSense()?.reports;
  const plan = useMemo(() => planOf({ text: draft, board, flow, models: models.data, picks }), [draft, board, flow, models.data, picks]);
  const offers = useMemo(() => offersOf(plan, board, flow, kinds), [plan, board, flow, kinds]);
  const rowsKey = [...plan.lines, ...offers.ready, ...offers.reports].map((r) => r.key).join("\n");
  const list = useRef<HTMLDivElement>(null);
  useGlide({ root: list, rows: "[data-key]", signature: rowsKey, push: rowsKey, paused: hidden });
  const after = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (after.current === null) return;
    const next = after.current ? list.current?.querySelector<HTMLElement>(after.current) : null;
    after.current = null;
    (next ?? go.current)?.focus();
  }, [draft]);
  const edit = (text: string, focus: string, said: string) => {
    after.current = focus;
    c.setDraft("launch", text);
    setHeld("");
    dict.typed(SLOTS.launch);
    c.announce(said);
  };
  const add = (o: Offer) => {
    const all = [...offers.ready, ...offers.reports];
    const next = all[all.indexOf(o) + 1] ?? all[all.indexOf(o) - 1];
    edit(addEntry(draft, o.ref), next ? `[data-offer="${CSS.escape(next.ref)}"]` : "", `Added ${o.label}. Nothing starts until you press Launch.`);
  };
  const [cleared, setCleared] = useState("");
  const clear = () => {
    setCleared(draft);
    edit("", "#issues", `Took all ${plan.lines.length} lines off this launch.`);
  };
  const restore = () => {
    edit(cleared, "#issues", "Put the lines back.");
    setCleared("");
  };
  const drop = (l: Line) => {
    const next = plan.lines[l.at + 1] ? l.at + 1 : l.at;
    edit(dropEntry(draft, l.at), next ? `.mf-row:nth-child(${next}) .mf-x` : "", `Took ${l.raw} off this launch.`);
  };

  const badges = launchBadges(refs, picks, models, c.once);
  const scope = scopeText(c.once, refs.length);
  const refusal = refused === c.once ? onceRefusal(c.once, asModelsData(models.data)) : null;

  const keys = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.nativeEvent.isComposing) {
      e.preventDefault();
      form.current?.requestSubmit();
    }
  };

  const word = busy === "loading" ? "Loading projects..." : busy === "checking" ? "Checking models..." : busy === "launching" ? "Launching..." : plan.starts > 1 ? `Launch ${plan.starts}` : "Launch";

  return (
    <div className="cmp-pane" hidden={hidden}>
      <div className="cmp-body" ref={list}>
        <form ref={form} className="cmp-form" id="launch" aria-labelledby="h-launch" onSubmit={(e) => void submit(e)}>
          <h3 className="sr" id="h-launch">
            Launch tickets
          </h3>
          <label className="sr" htmlFor="issues">
            Issues to launch, one per line
          </label>
          <div className="cmp-field" data-inline={inline !== null || undefined} data-noted={plan.lines.some((l) => l.title && l.notes.length) || undefined}>
            <textarea
              ref={field.el}
              id="issues"
              wrap={inline === null ? "soft" : "off"}
              data-reload-safe=""
              rows={1}
              placeholder="One per line: owner/repo#41, PROJ-123, a URL or words"
              aria-describedby="launch-hint"
              value={draft}
              onChange={(e) => {
                c.setDraft("launch", e.target.value);
                setHeld("");
                dict.typed(SLOTS.launch);
              }}
              onKeyDown={keys}
            />
            <MicButton slot={SLOTS.launch} label="Dictate issues to launch" />
            {inline !== null ? <ManifestList plan={plan} inline onDrop={drop} /> : null}
          </div>
          {plan.lines.length > 1 ? (
            <button type="button" className="cmp-link cmp-clear" onClick={clear}>
              Clear all {plan.lines.length}
            </button>
          ) : cleared && !draft.trim() ? (
            <button type="button" className="cmp-link cmp-clear" onClick={restore}>
              Put them back
            </button>
          ) : null}
          <div ref={box}>
            <DictBox slot={SLOTS.launch} onFocusField={() => field.el.current?.focus()} />
          </div>
          {inline === null ? <ManifestList plan={plan} inline={false} onDrop={drop} /> : null}
          <div ref={picker}>
            <ProjectPicker refs={refs} models={models} err={err} />
          </div>
        </form>
        <Results />
        <NextUp offers={offers} onAdd={add} />
      </div>
      <div className="cmp-dock">
        <div className="dock-top">
          <PlanLead plan={plan} />
          <span className="dock-go">
            <button ref={go} type="submit" form="launch" className="cmp-go" id="launch-btn" disabled={!!busy} data-idle={plan.lines.length ? undefined : ""} aria-describedby={scope ? "launch-once-scope" : undefined}>
              {word}
            </button>
            <kbd className="cmp-hint" id="launch-hint">
              <span className="sr">One per line. </span>Ctrl+Enter<span className="sr"> launches.</span>
            </kbd>
          </span>
        </div>
        <Seats plan={plan} />
        {live ? null : <p className="lp-msg">The board is offline, so this is what it last knew.</p>}
        {held ? (
          <p className="lp-msg" id="launch-held">
            {held}
          </p>
        ) : null}
        {refusal ? (
          <p className="lp-msg bad" id="launch-once-err">
            {refusalText(refusal)}
          </p>
        ) : null}
        <LaunchModels
          badges={badges}
          active={!hidden}
          once={{
            editing,
            toggler,
            toggle: () => {
              if (!editing) void store.refreshModels();
              setEditing(!editing);
            },
          }}
        />
        {scope ? (
          <p className="lo-scope" id="launch-once-scope">
            <span className="mb-dot" data-mark="temp" aria-hidden="true" />
            {scope}
          </p>
        ) : null}
        {editing ? (
          <OnceEditor
            badges={badges}
            models={models}
            role={onceRole}
            setRole={setOnceRole}
            onDone={() => {
              setEditing(false);
              toggler.current?.focus();
            }}
          />
        ) : null}
      </div>
    </div>
  );
}

function AskForm({ hidden }: { hidden: boolean }) {
  const c = useComposer();
  const store = useBoardStore();
  const dict = useDictation();
  const models = useModels();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const draft = c.drafts.ask;
  const field = useField(draft, (v) => c.setDraft("ask", v));
  const box = useRef<HTMLDivElement>(null);
  const form = useRef<HTMLFormElement>(null);
  const capture = () => field.el.current?.value ?? draft;
  const lock = useLock(capture, (v: string) => ask(v));
  useSlot(SLOTS.ask, "Dictate your question", field, box, lock.submit, "Asks once the text is in.");

  useFit(field, draft, c.open && !hidden, 200);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (dict.submitLater(SLOTS.ask)) return;
    await lock.go(capture());
  };

  const ask = async (asked: string) => {
    if (!asked.trim()) return;
    setBusy(true);
    setErr("");
    try {
      await store.ask(asked.trim());
      if ((field.el.current?.value ?? asked) === asked) c.setDraft("ask", "");
      c.announce("Asked. The answer shows under Answers when it is ready.");
    } catch (error) {
      setErr(`Ask failed: ${errText(error)}`);
      c.announce(`Ask failed: ${errText(error)}`, true);
    } finally {
      setBusy(false);
    }
  };

  const keys = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    form.current?.requestSubmit();
  };

  const start = (text: string) => {
    c.setDraft("ask", text);
    dict.typed(SLOTS.ask);
    field.write(text, text.length);
    field.el.current?.focus();
  };

  return (
    <div className="cmp-pane" hidden={hidden}>
      <div className="cmp-body">
        <form ref={form} className="cmp-form" id="ask" aria-labelledby="h-ask" onSubmit={(e) => void submit(e)}>
          <h3 className="sr" id="h-ask">
            Ask your agent
          </h3>
          <div className="cmp-field">
            <textarea
              ref={field.el}
              id="question"
              data-reload-safe=""
              rows={1}
              placeholder="Ask about the board, or ask for work"
              aria-label="Question about the board, or work to launch in a project"
              aria-describedby="ask-hint"
              autoComplete="off"
              value={draft}
              onChange={(e) => {
                c.setDraft("ask", e.target.value);
                dict.typed(SLOTS.ask);
              }}
              onKeyDown={keys}
            />
            <MicButton slot={SLOTS.ask} label="Dictate your question" />
          </div>
          {err ? (
            <p className="cmp-err" id="ask-err">
              {err}
            </p>
          ) : null}
          <div ref={box}>
            <DictBox slot={SLOTS.ask} onFocusField={() => field.el.current?.focus()} />
          </div>
        </form>
        <Answers />
        <AskStart local={!!models.data?.askLocal} onPick={start} />
      </div>
      <div className="cmp-dock">
        <div className="dock-top">
          <div className="dock-say">
            <AskReads local={!!models.data?.askLocal} />
            <AskModelLine parts={askModelLine(models)} />
          </div>
          <span className="dock-go">
            <button type="submit" form="ask" className="cmp-go" id="ask-btn" disabled={busy} data-idle={draft.trim() ? undefined : ""}>
              Ask
            </button>
            <kbd className="cmp-hint" id="ask-hint">
              Enter<span className="sr"> asks. Shift+Enter adds a line.</span>
            </kbd>
          </span>
        </div>
      </div>
    </div>
  );
}

function LaunchedRow({ r }: { r: LaunchResult }) {
  const models = useModels();
  const ready = !!(models.data || models.error);
  const rest = [r.model, r.effort].filter(Boolean).join(" · ");
  const who = r.instanceId ? instanceName(r.instanceId, models.data, ready) : "";
  const tail = who || rest ? ` (${who}${who && rest ? " · " : ""}${rest}${r.modelSource ? `, ${sourceLabel(r.modelSource)}` : ""})` : "";
  const link = safeUrl(r.link);
  const label = r.label ?? r.issue;
  const unread = r.epicRun?.unread?.trim();
  return (
    <li className="good">
      <span className="out-g s-launch">
        <Glyph state="launch" />
      </span>
      <span>{`Launched ${label}${r.resolved ? ` from ${r.issue}` : ""}${tail}`}</span>
      {link ? (
        <>
          {" "}
          <ThreadLink href={link} label={`Open thread for ${label}`}>
            thread
          </ThreadLink>
        </>
      ) : null}
      {unread ? <span className="lpair">{`Launched as a plain ticket; could not read Jira map (${unread}).`}</span> : null}
    </li>
  );
}

function usePair(row: { models: ModelOverrides | null; at: string }): { text: string; id: string | undefined } {
  const d = asModelsData(useModels().data);
  const id = useId();
  const roles = LAUNCH_ROLES.flatMap((r) => {
    const m = row.models?.[r];
    return m ? [`${ROLE_NAME[r]}: ${onceLine(m, d)}`] : [];
  });
  const text = [row.at ? `Sent ${row.at}` : "", roles.length ? `This launch only: ${roles.join(" · ")}` : ""].filter(Boolean).join(" · ");
  return text ? { text, id } : { text: "", id: undefined };
}

function PairLine({ pair }: { pair: { text: string; id: string | undefined } }) {
  return pair.id ? (
    <span className="lpair" id={pair.id}>
      {pair.text}
    </span>
  ) : null;
}

function ClarifyRow({ row }: { row: Extract<OutRow, { k: "clarify" }> }) {
  const c = useComposer();
  const store = useBoardStore();
  const pair = usePair(row);
  const x = row.r;
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [text, setText] = useState("");
  const answer = async (item: { issue: string; project?: string; answer?: string; suggestion?: string }) => {
    const lists = () => asModelsData(store.getState().models.data);
    const pair = row.models ?? {};
    setBusy(true);
    setErr("");
    const first = onceRefusal(pair, lists());
    if (first) await store.refreshModels();
    else if (row.models && store.getState().models.loading) await store.modelsSettled();
    const gone = onceRefusal(pair, lists());
    if (gone) {
      const text = refusalText(gone, "Send the line again from the box with another choice.");
      setBusy(false);
      setErr(text);
      c.announce(text, true);
      return;
    }
    try {
      const r = await store.launch([row.models ? { ...item, modelOverrides: row.models } : item]);
      const y: LaunchResult = { ...r.results[0]!, issue: x.issue };
      if (item.project && !y.resolved) y.resolved = item.issue;
      c.swapRow(row.id, y);
    } catch (e) {
      setBusy(false);
      setErr(errText(e));
      c.announce(`Launch failed: ${errText(e)}`, true);
    }
  };
  return (
    <li className="clarify" data-line={x.issue}>
      <span className="lq">{`${x.issue}: ${plain(x.question ?? "")}`}</span>
      <PairLine pair={pair} />
      {x.options?.length ? (
        <div className="lopts">
          {x.options.map((o) => (
            <button
              key={`${o.project}\u0000${o.issue}`}
              type="button"
              className="cmp-btn"
              data-part="pick"
              aria-describedby={pair.id}
              disabled={busy}
              aria-label={`Launch ${o.issue} in ${o.title || o.project}`}
              onClick={() => void answer(x.suggestion ? { issue: o.issue, project: o.project, suggestion: x.suggestion } : { issue: o.issue, project: o.project })}
            >
              {`${o.title || o.project} (${o.issue})`}
            </button>
          ))}
        </div>
      ) : null}
      <form
        className="lans"
        onSubmit={(e) => {
          e.preventDefault();
          const v = text.trim();
          if (v) void answer({ issue: x.issue, answer: v });
        }}
      >
        <input type="text" autoComplete="off" data-part="answer" placeholder="Or answer in your own words" aria-label={`Answer for ${x.issue}`} aria-describedby={pair.id} disabled={busy} value={text} onChange={(e) => setText(e.target.value)} />
        <button type="submit" className="cmp-btn" data-part="send" aria-label={`Send the answer for ${x.issue}`} aria-describedby={pair.id} disabled={busy}>
          Send
        </button>
        <button
          type="button"
          className="cmp-btn cmp-quiet"
          data-part="dismiss"
          aria-label={`Dismiss ${x.issue}`}
          aria-describedby={pair.id}
          disabled={busy}
          onClick={() => {
            c.dropRow(row.id);
            c.announce(`Dismissed ${x.issue}.`);
          }}
        >
          Dismiss
        </button>
      </form>
      {err ? <p className="err">{err}</p> : null}
    </li>
  );
}

function WaitRow({ row }: { row: Extract<OutRow, { k: "wait" }> }) {
  const c = useComposer();
  const pair = usePair(row);
  return (
    <li className="wait" data-line={row.issue}>
      <span>{`Resolving ${row.issue} with the board model...`}</span>
      <PairLine pair={pair} />
      <button
        type="button"
        className="cmp-btn cmp-quiet"
        data-part="dismiss"
        aria-label={`Dismiss ${row.issue}`}
        aria-describedby={pair.id}
        onClick={() => {
          c.dropRow(row.id);
          c.announce(`Dismissed ${row.issue}. The board model may still launch it.`);
        }}
      >
        Dismiss
      </button>
    </li>
  );
}

function Row({ row }: { row: OutRow }) {
  switch (row.k) {
    case "head":
      return <li className="oh">{row.text}</li>;
    case "wait":
      return <WaitRow row={row} />;
    case "clarify":
      return <ClarifyRow row={row} />;
    case "good":
      return <LaunchedRow r={row.r} />;
    case "bad":
      return (
        <li className="bad">
          <span>{row.text}</span>
        </li>
      );
    default:
      return <li className="note">{row.text}</li>;
  }
}

interface LiveAsk extends Ask {
  dispatched?: { label?: string | null; link?: string | null; project?: string | null; projectId?: string | null } | boolean | null;
}

const ASK_ROLE: Record<string, [MarkState, string]> = { answered: ["done", "answered"], running: ["run", "running"], waiting: ["wait", "waiting"] };

function AskItem({ a, lead, now }: { a: LiveAsk; lead: boolean; now: number }) {
  const store = useBoardStore();
  const [all, setAll] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const c = useComposer();
  const [role, word] = ASK_ROLE[a.status ?? ""] ?? ["fail", a.status || "failed"];
  const answer = a.answer ?? "";
  const said = plain(answer);
  const when = age(a.answeredAt ?? a.at ?? "", now);
  const link = safeUrl(a.link);
  const asked = plain(a.question);
  const quoted = `"${asked}"`;
  const sent = a.dispatched && typeof a.dispatched === "object" ? a.dispatched : null;
  const sentLink = sent ? safeUrl(sent.link) : null;
  const box = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(false);
  const [measured, setMeasured] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const check = () => {
      setMeasured(el.clientHeight > 0);
      if (!el.closest("[data-open]")) setOver(el.scrollHeight > el.clientHeight + 1);
    };
    check();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
    ro?.observe(el);
    return () => ro?.disconnect();
  }, [answer]);
  const long = !!answer && (all || over || (!measured && (longAnswer(said) || said.length > 120)));
  return (
    <li className="ask" data-ask={a.id} data-lead={lead || undefined} data-open={all ? "" : undefined}>
      <span className="aq" title={asked}>
        {asked}
      </span>
      <div className="ah">
        <Mark state={role} word={word} />
        {when ? <span className="meta num">{when === "now" ? "just now" : `${when} ago`}</span> : null}
        {link ? (
          <ThreadLink href={link} label={`Open thread for the question ${quoted}`}>
            thread
          </ThreadLink>
        ) : a.local ? (
          <span className="meta" title="Answered from the board's data, with no thread">
            from the board
          </span>
        ) : null}
        {isClosedAsk(a) ? (
          <button
            type="button"
            className="cmp-btn"
            aria-label={`Settle the question ${quoted}`}
            aria-disabled={busy ? "true" : undefined}
            onClick={() => {
              if (busy) return;
              setBusy(true);
              setErr("");
              store
                .archiveAction({ kind: "settleAsk", id: a.id })
                .catch((e: unknown) => {
                  const text = `Could not settle ${quoted}: ${errText(e)}`;
                  setErr(text);
                  c.announce(text, true);
                })
                .finally(() => setBusy(false));
            }}
          >
            Settle
          </button>
        ) : null}
      </div>
      <div ref={box} className={answer ? "aa md" : "aa wait"} title={said || undefined}>
        {answer ? (
          <RefTime at={askRefAt(a)}>
            <Markdown blocks={mdBlocks(answer, !!a.answerCut)} className="md" />
          </RefTime>
        ) : (
          <p>{a.status === "running" ? "No answer yet." : a.status === "waiting" ? "The thread is waiting for input." : `No answer (${a.status || "failed"}).`}</p>
        )}
      </div>
      {long ? (
        <button type="button" className="cmp-link meta" aria-expanded={all} aria-label={`Show all of the answer to ${quoted}`} onClick={() => setAll((v) => !v)}>
          {all ? "Show less" : "Show all"}
        </button>
      ) : null}
      {err ? <p className="err">{err}</p> : null}
      {sent ? (
        <p className="ad meta">
          {"Launched "}
          {sentLink ? (
            <ThreadLink href={sentLink} label={`Open the launched thread "${sent.label || "a thread"}"`}>
              {sent.label || "a thread"}
            </ThreadLink>
          ) : (
            <span>{sent.label || "a thread"}</span>
          )}
          {` in ${sent.project || sent.projectId || "its project"}`}
        </p>
      ) : null}
    </li>
  );
}

const GONE_MS = 4000;

interface AskRow {
  a: LiveAsk;
  gone: boolean;
}

function askRows(prev: readonly AskRow[], asks: readonly LiveAsk[], dropped: ReadonlySet<string>): AskRow[] {
  const out: AskRow[] = asks.map((a) => ({ a, gone: false }));
  const live = new Set(asks.map((a) => a.id));
  prev.forEach((r, i) => {
    if (!live.has(r.a.id) && !dropped.has(r.a.id)) out.splice(Math.min(i, out.length), 0, { a: r.a, gone: true });
  });
  return out;
}

function useAskRows(asks: readonly LiveAsk[]) {
  const box = useRef<HTMLDivElement | null>(null);
  const shown = useRef<AskRow[]>([]);
  const dropped = useRef(new Set<string>());
  const timers = useRef(new Map<string, number>());
  const heights = useRef(new Map<string, number>());
  const inside = useRef({ focus: false, pointer: false });
  const [, bump] = useState(0);
  const rows = askRows(shown.current, asks, dropped.current);

  useLayoutEffect(() => {
    const el = box.current;
    shown.current = rows;
    const drop = (id: string) => {
      timers.current.delete(id);
      dropped.current.add(id);
      bump((n) => n + 1);
    };
    for (const id of dropped.current) if (!rows.some((r) => r.a.id === id)) dropped.current.delete(id);
    for (const [id, t] of timers.current) {
      if (rows.some((r) => r.gone && r.a.id === id)) continue;
      window.clearTimeout(t);
      timers.current.delete(id);
    }
    for (const r of rows) {
      const li = el?.querySelector<HTMLElement>(`li[data-ask="${CSS.escape(r.a.id)}"]`);
      if (!r.gone) {
        if (li) heights.current.set(r.a.id, li.getBoundingClientRect().height);
        continue;
      }
      if (timers.current.has(r.a.id)) continue;
      const a = document.activeElement;
      const focus = !!(el && a && el.contains(a)) || ((!a || a === document.body) && inside.current.focus);
      if (!focus && !inside.current.pointer) {
        drop(r.a.id);
        continue;
      }
      if (li && (!a || a === document.body)) li.focus();
      const reap = () => {
        const cur = el?.querySelector<HTMLElement>(`li[data-ask="${CSS.escape(r.a.id)}"]`);
        if (cur?.contains(document.activeElement)) timers.current.set(r.a.id, window.setTimeout(reap, GONE_MS));
        else drop(r.a.id);
      };
      timers.current.set(r.a.id, window.setTimeout(reap, GONE_MS));
    }
  });

  useEffect(() => {
    const all = timers.current;
    return () => {
      for (const t of all.values()) window.clearTimeout(t);
      all.clear();
    };
  }, []);

  const ref = useCallback((el: HTMLDivElement | null) => {
    if (!el) inside.current = { focus: false, pointer: false };
    box.current = el;
  }, []);

  const on = {
    ref,
    onFocus: () => {
      inside.current.focus = true;
    },
    onBlur: (e: ReactFocusEvent<HTMLDivElement>) => {
      if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) inside.current.focus = false;
    },
    onPointerEnter: () => {
      inside.current.pointer = true;
    },
    onPointerLeave: () => {
      inside.current.pointer = false;
    },
  };
  return { rows, on, height: (id: string) => heights.current.get(id) };
}

function GoneAsk({ a, height }: { a: LiveAsk; height: number | undefined }) {
  return (
    <li className="ask ask-gone meta" data-ask={a.id} data-gone="" tabIndex={-1} style={height ? { height, boxSizing: "border-box" } : undefined}>
      <span>Settled</span>
    </li>
  );
}

function Results() {
  const c = useComposer();
  if (!c.rows.length) return null;
  return (
    <div className="cmp-out">
      <ul id="launch-out" aria-label="Launch results">
        {c.rows.map((r) => (
          <Row key={r.id} row={r} />
        ))}
      </ul>
    </div>
  );
}

function Answers() {
  const asks = asksOf(useBoard((s) => s.board?.asks)) as LiveAsk[];
  const { rows, on, height } = useAskRows(asks);
  const now = useNow(AGE_TICK_MS);
  if (!rows.length) return null;
  const lead = rows.find((r) => !r.gone && !!r.a.answer)?.a.id;
  return (
    <div className="cmp-out" {...on}>
      <p className="oh" id="asks-h">
        Answers
      </p>
      <ul id="asks" aria-labelledby="asks-h">
        {rows.map((r) => (r.gone ? <GoneAsk key={r.a.id} a={r.a} height={height(r.a.id)} /> : <AskItem key={r.a.id} a={r.a} lead={r.a.id === lead} now={now} />))}
      </ul>
    </div>
  );
}

function Said() {
  const { said } = useComposer();
  return (
    <>
      <p className="sr" role="status" aria-live="polite">
        {said.urgent ? "" : said.text}
      </p>
      <p className="sr" aria-live="assertive">
        {said.urgent ? said.text : ""}
      </p>
    </>
  );
}

export function Composer(): ReactNode {
  const c = useComposer();
  const dialog = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const titleId = useId();
  const leaving = useLeaving(c.open, dialog);

  useLayoutEffect(() => {
    if (!c.open) return;
    const trap = (e: FocusEvent) => {
      const d = dialog.current;
      if (!d || !(e.target instanceof Element) || d.contains(e.target) || e.target.closest("dialog[open], [role='menu']")) return;
      title.current?.focus();
    };
    document.addEventListener("focusin", trap);
    return () => document.removeEventListener("focusin", trap);
  }, [c.open]);

  const { open, close } = c;
  useEffect(() => {
    if (!open) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || e.isComposing) return;
      const t = e.target;
      if (t instanceof Element && (dialog.current?.contains(t) || t.closest("dialog[open], [role='menu']"))) return;
      e.preventDefault();
      close(true);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, close]);

  useLayoutEffect(() => {
    if (!open) return;
    const a = document.activeElement;
    if (!a || a === document.body) title.current?.focus();
  }, [open, c.rows]);

  useEffect(() => {
    if (!c.open) return;
    const d = dialog.current;
    const want = c.mode === "ask" ? "#question" : c.focus.go ? "#launch-btn" : "#issues";
    d?.querySelector<HTMLElement>(want)?.focus();
  }, [c.focus]);

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      c.close(true);
      return;
    }
    if (e.key !== "Tab" || !dialog.current) return;
    const list = [...dialog.current.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => !el.closest("[hidden]"));
    const first = list[0];
    const last = list[list.length - 1];
    if (!first || !last) return;
    if (e.shiftKey && (document.activeElement === first || document.activeElement === title.current)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  return (
    <>
      <Said />
      {c.open || leaving ? <div className="cmp-scrim" aria-hidden="true" {...(leaving ? LEAVING : null)} onClick={() => c.close(true)} /> : null}
      <div ref={dialog} id="composer" className="cmp" role="dialog" aria-modal="true" {...(leaving ? LEAVING : null)} aria-labelledby={titleId} data-mode={c.mode} hidden={!c.open && !leaving} onKeyDown={onKey}>
        <div className="cmp-top">
          <h2 id={titleId} ref={title} tabIndex={-1}>
            {HEAD[c.mode]}
          </h2>
          <div className="cmp-mode" role="group" aria-label="Launch or Ask">
            <button type="button" className="cmp-tab" id="mode-launch" aria-pressed={c.mode === "launch"} onClick={() => c.setMode("launch")}>
              Launch
            </button>
            <button type="button" className="cmp-tab" id="mode-ask" aria-pressed={c.mode === "ask"} onClick={() => c.setMode("ask")}>
              Ask
            </button>
          </div>
          <button type="button" className="cmp-x" aria-label="Close Launch and Ask" title="Close (Esc)" onClick={() => c.close(true)}>
            <Icon name="dismiss" />
          </button>
        </div>
        <Leaving.Provider value={leaving}>
          <LaunchForm hidden={c.mode !== "launch"} />
          <AskForm hidden={c.mode !== "ask"} />
        </Leaving.Provider>
      </div>
    </>
  );
}
