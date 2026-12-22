import { SettingLink } from "./SectionLinks";
import { SHORTCUTS } from "./search";
import { useId, type RefObject } from "react";
import {
  effortChoice,
  modelChoice,
  modelOf,
  poolChoice,
  poolInfo,
  providerChoice,
  settle,
  type Choice,
  type Line,
  type ModelsData,
  type PickerForm,
  type PickerMode,
} from "./models";

export function LineText({ line }: { line: Pick<Line, "text" | "warn"> }) {
  if (!line.warn) return <>{line.text}</>;
  return (
    <>
      {line.text}
      <span className="md-sep"> · </span>
      <span className="rwarn" data-part="reserve">
        <span className="rdot" data-status="reserve" aria-hidden="true" />
        {line.warn}
      </span>
    </>
  );
}

interface Props {
  data: ModelsData | null;
  group: string;
  form: PickerForm;
  edit: (next: (form: PickerForm) => PickerForm) => void;
  modeBtns?: RefObject<Record<PickerMode, HTMLButtonElement | null>>;
}

export function PickerFields({ data, group, form, edit, modeBtns }: Props) {
  const ids = useId();
  const id = (part: string) => `${ids}-${part}`;
  const providers = providerChoice(data);
  const models = modelChoice(data, form.provider);
  const efforts = effortChoice(modelOf(data, form.provider, form.model));
  const pools = poolChoice(data);
  const modeBtn = (mode: PickerMode, label: string) => (
    <button
      ref={(el) => {
        if (modeBtns) modeBtns.current[mode] = el;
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
    <>
      <div className="md-modes" role="group" aria-label={group}>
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
        <p className="meta">
          {data ? poolInfo(data, form.pool) : ""}{" "}
          {data && (pools.disabled
            ? <SettingLink label="Create a pool" to={SHORTCUTS.pool} />
            : <SettingLink label="Manage pools" to={{ sec: "pools", label: "Model pools" }} />)}
        </p>
      </div>
    </>
  );
}

function Field({ id, label, choice, value, onChange }: { id: string; label: string; choice: Choice; value: string; onChange: (v: string) => void }) {
  return (
    <div className="md-field">
      <label htmlFor={id}>{label}</label>
      <select id={id} value={value} disabled={choice.disabled} onChange={(e) => onChange(e.target.value)}>
        {!value && !choice.options.some((o) => !o.value) && (
          <option disabled value="">
            Choose a {label.toLowerCase()}
          </option>
        )}
        {value && !choice.options.some((o) => o.value === value) && (
          <option disabled value={value}>
            {value} (unavailable)
          </option>
        )}
        {choice.options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}
