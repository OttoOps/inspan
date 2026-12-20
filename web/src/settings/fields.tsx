import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import {
  confEntryText,
  confListText,
  confNumberPart,
  copyJson,
  getAt,
  inexact,
  isObj,
  NOT_NUMBER,
  OPT_NULL,
  OPT_TYPED,
  pretty,
  sameJson,
  TOO_LARGE,
  type Json,
} from "./conf";
import type { ConfModel } from "./model";
import { SettingLink } from "./SectionLinks";
import { Segmented } from "../theme/Segmented";
import type { FieldSpec, Option } from "./sections";

export const FieldErrors = createContext<ReadonlyMap<string, string>>(new Map());

type Spec<K extends FieldSpec["kind"]> = Extract<FieldSpec, { kind: K }>;

interface Ids {
  id: string;
  described: string;
}

function useIds(f: FieldSpec, help: boolean): Ids {
  const id = useId();
  const described = [f.unit ? id + "-unit" : "", help ? id + "-help" : "", id + "-err"].filter(Boolean).join(" ");
  return { id, described };
}

function useSpec<T>(value: T): { readonly current: T } {
  const ref = useRef(value);
  useLayoutEffect(() => {
    ref.current = value;
  });
  return ref;
}

interface ShellProps {
  m: ConfModel;
  f: FieldSpec;
  ids: Ids;
  help?: string | undefined;
  group?: boolean;
  onReset?: () => void;
  children: ReactNode;
}

function Shell({ m, f, ids, help, group, onReset, children }: ShellProps) {
  const err = useContext(FieldErrors).get(f.uid);
  const set = getAt(m.draft ?? undefined, f.path) !== undefined || m.bad.has(f.key);
  return (
    <div className="conf-field" data-kind={f.kind}>
      <div className="conf-label">
        {group ? (
          <span className="conf-name" id={ids.id + "-name"} title={f.key}>
            {f.label}
          </span>
        ) : (
          <label htmlFor={ids.id} title={f.key}>{f.label}</label>
        )}
        {f.restart ? <span className="conf-restart">Needs restart</span> : null}
        {f.reset === false ? null : (
          <>
            {f.presetText && !set && <span className="conf-default">{f.presetText}</span>}
            <button className="linkish" type="button" hidden={!set} aria-label={f.resetLabel ?? `Reset ${f.label} to default`} onClick={onReset}>
              {f.resetText ?? "Reset"}
            </button>
          </>
        )}
      </div>
      <div className="conf-input">
        {children}
        {f.unit ? (
          <span className="conf-unit" id={ids.id + "-unit"}>
            {f.unit}
          </span>
        ) : null}
      </div>
      {help !== undefined ? (
        <p className="meta" id={ids.id + "-help"}>
          {help}
          {f.related && <> <SettingLink {...f.related} /></>}
        </p>
      ) : null}
      {f.more && (
        <details className="conf-details">
          <summary data-help-for={f.key}>{f.more.label}</summary>
          <p className="meta">{f.more.text}</p>
        </details>
      )}
      <p className="conf-err" id={ids.id + "-err"} hidden={!err}>
        {err}
      </p>
    </div>
  );
}

function invalid(err: string | undefined): "true" | undefined {
  return err ? "true" : undefined;
}

