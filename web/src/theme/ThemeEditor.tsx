import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { isApiError } from "../api/errors";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { ThemeClient } from "../api/themes";
import { useExit } from "../layout/Exits";
import { IconButton } from "../layout/IconButton";
import { BUILTIN_IDS } from "./builtins";
import { isColor } from "./color";
import { checkDraft, downloadFile, exportText, fieldPath, modeValues, newThemeId, otherMode, OVERRIDE_GROUPS, rename, setOverride, setSeed, swatch, type EditTarget, type Seed } from "./editor";
import type { Appearance } from "./generate";
import { restorable } from "./library";
import type { ThemePainter } from "./paint";
import type { Refusal } from "./resolve";
import type { Role } from "./roles";
import type { Problem, ThemeFile } from "./schema";
import { Segmented, type SegmentOption } from "./Segmented";
import "./editor.css";

const EDIT_MODES: readonly SegmentOption<Appearance>[] = [
  { value: "light", label: "Light", icon: "themeLight" },
  { value: "dark", label: "Dark", icon: "themeDark" },
];

export const WRITE_STALL_MS = 10_000;

interface Failure {
  action: "save" | "delete";
  message: string;
  problems: Problem[];
  refusals: Refusal[];
}

const list = <T,>(data: unknown, key: string): T[] => {
  const v = data !== null && typeof data === "object" ? (data as Record<string, unknown>)[key] : undefined;
  return Array.isArray(v) ? (v as T[]) : [];
};

function failureOf(action: Failure["action"], e: unknown): Failure {
  if (isApiError(e)) return { action, message: e.message, problems: list<Problem>(e.data, "problems"), refusals: list<Refusal>(e.data, "refusals") };
  return { action, message: e instanceof Error ? e.message : String(e), problems: [], refusals: [] };
}

const problemText = (p: Problem) => (p.path ? `${p.path}: ${p.message}` : p.message);

function refusalOrder(list: readonly Refusal[], mode: Appearance): Refusal[] {
  const sorted = [...list].sort((a, b) => Number(b.mode === mode) - Number(a.mode === mode));
  const seen = new Set<string>();
  const first: Refusal[] = [];
  const rest: Refusal[] = [];
  for (const r of sorted) {
    const key = `${r.mode} ${r.role}`;
    (seen.has(key) ? rest : first).push(r);
    seen.add(key);
  }
  return [...first, ...rest];
}

interface ColorFieldProps {
  id: string;
  label: string;
  value: string;
  invalid: boolean;
  note?: string;
  onChange: (value: string) => void;
  onBad: (id: string, label: string, text: string | null) => void;
  onReset?: () => void;
  resetLabel?: string;
}

function ColorField({ id, label, value, invalid, note, onChange, onBad, onReset, resetLabel }: ColorFieldProps) {
  const [text, setText] = useState(value);
  const [seen, setSeen] = useState(value);
  if (value !== seen) {
    setSeen(value);
    setText(value);
  }
  const bad = !isColor(text.trim());
  useEffect(() => onBad(id, label, bad ? text : null), [id, label, bad, text, onBad]);
  useEffect(() => () => onBad(id, label, null), [id, label, onBad]);
  const noteId = `${id}-note`;
  return (
    <div className="te-color" data-field={label}>
      <label className="te-label" htmlFor={id}>
        {label}
      </label>
      <input className="te-swatch" type="color" aria-label={`${label} color`} value={swatch(value)} onChange={(e) => onChange(e.target.value)} />
      <input
        id={id}
        className="te-hex"
        type="text"
        value={text}
        spellCheck={false}
        autoComplete="off"
        aria-invalid={invalid || bad ? true : undefined}
        aria-describedby={note ? noteId : undefined}
        onMouseDown={(e) => {
          if (e.button !== 0 || e.currentTarget === document.activeElement) return;
          e.preventDefault();
          e.currentTarget.focus();
        }}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => {
          setText(e.target.value);
          const next = e.target.value.trim();
          if (isColor(next)) onChange(next);
        }}
      />
      {onReset ? (
        <IconButton icon="dismiss" small label={resetLabel ?? `Reset ${label}`} className="pbtn quiet te-reset" onClick={onReset} />
      ) : null}
      {note ? (
        <span id={noteId} className="te-note">
          {note}
        </span>
      ) : null}
    </div>
  );
}

