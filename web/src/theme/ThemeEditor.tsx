import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { isApiError } from "../api/errors";
import type { ThemeDeleted } from "../api/generated/ThemeDeleted";
import type { ThemeSaved } from "../api/generated/ThemeSaved";
import type { ThemeClient } from "../api/themes";
import { IconButton } from "../layout/IconButton";
import { BUILTIN_IDS } from "./builtins";
import { isColor } from "./color";
import { checkDraft, downloadFile, exportText, fieldPath, modeValues, newThemeId, otherMode, OVERRIDE_GROUPS, rename, setOverride, setSeed, swatch, type EditTarget, type Seed } from "./editor";
import type { Appearance } from "./generate";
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

const SHOWN_ISSUES = 8;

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

interface ColorFieldProps {
  id: string;
  label: string;
  value: string;
  invalid: boolean;
  note?: string;
  onChange: (value: string) => void;
  onReset?: () => void;
  resetLabel?: string;
}

function ColorField({ id, label, value, invalid, note, onChange, onReset, resetLabel }: ColorFieldProps) {
  const [text, setText] = useState(value);
  const [seen, setSeen] = useState(value);
  if (value !== seen) {
    setSeen(value);
    setText(value);
  }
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
        aria-invalid={invalid || !isColor(text.trim()) ? true : undefined}
        aria-describedby={note ? noteId : undefined}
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
  startMode: Appearance;
  takenIds: readonly string[];
  themes: ThemeClient;
  painter: ThemePainter;
  onCancel: () => void;
  onSaved: (saved: ThemeSaved, mode: Appearance) => void;
  onDeleted: (deleted: ThemeDeleted, file: ThemeFile) => void;
}

export function ThemeEditor({ target, startMode, takenIds, themes, painter, onCancel, onSaved, onDeleted }: ThemeEditorProps) {
  const [file, setFile] = useState<ThemeFile>(target.file);
  const [mode, setMode] = useState<Appearance>(startMode);
  const [busy, setBusy] = useState<"save" | "delete" | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [adding, setAdding] = useState<Role | "">("");
  const [focusRole, setFocusRole] = useState<Role | null>(null);
  const uid = useId();
  const titleId = `${uid}-title`;
  const nameRef = useRef<HTMLInputElement>(null);
  const issuesRef = useRef<HTMLDivElement>(null);
  const check = useMemo(() => checkDraft(file), [file]);
  const values = modeValues(file, mode);
  const palette = check.theme?.[mode] ?? null;
  const fieldId = (field: string) => `${uid}-${field}`;

  useLayoutEffect(() => nameRef.current?.focus(), []);

  useEffect(() => {
    if (check.theme) painter.preview(check.theme, mode === "dark");
  }, [check.theme, mode, painter]);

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

  const invalid = (field: Seed | Role) => {
    const path = fieldPath(file, mode, field);
    return check.problems.some((p) => p.path === path) || check.refusals.some((r) => r.mode === mode && r.role === field);
  };

  const issues = [
    ...(failure ? (failure.problems.length + failure.refusals.length > 0 ? [...failure.problems.map(problemText), ...failure.refusals.map((r) => r.message)] : [failure.message]) : []),
    ...check.problems.map(problemText),
    ...[...check.refusals].sort((a, b) => Number(b.mode === mode) - Number(a.mode === mode)).map((r) => r.message),
  ];
  const blocked = check.problems.length + check.refusals.length > 0;
  const refused = blocked || (failure !== null && failure.problems.length + failure.refusals.length > 0);
  const canSave = !refused && busy === null;

  const save = async () => {
    if (!canSave || !check.file) return;
    setBusy("save");
    setFailure(null);
    const id = target.id ?? newThemeId(check.file.name, BUILTIN_IDS, takenIds);
    try {
      const saved = await themes.save(id, check.file);
      onSaved(saved, mode);
    } catch (e) {
      setFailure(failureOf("save", e));
      setBusy(null);
    }
  };

  const remove = async () => {
    if (!target.id || busy !== null) return;
    setBusy("delete");
    setFailure(null);
    try {
      onDeleted(await themes.remove(target.id), target.file);
    } catch (e) {
      setFailure(failureOf("delete", e));
      setBusy(null);
    }
  };

  const exportFile = () => {
    if (!check.file || blocked) return;
    downloadFile(`${target.id ?? newThemeId(check.file.name, BUILTIN_IDS, takenIds)}.json`, exportText(check.file));
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    onCancel();
  };

  const primary = mode === file.appearance;
  const seedField = (seed: Seed, label: string) => {
    const own = values[seed];
    const shown = own ?? (seed === "accent" ? file.accent : (palette?.canvas ?? file.canvas));
    return (
      <ColorField
        id={fieldId(seed)}
        label={label}
        value={shown}
        invalid={invalid(seed)}
        note={own || primary ? undefined : seed === "canvas" ? `Made from the ${otherMode(mode)} canvas.` : `Same as the ${otherMode(mode)} accent.`}
        onChange={(v) => edit(setSeed(file, mode, seed, v))}
        onReset={own && !primary ? () => edit(setSeed(file, mode, seed, null)) : undefined}
        resetLabel={`Reset the ${mode} ${seed}`}
      />
    );
  };

  const overridden = Object.keys(values.colors) as Role[];
  const addable = OVERRIDE_GROUPS.map((g) => ({ ...g, roles: g.roles.filter((r) => !overridden.includes(r)) })).filter((g) => g.roles.length > 0);
  const add = () => {
    if (!adding) return;
    edit(setOverride(file, mode, adding, palette?.[adding] ?? "#808080"));
    setFocusRole(adding);
    setAdding("");
  };

  return (
    <div className="pop tp-pop te" role="dialog" aria-labelledby={titleId} onKeyDown={onKeyDown}>
      <div className="te-head">
        <h2 id={titleId} className="te-title">
          {target.id ? `Edit ${target.baseName}` : `Customize ${target.baseName}`}
        </h2>
        <span className="te-sub">{target.id ? "Saves over this theme in your themes." : "Saves a copy in your themes."}</span>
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
        <Segmented legend="Editing" options={EDIT_MODES} value={mode} onChange={setMode} id={`${uid}-mode`} />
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
              invalid={invalid(role)}
              onChange={(v) => edit(setOverride(file, mode, role, v))}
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
              <button type="button" className="pbtn" disabled={!adding} onClick={add}>
                Add override
              </button>
            </div>
          ) : null}
        </fieldset>
        <div ref={issuesRef} tabIndex={-1} className={`te-issues${issues.length > 0 ? " is-fail" : ""}`}>
          <p className="te-summary" role="status">
            {busy === "save"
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
              {issues.slice(0, SHOWN_ISSUES).map((text, i) => (
                <li key={i}>{text}</li>
              ))}
              {issues.length > SHOWN_ISSUES ? <li>and {issues.length - SHOWN_ISSUES} more</li> : null}
            </ul>
          ) : null}
        </div>
      </div>
      <div className="te-foot">
        <span className="te-side">
          {target.id ? (
            <button type="button" className="pbtn quiet te-delete" disabled={busy !== null} onClick={() => void remove()}>
              Delete
            </button>
          ) : null}
          <button type="button" className="pbtn quiet" disabled={blocked} onClick={exportFile}>
            Export
          </button>
        </span>
        <span className="te-side">
          <button type="button" className="pbtn" onClick={onCancel}>
            Cancel
          </button>
          <button type="button" className="pbtn te-save" disabled={!canSave} onClick={() => void save()}>
            Save
          </button>
        </span>
      </div>
    </div>
  );
}