function NumberField({ m, f }: { m: ConfModel; f: Spec<"number"> }) {
  const help = f.help === undefined ? undefined : f.inherit ? `${f.help} ${f.inherit.note}` : f.help;
  const ids = useIds(f, help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLInputElement>(null);
  const spec = useSpec(f);
  const st = useRef({ refused: null as string | null, wasBad: false, inserting: null as string | null });
  const sync = useRef(() => {
    const ctl = ref.current;
    if (!ctl) return;
    const o = spec.current;
    st.current.refused = null;
    st.current.wasBad = m.bad.has(o.key);
    const v = m.shown(o.path, o.preset);
    ctl.value = !st.current.wasBad && typeof v === "number" ? String(v) : "";
  });

  useLayoutEffect(() => {
    const ctl = ref.current;
    if (!ctl) return;
    sync.current();
    const s = st.current;
    const path = () => spec.current.path;
    const refuse = () => {
      s.refused = ctl.value;
      m.markBad(path(), NOT_NUMBER);
    };
    const checkDropped = () => {
      if (s.inserting === null) return;
      s.inserting = null;
      if (ctl.isConnected) refuse();
    };
    const before = (e: InputEvent) => {
      checkDropped();
      if (e.isComposing || !e.data) return;
      const part = confNumberPart(e.data);
      if (part === null) {
        e.preventDefault();
        refuse();
        return;
      }
      if (!part) return;
      s.inserting = part;
      setTimeout(checkDropped, 0);
    };
    const input = (e: Event) => {
      const data = (e as InputEvent).data ?? null;
      const how = (e as InputEvent).inputType || "";
      const part = s.inserting;
      s.inserting = null;
      if (part) {
        const must = part.replace(/^\+/, "").replace(/\.$/, "");
        const garbled = part.length > 1 && /[.eE-]/.test(must) && !ctl.value.includes(must);
        if (garbled && !ctl.validity?.badInput) return refuse();
      }
      if (s.refused !== null) {
        const retyped = ctl.value === "" || how.startsWith("delete") || (!!s.refused && ctl.value === data);
        if (!retyped) return m.markBad(path(), NOT_NUMBER);
        s.refused = null;
      }
      const unread = ctl.value === "" && (how.startsWith("insert") || (s.wasBad && how === "historyUndo"));
      if (unread || ctl.validity?.badInput) return m.markBad(path(), "Enter a number.");
      if (ctl.value === "") return m.unset(path());
      const n = Number(ctl.value);
      if (inexact(n)) return m.markBad(path(), TOO_LARGE);
      m.commit(path(), n, spec.current.preset);
    };
    const change = () => {
      if (ctl.value === "" && !m.bad.has(spec.current.key)) sync.current();
    };
    ctl.addEventListener("blur", checkDropped);
    ctl.addEventListener("beforeinput", before);
    ctl.addEventListener("input", input);
    ctl.addEventListener("change", change);
    return () => {
      ctl.removeEventListener("blur", checkDropped);
      ctl.removeEventListener("beforeinput", before);
      ctl.removeEventListener("input", input);
      ctl.removeEventListener("change", change);
    };
  }, [m, spec]);

  const reset = () => {
    m.unset(f.path);
    sync.current();
    ref.current?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={help} onReset={reset}>
      <input
        ref={ref}
        type="number"
        id={ids.id}
        min={f.min}
        max={f.max}
        step={f.step ?? 1}
        placeholder={f.inherit ? f.inherit.placeholder : f.placeholder}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        autoComplete="off"
        data-conf={f.key}
        data-uid={f.uid}
      />
    </Shell>
  );
}

function TextField({ m, f }: { m: ConfModel; f: Spec<"text"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLInputElement>(null);
  const sync = () => {
    const v = m.shown(f.path);
    if (ref.current) ref.current.value = typeof v === "string" ? v : "";
  };
  const first = useRef(sync);
  useLayoutEffect(() => first.current(), []);
  const reset = () => {
    m.unset(f.path);
    sync();
    ref.current?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={f.help} onReset={reset}>
      <input
        ref={ref}
        type="text"
        id={ids.id}
        placeholder={f.placeholder}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        autoComplete="off"
        spellCheck={false}
        data-conf={f.key}
        data-uid={f.uid}
        onInput={(e) => {
          const v = e.currentTarget.value;
          if (v === "") m.unset(f.path);
          else m.commit(f.path, v);
        }}
      />
    </Shell>
  );
}

const encode = (v: Json | undefined): string => (v === null ? OPT_NULL : v === undefined ? "" : String(v));

function SelectField({ m, f }: { m: ConfModel; f: Spec<"select"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLSelectElement>(null);
  const [current] = useState(() => copyJson(m.shown(f.path, f.preset)));
  const now = m.shown(f.path, f.preset);
  const inBuilt = getAt(m.data?.defaults, f.path);
  const preset = inBuilt === undefined ? f.preset : inBuilt;
  const items: Option[] = f.options.map(([value, label]) => ({ value: encode(value), label: label + (value === preset ? " (default)" : "") }));
  for (const v of [current, now]) {
    const cur = encode(v);
    if (!items.some((it) => it.value === cur)) items.unshift({ value: cur, label: cur + " (current value)" });
  }
  if (f.segmented && items.length === f.options.length && f.options.every(([value]) => value !== null)) {
    const defaults = f.options.find(([v]) => v === preset);
    const reset = () => {
      m.focusKey(m.tab, f.key);
      m.unset(f.path);
    };
    return (
      <Shell m={m} f={{ ...f, presetText: defaults ? "Default" : undefined, resetLabel: defaults ? `Reset ${f.label} to ${defaults[1]}` : undefined }} ids={ids} help={f.help} group onReset={reset}>
        <div className="conf-choices" data-conf={f.key} data-uid={f.uid}>
          <Segmented
            legend={f.label}
            describedBy={ids.described}
            invalid={err ? true : undefined}
            value={encode(now)}
            options={f.options.map(([value, label]) => ({ value: encode(value), label }))}
            onChange={(choice) => m.commit(f.path, choice, f.preset)}
          />
        </div>
      </Shell>
    );
  }
  const reset = () => {
    m.unset(f.path);
    ref.current?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={f.help} onReset={reset}>
      <select
        ref={ref}
        id={ids.id}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        data-conf={f.key}
        data-uid={f.uid}
        value={encode(now)}
        onChange={(e) => {
          const picked = f.options.find(([value]) => encode(value) === e.target.value);
          const value = picked ? picked[0] : current;
          if (value === undefined) m.unset(f.path);
          else m.commit(f.path, value, f.preset);
        }}
      >
        {items.map((it) => (
          <option key={it.value} value={it.value}>
            {it.label}
          </option>
        ))}
      </select>
    </Shell>
  );
}

function ToggleField({ m, f }: { m: ConfModel; f: Spec<"toggle"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLInputElement>(null);
  const reset = () => {
    m.unset(f.path);
    ref.current?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={f.help} onReset={reset}>
      <input
        ref={ref}
        type="checkbox"
        role="switch"
        className="conf-switch"
        id={ids.id}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        data-conf={f.key}
        data-uid={f.uid}
        checked={m.shown(f.path, f.preset) === true}
        onChange={(e) => {
          if (f.change) f.change(e.target.checked);
          else m.commit(f.path, e.target.checked, f.preset);
        }}
      />
    </Shell>
  );
}

interface Row {
  text: string;
  value: Json;
  typed?: boolean;
}

function LinesField({ m, f }: { m: ConfModel; f: Spec<"lines"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLTextAreaElement>(null);
  const spec = useSpec(f);
  const entries = useRef((): Json[] => {
    const v = m.shown(spec.current.path, spec.current.preset);
    return Array.isArray(v) ? v : [];
  });
  const rowsOf = (list: Json[]): Row[] => (list.length ? list.map((v) => ({ text: confEntryText(v), value: v })) : [{ text: "", value: "", typed: true }]);
  const st = useRef<{ rows: Row[]; prev: string; sel: [number, number] | null }>({ rows: [], prev: "", sel: null });
  const sync = useRef(() => {
    const ctl = ref.current;
    if (!ctl) return;
    st.current.rows = rowsOf(copyJson(entries.current()));
    ctl.value = st.current.prev = st.current.rows.map((r) => r.text).join("\n");
  });

  useLayoutEffect(() => {
    const ctl = ref.current;
    if (!ctl) return;
    const given = copyJson(entries.current());
    const before = given.map(confEntryText).join("\n");
    const s = st.current;
    sync.current();
    const breaks = (t: string) => t.split("\n").length - 1;
    const ends = (t: string, i: number) => i === t.length || t[i] === "\n";
    const starts = (t: string, i: number) => i === 0 || t[i - 1] === "\n";
    const onBefore = () => {
      s.sel = typeof ctl.selectionStart === "number" ? [ctl.selectionStart, ctl.selectionEnd] : null;
    };
    const onInput = (e: Event) => {
      const old = s.prev;
      const now = ctl.value;
      const how = String((e as InputEvent).inputType || "");
      const [from, to] = s.sel && !how.startsWith("history") ? s.sel : [Infinity, -Infinity];
      s.sel = null;
      s.prev = now;
      const split = now.split("\n");
      if (now === before) s.rows = rowsOf(copyJson(given));
      else {
        const most = Math.min(old.length, now.length);
        let p = 0;
        while (p < most && p < from && old[p] === now[p]) p++;
        let q = 0;
        while (q < most - p && q < old.length - to && old[old.length - 1 - q] === now[now.length - 1 - q]) q++;
        const head = breaks(old.slice(0, p)) + (ends(old, p) && ends(now, p) ? 1 : 0);
        const os = old.length - q;
        const ns = now.length - q;
        const tail = Math.min(s.rows.length - head, split.length - head, breaks(old.slice(os)) + (starts(old, os) && starts(now, ns) ? 1 : 0));
        const typed = split.slice(head, split.length - tail).map((text) => ({ text, value: text.trim(), typed: true }));
        s.rows = [...s.rows.slice(0, head), ...typed, ...s.rows.slice(s.rows.length - tail)];
      }
      const list = copyJson(s.rows.filter((r) => !r.typed || r.value !== "").map((r) => r.value));
      const o = spec.current;
      if (o.emptyUnset && !list.length) m.unset(o.path);
      else m.commit(o.path, list, o.preset);
    };
    const onChange = () => sync.current();
    ctl.addEventListener("beforeinput", onBefore);
    ctl.addEventListener("input", onInput);
    ctl.addEventListener("change", onChange);
    return () => {
      ctl.removeEventListener("beforeinput", onBefore);
      ctl.removeEventListener("input", onInput);
      ctl.removeEventListener("change", onChange);
    };
  }, [m, spec]);

  const reset = () => {
    m.unset(f.path);
    sync.current();
    ref.current?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={f.help} onReset={reset}>
      <textarea
        ref={ref}
        id={ids.id}
        rows={4}
        placeholder={f.placeholder}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        autoComplete="off"
        spellCheck={false}
        data-conf={f.key}
        data-uid={f.uid}
      />
    </Shell>
  );
}

function ChecksField({ m, f }: { m: ConfModel; f: Spec<"checks"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLDivElement>(null);
  const [order] = useState(() => {
    const now = m.shown(f.path);
    return Array.isArray(now) ? now : [];
  });
  const now = m.shown(f.path);
  const on = Array.isArray(now) ? now : [];
  const all = [...new Set<Json>([...f.options, ...order, ...on])];
  const reset = () => {
    m.unset(f.path);
    ref.current?.querySelector("input")?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={f.help} group onReset={reset}>
      <div
        ref={ref}
        className="conf-checks"
        id={ids.id}
        role="group"
        aria-labelledby={ids.id + "-name"}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        data-conf={f.key}
        data-uid={f.uid}
      >
        {all.map((kind, i) => {
          const label = confEntryText(kind);
          return (
            <label className="conf-check" key={label + i}>
              <input
                type="checkbox"
                value={label}
                checked={on.some((x) => sameJson(x, kind))}
                onChange={(e) => {
                  const picked = new Set(all.filter((k, j) => (j === i ? e.target.checked : on.some((x) => sameJson(x, k)))));
                  m.commit(f.path, [...new Set([...order, ...all])].filter((k) => picked.has(k)));
                }}
              />
              {label}
            </label>
          );
        })}
      </div>
    </Shell>
  );
}

function ChoiceField({ m, f }: { m: ConfModel; f: Spec<"choice"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState("");
  const [focusTyped, setFocusTyped] = useState(false);
  const typedRef = useRef<HTMLInputElement>(null);
  const spec = useSpec(f);
  const raw = getAt(m.draft ?? undefined, f.path);
  const cur = raw === undefined || raw === null ? "" : String(raw);
  const items: Option[] = [{ value: "", label: f.empty }, ...f.list];
  if (cur && !f.list.some((it) => it.value === cur)) {
    items.push({ value: cur, label: (f.show ? f.show(cur) : cur) + (f.list.length ? " (not in T3's list)" : "") });
  }
  items.push({ value: OPT_TYPED, label: "Type another value..." });
  const take = (value: string) => {
    if (value) m.set(f.path, value);
    else m.unset(f.path);
  };

  useEffect(() => {
    if (!focusTyped) return;
    setFocusTyped(false);
    typedRef.current?.focus();
  }, [focusTyped]);

  useEffect(() => {
    const el = typedRef.current;
    if (!el) return;
    const settle = () => spec.current.after?.(el.value);
    el.addEventListener("change", settle);
    return () => el.removeEventListener("change", settle);
  }, [spec]);

  return (
    <Shell m={m} f={f} ids={ids} help={f.help}>
      <div className="conf-choice">
        <select
          id={ids.id}
          aria-describedby={ids.described}
          aria-invalid={invalid(err)}
          data-conf={f.key}
          data-uid={f.uid}
          value={open ? OPT_TYPED : cur}
          onChange={(e) => {
            const v = e.target.value;
            if (v !== OPT_TYPED) {
              setOpen(false);
              take(v);
              f.after?.(v);
              return;
            }
            setOpen(true);
            setTyped(cur);
            setFocusTyped(true);
          }}
        >
          {items.map((it) => (
            <option key={it.value} value={it.value}>
              {it.label}
            </option>
          ))}
        </select>
        <input
          ref={typedRef}
          type="text"
          aria-label={`${f.name}, typed value`}
          aria-describedby={ids.described}
          autoComplete="off"
          spellCheck={false}
          hidden={!open}
          value={typed}
          onChange={(e) => {
            setTyped(e.target.value);
            if (open) take(e.target.value);
          }}
        />
      </div>
    </Shell>
  );
}

function JsonField({ m, f }: { m: ConfModel; f: Spec<"json"> }) {
  const ids = useIds(f, f.help !== undefined);
  const err = useContext(FieldErrors).get(f.uid);
  const ref = useRef<HTMLTextAreaElement>(null);
  const sync = () => {
    const bad = m.bad.get(f.key);
    const v = getAt(m.draft ?? undefined, f.path);
    if (ref.current) ref.current.value = bad?.text !== undefined ? bad.text : pretty(v === undefined ? f.empty : v);
  };
  const first = useRef(sync);
  useLayoutEffect(() => first.current(), []);
  const onInput = (text: string) => {
    const path = f.path;
    if (path.length && !text.trim()) return m.unset(path);
    let v: Json;
    try {
      v = JSON.parse(text) as Json;
    } catch (e) {
      return m.markBad(path, "Not valid JSON: " + (e instanceof Error ? e.message : String(e)), text);
    }
    if (inexact(v)) return m.markBad(path, TOO_LARGE, text);
    if (!path.length) {
      if (!isObj(v)) return m.markBad(path, "The file must be a JSON object.", text);
      const list = confListText(v);
      if (list) return m.markBad(path, list, text);
      for (const name of [...m.unmixed.keys()]) {
        if (!sameJson(getAt(m.draft ?? undefined, ["pools", name]), getAt(v, ["pools", name]))) m.unmixed.delete(name);
      }
      return m.set(path, v);
    }
    if (getAt(m.base ?? undefined, path) === undefined && sameJson(v, f.empty)) m.unset(path);
    else m.set(path, v);
  };
  const reset = () => {
    m.unset(f.path);
    sync();
    ref.current?.focus();
  };
  return (
    <Shell m={m} f={f} ids={ids} help={f.help} onReset={reset}>
      <textarea
        ref={ref}
        className={"conf-json" + (f.path.length ? "" : " conf-whole")}
        id={ids.id}
        aria-describedby={ids.described}
        aria-invalid={invalid(err)}
        autoComplete="off"
        autoCapitalize="off"
        spellCheck={false}
        readOnly={f.readOnly}
        data-conf={f.key}
        data-uid={f.uid}
        onInput={(e) => onInput(e.currentTarget.value)}
      />
    </Shell>
  );
}

export function Field({ m, f }: { m: ConfModel; f: FieldSpec }) {
  switch (f.kind) {
    case "number":
      return <NumberField m={m} f={f} />;
    case "text":
      return <TextField m={m} f={f} />;
    case "select":
      return <SelectField m={m} f={f} />;
    case "toggle":
      return <ToggleField m={m} f={f} />;
    case "lines":
      return <LinesField m={m} f={f} />;
    case "checks":
      return <ChecksField m={m} f={f} />;
    case "choice":
      return <ChoiceField m={m} f={f} />;
    case "json":
      return <JsonField m={m} f={f} />;
  }
}

export function Slot({ uid }: { uid: string }) {
  const err = useContext(FieldErrors).get(uid);
  return (
    <p className="conf-err" tabIndex={-1} hidden={!err} data-uid={uid}>
      {err}
    </p>
  );
}

export function Effective({ label, effective }: { label: string; effective: () => Json | undefined }) {
  const [open, setOpen] = useState(false);
  return (
    <details className="conf-details" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{label}</summary>
      <pre tabIndex={0} aria-label={label}>
        {open ? pretty(effective()) : ""}
      </pre>
    </details>
  );
}
