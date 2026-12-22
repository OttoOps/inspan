import { Fragment, useRef, type KeyboardEvent } from "react";
import { Icon, type IconName } from "../layout/icons";
import { CONF_GROUPS, errorWords, SECTION_IDS, type Section } from "./conf";
import { PANEL_TITLES } from "./search";
import "./navigation.css";

export const ICONS: Record<Section, IconName> = {
  overview: "overview",
  launches: "runs",
  pools: "routing",
  decisions: "gate",
  typesafe: "key",
  board: "settings",
  browser: "themeSystem",
  themes: "palette",
  access: "shield",
  flow: "queue",
  workflow: "graph",
  links: "discuss",
  components: "update",
  runtime: "activity",
  upstreams: "plug",
  json: "braces",
};

interface Props {
  tab: Section;
  counts: ReadonlyMap<Section, number>;
  modified: ReadonlySet<Section>;
  onSelect: (sec: Section) => void;
}

export function SettingsSectionMenu({ tab, counts, modified, onSelect }: Props) {
  const flag = (sec: Section) => errorWords(counts.get(sec) ?? 0) || (modified.has(sec) ? "Unsaved" : "");
  return (
    <select id="settings-section" aria-label="Settings section" value={tab} onChange={(e) => onSelect(e.target.value as Section)}>
      {CONF_GROUPS.map((group) => {
        const choices = group.sections.map(([sec]) => {
          const state = sec === tab ? "" : flag(sec);
          return <option key={sec} value={sec}>{PANEL_TITLES[sec]}{state && ` (${state})`}</option>;
        });
        return group.label ? <optgroup key={group.label} label={group.label}>{choices}</optgroup> : choices;
      })}
    </select>
  );
}

export function SettingsNav({ tab, counts, modified, onSelect }: Props) {
  const list = useRef<HTMLDivElement>(null);
  function onKey(e: KeyboardEvent<HTMLDivElement>) {
    const i = SECTION_IDS.indexOf(tab);
    const n = SECTION_IDS.length;
    const target = { ArrowDown: (i + 1) % n, ArrowUp: (i + n - 1) % n, Home: 0, End: n - 1 };
    const next = SECTION_IDS[target[e.key as keyof typeof target]];
    if (!next) return;
    e.preventDefault();
    onSelect(next);
    list.current?.querySelector<HTMLElement>(`#conf-tab-${next}`)?.focus();
  }

  return (
    <div className="conf-nav">
      <div ref={list} className="conf-tabs" id="settings-tabs" role="tablist" aria-label="Settings sections" aria-orientation="vertical" onKeyDown={onKey}>
        {CONF_GROUPS.map((group) => (
          <Fragment key={group.label}>
            {group.label && <div className="conf-category" aria-hidden="true">{group.label}</div>}
            {group.sections.map(([sec, label]) => (
              <button
                key={sec}
                className="conf-tab"
                type="button"
                role="tab"
                id={`conf-tab-${sec}`}
                aria-controls={`conf-panel-${sec}`}
                aria-selected={sec === tab}
                aria-description={modified.has(sec) ? "Unsaved changes" : undefined}
                tabIndex={sec === tab ? 0 : -1}
                onClick={() => onSelect(sec)}
              >
                <Icon name={ICONS[sec]} />
                <span>{label}</span>
                {counts.has(sec) ? (
                  <span className="conf-flag">{errorWords(counts.get(sec) ?? 0)}</span>
                ) : modified.has(sec) ? (
                  <span className="conf-dot" title="Unsaved changes" aria-hidden="true" />
                ) : null}
              </button>
            ))}
          </Fragment>
        ))}
      </div>
    </div>
  );
}
