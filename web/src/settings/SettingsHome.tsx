import { Icon } from "../layout/icons";
import { formatModelChoice } from "../launch/refs";
import { useOptionalPrefs } from "../theme/PrefsContext";
import { SKIN_WORD } from "../theme/prefs";
import { CONF_GROUPS, errorWords, getAt, isObj, type Section } from "./conf";
import type { ConfModel } from "./model";
import { SLOTS } from "./models";
import { PANEL_TITLES, SHORTCUTS, type Destination } from "./search";
import { ICONS } from "./SettingsNav";
import "./home.css";

interface Props {
  m: ConfModel;
  compact: boolean;
  counts: ReadonlyMap<Section, number>;
  modified: ReadonlySet<Section>;
  onChoose: (sec: Section) => void;
  onJump: (item: Destination) => void;
}

function queueLabel(m: ConfModel) {
  if (!m.draft) return "Launch rules and limits";
  const max = getAt(m.draft, ["flow", "maxTickets"]);
  if (m.flowLimitProblems().length || m.bad.has("flow.maxTickets") || m.bad.has("maxActiveWork") || m.bad.has("maxTicketsTotal")) {
    return "Check queue limits";
  }
  if (max == null) return "Off";
  if (typeof max !== "number" || !Number.isInteger(max) || max < 1) return "Check queue limits";
  const mode = m.shown(["flow", "launch"], "ask");
  const action = mode === "auto" ? "Automatic" : mode === "off" ? "No launches" : mode === "ask" ? "Ask before launch" : "Check launch mode";
  return `${action} · ${max} ticket${max === 1 ? "" : "s"}`;
}

export function SettingsHome({ m, compact, counts, modified, onChoose, onJump }: Props) {
  const prefs = useOptionalPrefs()?.prefs;
  const mode = prefs ? { dark: "Dark", light: "Light", system: "System" }[prefs.theme] : "";
  const layout = prefs ? SKIN_WORD[prefs.skin] : "";
  const queue = queueLabel(m);
  if (compact) {
    const pools = getAt(m.draft ?? undefined, ["pools"]);
    const n = isObj(pools) ? Object.keys(pools).length : 0;
    const hints = {
      browser: prefs ? `${mode} · ${layout}` : "Mode, layout and density",
      themes: "Shared colors and imports",
      board: "Layout, links, undo and feed",
      access: "Pair a phone or allow access",
      launches: "Ticket, Worker and Ask defaults",
      workflow: "PR reviews, delivery, roles",
      flow: queue === "Off" ? "Off · Set launch rules and limits" : queue,
      pools: n ? `${n} configured · Reserves` : "Routing and reserves",
      links: "Reminders, replies and limits",
      decisions: "Suggestions and local models",
      typesafe: "API key and hosted questions",
      runtime: "Timeouts, run limits and updates",
      upstreams: "MCP servers and blocked tools",
      json: "Full configuration and defaults",
    };
    const row = (sec: keyof typeof hints) => {
      const flag = errorWords(counts.get(sec) ?? 0) || (modified.has(sec) ? "Unsaved" : "");
      return (
        <button type="button" className="conf-destination" key={sec} data-settings-destination={sec} onClick={() => onChoose(sec)}>
          <span className="conf-symbol"><Icon name={ICONS[sec]} /></span>
          <span>
            <span className="conf-destination-name">{sec === "browser" ? "Appearance & layout" : PANEL_TITLES[sec]}</span>{" "}
            <span className="conf-destination-hint">{hints[sec]}</span>
          </span>
          {flag && <span className={counts.has(sec) ? "conf-flag" : "conf-pending"}>{flag}</span>}
          <Icon name="chevron" />
        </button>
      );
    };
    const [, board, automation, advanced] = CONF_GROUPS;
    const more = advanced.sections;
    const issues = more.reduce((total, [s]) => total + (counts.get(s) ?? 0), 0);
    const pending = more.some(([s]) => modified.has(s));
    return (
      <nav className="conf-home" data-settings-home="" aria-label="All settings">
        <div>
          <h4>This browser only</h4>
          <div className="conf-list">{row("browser")}</div>
        </div>
        <div>
          <h4>Shared board</h4>
          <div className="conf-list">{board.sections.map(([sec]) => sec === "browser" ? null : row(sec))}</div>
        </div>
        <div>
          <h4>{automation.label}</h4>
          <div className="conf-list">{automation.sections.map(([sec]) => row(sec))}</div>
        </div>
        <details className="conf-more">
          <summary>
            <Icon name="chevron" />
            <span>{advanced.label}
              {issues ? <span className="conf-flag">{errorWords(issues)}</span> : pending && <span className="conf-pending">Unsaved</span>}
            </span>
            <span className="conf-destination-hint">Providers, API key, runtime, tools and JSON</span>
          </summary>
          <div className="conf-list">{more.map(([sec]) => row(sec))}</div>
        </details>
      </nav>
    );
  }
  const delay = m.shown(["board", "undoSecs"]);
  const models = m.models;
  const shortcut = (item: Destination, value: string) => (
    <button type="button" className="conf-destination" key={item.label} onClick={() => onJump(item)}>
      <span>{item.label}</span>{" "}
      <span className="conf-destination-hint"><bdi>{value}</bdi></span>
      <Icon name="chevron" />
    </button>
  );
  return (
    <nav className="conf-home" data-settings-home="" aria-label="Settings shortcuts">
      {prefs && (
        <div>
          <h4><Icon name="themeSystem" />This browser only</h4>
          <div className="conf-list">
            {shortcut(SHORTCUTS.appearance, mode)}
            {shortcut(SHORTCUTS.layout, layout)}
            {shortcut(SHORTCUTS.density, prefs.density === "compact" ? "On" : "Off")}
          </div>
        </div>
      )}
      <div>
        <h4><Icon name="runs" />Shared launch defaults</h4>
        <div className="conf-list">
          {SLOTS.map((slot) => shortcut(SHORTCUTS[slot], m.modelsError ? "Unavailable" : models?.[slot]?.error ? "Check model" :
            models ? formatModelChoice(models[slot], models) : "Loading…"))}
        </div>
      </div>
      <div>
        <h4><Icon name="settings" />Shared board</h4>
        <div className="conf-list">
          {shortcut({ sec: "themes", label: "Themes" }, "Colors for everyone")}
          {shortcut({ sec: "board", label: "Undo window", ...(m.draft && { field: "board.undoSecs" }) }, typeof delay === "number" ? `${delay} second${delay === 1 ? "" : "s"}` : "Reply and dismissal delay")}
          {shortcut({ sec: "flow", label: "Flow queue" }, queue)}
          {shortcut({ sec: "workflow", label: "Worker workflow" }, "PR reviews and delivery")}
        </div>
      </div>
    </nav>
  );
}
