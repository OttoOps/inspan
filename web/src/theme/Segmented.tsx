import { useId } from "react";
import { Icon, type IconName } from "../layout/icons";
import type { ThemePref } from "./prefs";
import "./segmented.css";

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: IconName;
}

export interface SegmentedProps<T extends string> {
  legend: string;
  describedBy?: string;
  invalid?: boolean;
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  className?: string;
  id?: string;
}

export function Segmented<T extends string>({ legend, options, value, onChange, className, id, describedBy, invalid }: SegmentedProps<T>) {
  const name = useId();
  return (
    <fieldset aria-describedby={describedBy} aria-invalid={invalid} className={`seg${className ? ` ${className}` : ""}`}>
      <legend className="seg-legend">{legend}</legend>
      <span className="seg-row">
        {options.map((o) => (
          <label key={o.value} className="seg-opt">
            <input className="seg-input" type="radio" id={id ? `${id}-${o.value}` : undefined} name={name} value={o.value} checked={o.value === value} onChange={() => onChange(o.value)} />
            {o.icon ? <Icon name={o.icon} small /> : null}
            <span>{o.label}</span>
          </label>
        ))}
      </span>
    </fieldset>
  );
}

export const MODE_OPTIONS: readonly SegmentOption<ThemePref>[] = [
  { value: "system", label: "System", icon: "themeSystem" },
  { value: "light", label: "Light", icon: "themeLight" },
  { value: "dark", label: "Dark", icon: "themeDark" },
];