export interface ThemeEditorProps {
  target: EditTarget;
  saveEffect?: string;
  navigation?: ReactNode;
  startMode: Appearance;
  takenIds: readonly string[];
  themes: ThemeClient;
  painter: ThemePainter;
  onCancel: () => void;
  onSaved: (saved: ThemeSaved, mode: Appearance) => void;
  onDeleted: (deleted: ThemeDeleted, file: ThemeFile) => void;
  onBusy?: (busy: boolean) => void;
  onTouch?: () => void;
  onWriting?: (writing: boolean) => void;
  locked?: boolean;
  describe?: (file: ThemeFile, mode: Appearance) => ReactNode;
  paused?: boolean;
}

export function ThemeEditor({ target, saveEffect, navigation, startMode, takenIds, themes, painter, onCancel, onSaved, onDeleted, onBusy, onTouch, onWriting, locked = false, describe, paused = false }: ThemeEditorProps) {
  const [file, setFile] = useState<ThemeFile>(target.file);
  const [mode, setMode] = useState<Appearance>(startMode);
  const [busy, setBusy] = useState<"save" | "delete" | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [adding, setAdding] = useState<Role | "">("");
  const [focusRole, setFocusRole] = useState<Role | null>(null);
  const [bad, setBad] = useState<Record<string, { label: string; text: string }>>({});
  const [stalled, setStalled] = useState(false);
  const [confirm, setConfirm] = useState<"delete" | "save" | null>(null);
  const keepable = useMemo(() => !target.id || restorable(target.id, target.file), [target]);
  const held = busy !== null && !stalled;
  const uid = useId();
  const titleId = `${uid}-title`;
  const nameRef = useRef<HTMLInputElement>(null);
  const issuesRef = useRef<HTMLDivElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const exit = useExit(rootRef);
  const keepRef = useRef<HTMLButtonElement>(null);
  const deleteRef = useRef<HTMLButtonElement>(null);
  const saveRef = useRef<HTMLButtonElement>(null);
  const backTo = useRef<"delete" | "save" | null>(null);
  const lastGood = useRef<{ theme: NonNullable<ReturnType<typeof checkDraft>["theme"]>; dark: boolean } | null>(null);
  const check = useMemo(() => checkDraft(file), [file]);
  const values = modeValues(file, mode);
  const palette = check.theme?.[mode] ?? null;
  const fieldId = (field: string) => `${uid}-${field}`;

  useLayoutEffect(() => nameRef.current?.focus(), []);

  useEffect(() => {
    if (check.theme && check.refusals.length === 0) lastGood.current = { theme: check.theme, dark: mode === "dark" };
    const last = lastGood.current;
    if (paused) painter.restore();
    else if (last) painter.preview(last.theme, last.dark);
  }, [paused, check.theme, check.refusals.length, mode, painter]);

  useLayoutEffect(() => {
    if (confirm) keepRef.current?.focus();
    else if (backTo.current) (backTo.current === "save" ? saveRef : deleteRef).current?.focus();
    backTo.current = null;
  }, [confirm]);

  useEffect(() => {
    setStalled(false);
    if (busy === null) return;
    const timer = window.setTimeout(() => setStalled(true), WRITE_STALL_MS);
    return () => window.clearTimeout(timer);
  }, [busy]);

  useEffect(() => {
    if (!exit) onBusy?.(held);
  }, [held, onBusy, exit]);

  const writing = busy !== null;
  useEffect(() => {
    if (!exit) onWriting?.(writing);
  }, [writing, onWriting, exit]);
  useEffect(() => (exit ? undefined : () => onWriting?.(false)), [onWriting, exit]);
  useEffect(() => (exit ? undefined : () => onBusy?.(false)), [onBusy, exit]);

  const onBad = useCallback((id: string, label: string, text: string | null) => {
    setBad((was) => {
      if ((was[id]?.text ?? null) === text) return was;
      const next = { ...was };
      if (text === null) delete next[id];
      else next[id] = { label, text };
      return next;
    });
  }, []);

  useEffect(() => {
    if (exit) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing || e.defaultPrevented) return;
      const other = e.target instanceof Element ? e.target.closest('dialog, [role="dialog"]') : null;
      if (other && other !== rootRef.current) return;
      e.preventDefault();
      e.stopPropagation();
      if (!held) onCancel();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [held, onCancel, exit]);

  useEffect(() => {
    if (failure) issuesRef.current?.focus();
  }, [failure]);

  useEffect(() => {
    if (!focusRole) return;
    document.getElementById(fieldId(`role-${focusRole}`))?.focus();
    setFocusRole(null);
  });

  const edit = (next: ThemeFile) => {
    setFailure(null);
    setFile(next);
  };

  const invalid = (field: Seed | Role, kind: "seed" | "role") => {
    const path = fieldPath(file, mode, field, kind);
    return check.problems.some((p) => p.path === path) || (kind === "role" && check.refusals.some((r) => r.mode === mode && r.role === field));
  };

  const badFields = Object.values(bad).map(({ label, text }) => `${label}: “${text}” is not a color.`);
  const issues = [
    ...badFields,
    ...(failure ? (failure.problems.length + failure.refusals.length > 0 ? [...failure.problems.map(problemText), ...failure.refusals.map((r) => r.message)] : [failure.message]) : []),
    ...check.problems.map(problemText),
    ...refusalOrder(check.refusals, mode).map((r) => r.message),
  ];
  const blocked = badFields.length + check.problems.length + check.refusals.length > 0;
  const refused = blocked || (failure !== null && failure.problems.length + failure.refusals.length > 0);
  const canSave = !refused && busy === null && !locked;

  const save = async (sure: boolean) => {
    if (!canSave || !check.file) return;
    if (target.id && !keepable && !sure) {
      setConfirm("save");
      return;
    }
    setConfirm(null);
    setBusy("save");
    setFailure(null);
    const draft = check.file;
    try {
      const saved = target.id ? await themes.save(target.id, draft, target.version ? { version: target.version } : undefined) : await saveCopy(draft);
      onSaved(saved, mode);
    } catch (e) {
      setFailure(failureOf("save", e));
      setBusy(null);
    }
  };

  const saveCopy = async (draft: ThemeFile): Promise<ThemeSaved> => {
    try {
      return await themes.save(newThemeId(draft.name, BUILTIN_IDS, takenIds), draft, { create: true });
    } catch (e) {
      if (!isApiError(e) || e.status !== 412) throw e;
      const fresh = await themes.list();
      const taken = [...fresh.themes.map((t) => t.id), ...fresh.discarded, ...takenIds, newThemeId(draft.name, BUILTIN_IDS, takenIds)];
      return themes.save(newThemeId(draft.name, BUILTIN_IDS, taken), draft, { create: true });
    }
  };

  const keep = () => {
    backTo.current = confirm;
    setConfirm(null);
  };

  const remove = async (sure: boolean) => {
    if (!target.id || busy !== null || locked) return;
    if (!keepable && !sure) {
      setConfirm("delete");
      return;
    }
    setConfirm(null);
    setBusy("delete");
    setFailure(null);
    try {
      onDeleted(await themes.remove(target.id, target.version ? { version: target.version } : undefined), target.file);
    } catch (e) {
      setFailure(failureOf("delete", e));
      setBusy(null);
    }
  };

  const exportFile = () => {
    if (!check.file || refused) return;
    downloadFile(`${target.id ?? newThemeId(check.file.name, BUILTIN_IDS, takenIds)}.json`, exportText(check.file));
  };

  const switchMode = (next: Appearance) => {
    setMode(next);
    setAdding("");
  };

  const primary = mode === file.appearance;
  const seedField = (seed: Seed, label: string) => {
    const own = values[seed];
    const shown = own ?? (seed === "accent" ? file.accent : (palette?.canvas ?? file.canvas));
    return (
      <ColorField
        key={`${mode}-${seed}`}
        id={fieldId(seed)}
        label={label}
        value={shown}
        invalid={invalid(seed, "seed")}
        note={own || primary ? undefined : seed === "canvas" ? `Made from the ${otherMode(mode)} canvas.` : `Same as the ${otherMode(mode)} accent.`}
        onChange={(v) => edit(setSeed(file, mode, seed, v))}
        onBad={onBad}
        onReset={own && !primary ? () => edit(setSeed(file, mode, seed, null)) : undefined}
        resetLabel={`Reset the ${mode} ${seed}`}
      />
    );
  };

  const overridden = Object.keys(values.colors) as Role[];
  const addable = OVERRIDE_GROUPS.map((g) => ({ ...g, roles: g.roles.filter((r) => !overridden.includes(r)) })).filter((g) => g.roles.length > 0);
  const add = () => {
    if (!adding || overridden.includes(adding)) return;
    edit(setOverride(file, mode, adding, palette?.[adding] ?? "#808080"));
    setFocusRole(adding);
    setAdding("");
  };

  return (
    <div ref={rootRef} className="pop tp-pop te" role="dialog" aria-labelledby={titleId} onInputCapture={onTouch} onClickCapture={onTouch} {...exit}>
      <div className="te-head">
        <h2 id={titleId} className="te-title">
          {target.id ? `Edit ${target.baseName}` : `Customize ${target.baseName}`}
        </h2>
        {navigation}
        <span className="te-sub">
          {target.id
            ? "Saves over this theme in your themes."
            : target.seeded
              ? `Saves a copy in your themes. ${target.baseName} keeps its own colors outside the checks, so the copy starts from its canvas and accent and some colors differ.`
              : "Saves a copy in your themes."}
        </span>
      </div>
      <div className="te-body">
        <div className="te-name">
          <label className="te-label" htmlFor={fieldId("name")}>
            Name
          </label>
          <input
            ref={nameRef}
            id={fieldId("name")}
            className="te-text"
            type="text"
            value={file.name}
            maxLength={64}
            autoComplete="off"
            aria-invalid={check.problems.some((p) => p.path === "name") ? true : undefined}
            onChange={(e) => edit(rename(file, e.target.value))}
          />
        </div>
        <Segmented legend="Editing" options={EDIT_MODES} value={mode} onChange={switchMode} id={`${uid}-mode`} />
        <fieldset className="te-group">
          <legend className="te-legend">Seeds</legend>
          {seedField("canvas", "Canvas")}
          {seedField("accent", "Accent")}
        </fieldset>
        <fieldset className="te-group">
          <legend className="te-legend">Overrides</legend>
          {overridden.length === 0 ? <p className="te-note">No role is set by hand in {mode} mode.</p> : null}
          {overridden.map((role) => (
            <ColorField
              key={`${mode}-${role}`}
              id={fieldId(`role-${role}`)}
              label={role}
              value={values.colors[role]!}
              invalid={invalid(role, "role")}
              onChange={(v) => edit(setOverride(file, mode, role, v))}
              onBad={onBad}
              onReset={() => edit(setOverride(file, mode, role, null))}
              resetLabel={`Remove the ${role} override`}
            />
          ))}
          {addable.length > 0 ? (
            <div className="te-add">
              <select aria-label="Role to override" className="te-select" value={adding} onChange={(e) => setAdding(e.target.value as Role | "")}>
                <option value="">Choose a role…</option>
                {addable.map((g) => (
                  <optgroup key={g.label} label={g.label}>
                    {g.roles.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </optgroup>
                ))}
              </select>
              <button type="button" className="pbtn" disabled={!adding || overridden.includes(adding)} onClick={add}>
                Add override
              </button>
            </div>
          ) : null}
        </fieldset>
        <div ref={issuesRef} tabIndex={-1} className={`te-issues${issues.length > 0 ? " is-fail" : ""}`}>
          <p className="te-summary" role="status">
            {busy !== null && stalled
              ? `Still waiting for the board. Cancel closes the editor, and the ${busy} may still go through.`
              : busy === "save"
                ? "Saving…"
                : busy === "delete"
                  ? "Deleting…"
                : refused
                  ? `Save is blocked: ${issues.length === 1 ? "1 problem" : `${issues.length} problems`}.`
                  : failure
                    ? `Could not ${failure.action} ${target.id ? target.baseName : "the theme"}.`
                    : "Passes the contrast and signal checks."}
          </p>
          {issues.length > 0 ? (
            <ul className="te-list" aria-label="Problems">
              {issues.map((text, i) => (
                <li key={i}>{text}</li>
              ))}
            </ul>
          ) : null}
        </div>
        {describe ? describe(check.file ?? file, mode) : null}
      </div>
      <div className="te-foot">
        {saveEffect && confirm !== "delete" && <span className="te-impact" id={fieldId("effect")}>{saveEffect}</span>}
        {confirm === "delete" ? (
          <div className="te-confirm" role="group" aria-label={`Delete ${target.baseName} for good?`}>
            <p className="te-warn" role="alert">
              {target.baseName} no longer passes the board's checks, so Undo cannot bring it back. Export it from Settings &gt; Themes first to keep a copy.
            </p>
            <span className="te-side">
              <button type="button" ref={keepRef} className="pbtn" onClick={keep}>
                Keep it
              </button>
              <button type="button" className="pbtn quiet te-delete" disabled={busy !== null || locked} onClick={() => void remove(true)}>
                Delete for good
              </button>
            </span>
          </div>
        ) : confirm === "save" ? (
          <div className="te-confirm" role="group" aria-label={`Save over ${target.baseName}?`}>
            <p className="te-warn" role="alert">
              The saved {target.baseName} no longer passes the board's checks, so Undo cannot bring it back after you save over it. Export it from Settings &gt; Themes first to keep a copy.
            </p>
            <span className="te-side">
              <button type="button" ref={keepRef} className="pbtn" onClick={keep}>
                Keep editing
              </button>
              <button type="button" className="pbtn te-save" aria-describedby={saveEffect ? fieldId("effect") : undefined} disabled={!canSave} onClick={() => void save(true)}>
                Save over it
              </button>
            </span>
          </div>
        ) : null}
        <span className="te-side">
          {target.id && confirm !== "delete" ? (
            <button type="button" ref={deleteRef} className="pbtn quiet te-delete" disabled={busy !== null || locked} onClick={() => void remove(false)}>
              Delete
            </button>
          ) : null}
          <button type="button" className="pbtn quiet" disabled={refused} onClick={exportFile}>
            Export
          </button>
        </span>
        <span className="te-side">
          <button type="button" className="pbtn" disabled={held} onClick={onCancel}>
            Cancel
          </button>
          {confirm !== "save" ? (
            <button type="button" ref={saveRef} className="pbtn te-save" aria-describedby={saveEffect && confirm !== "delete" ? fieldId("effect") : undefined} disabled={!canSave} onClick={() => void save(false)}>
              Save
            </button>
          ) : null}
        </span>
      </div>
    </div>
  );
}
