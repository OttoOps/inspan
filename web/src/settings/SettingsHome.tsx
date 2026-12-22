import { Icon } from "../layout/icons";
import { formatModelChoice } from "../launch/refs";
import { Glyph } from "../panes/Mark";
import { useOptionalPrefs } from "../theme/PrefsContext";
import { SKIN_WORD } from "../theme/prefs";
import { CONF_GROUPS, errorWords, getAt, isObj, type Section } from "./conf";
import type { ConfModel } from "./model";
import { asModelsData, SLOTS } from "./models";
import { launchLead, pctWord, slotReadiness, type SlotReadiness } from "./readiness";
import { UsageGauge } from "./UsageGauge";
import { flowLimits } from "./sections";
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
  const { max, mode, invalid } = flowLimits(m);
  if (invalid) return "Check queue limits";
  if (max == null) return "Off";
  const action = mode === "auto" ? "Automatic" : mode === "off" ? "No launches" : mode === "ask" ? "Ask before launch" : "Check launch mode";
  return `${action} · ${max} ticket${max === 1 ? "" : "s"}`;
}

function gauges(r: SlotReadiness) {
  const all = r.isPool ? r.poolPips : [{ id: r.slot, name: "", usageLeft: r.usageLeft, reserve: r.reserve, kind: r.kind }];
  return all.flatMap((g) => (g.usageLeft === null ? [] : [{ ...g, usageLeft: g.usageLeft }]));
}

export function SettingsHome({ m, compact, counts, modified, onChoose, onJump }: Props) {
  const prefs = useOptionalPrefs()?.prefs;
  const mode = prefs ? { dark: "Dark", light: "Light", system: "System" }[prefs.theme] : "";
  const layout = prefs ? SKIN_WORD[prefs.skin] : "";
  const queue = queueLabel(m);
  const models = asModelsData(m.models);
  const slots = SLOTS.map((slot) => slotReadiness(models, slot));
  const lead = launchLead(slots, models);
  const launchHint = m.modelsError
    ? "Unavailable"
    : [lead.headline, lead.highlight, lead.tail].join("") || "Ticket, Worker and Ask defaults";

  if (compact) {
    const pools = getAt(m.draft ?? undefined, ["pools"]);
    const n = isObj(pools) ? Object.keys(pools).length : 0;
    const hints = {
      browser: prefs ? `${mode} · ${layout}` : "Mode, layout and density",
      themes: "Shared colors and imports",
      board: "Layout, links, undo and feed",
      access: "Pair a phone or allow access",
      launches: launchHint,
      workflow: "PR reviews, delivery, roles",
      flow: queue === "Off" ? "Off · Set launch rules and limits" : queue,
      pools: n ? `${n} configured · Reserves` : "Routing and reserves",
      links: "Reminders, replies and limits",
      decisions: "Suggestions and local models",
      typesafe: "API key and hosted questions",
      components: "Inspan, Sidepull and Drawbar",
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
        <div className="conf-home-personal">
          <div className="conf-home-head">
            <h4>This browser only</h4>
            <span className="conf-scope">Applies at once</span>
          </div>
          <div className="conf-list is-personal">{row("browser")}</div>
        </div>
        <div>
          <div className="conf-home-head">
            <h4>Shared board</h4>
            <span className="conf-scope">For everyone</span>
          </div>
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
  const shortcut = (item: Destination, value: string) => (
    <button type="button" className="conf-destination" key={item.label} onClick={() => onJump(item)}>
      <span>{item.label}</span>{" "}
      <span className="conf-destination-hint"><bdi>{value}</bdi></span>
      <Icon name="chevron" />
    </button>
  );

  return (
    <nav className="conf-home" data-settings-home="" aria-label="Settings shortcuts">
      <div className="conf-home-section">
        <div className="conf-home-head">
          <h4><Icon name="runs" />Shared launch defaults</h4>
          <span className="conf-home-lead" data-tone={m.modelsError ? "fail" : lead.tone}>
            {m.modelsError ? "Unavailable" : (
              <>
                {lead.headline}
                <strong>{lead.highlight}</strong>
                {lead.tail}
              </>
            )}
          </span>
        </div>
        <div className="conf-list conf-launch-list">
          {SLOTS.map((slot, i) => {
            const item = SHORTCUTS[slot];
            const r = slots[i]!;
            const meters = m.modelsError ? [] : gauges(r);
            const value = m.modelsError
              ? "Unavailable"
              : models?.[slot]?.error && r.kind === "broken"
                ? "Check model"
                : models
                  ? r.kind === "unset" ? r.detail : formatModelChoice(models[slot], models)
                  : "Loading…";
            return (
              <button type="button" className="conf-destination conf-launch-row" key={item.label} data-health={r.kind} onClick={() => onJump(item)}>
                <span className="conf-launch-name">{item.label}</span>{" "}
                <span className="conf-destination-hint conf-launch-model"><bdi>{value}</bdi></span>
                <span className="conf-launch-meter">
                  {meters.slice(0, 3).map((g) => (
                    <span key={g.id} data-kind={g.kind} title={g.name || undefined}>
                      <UsageGauge usageLeft={g.usageLeft} reserve={g.reserve} kind={g.kind} />
                      {g.name && <span className="sr">{`${g.name} `}</span>}
                      {pctWord(g.usageLeft)}
                      <span className="sr"> left </span>
                    </span>
                  ))}
                  {meters.length > 3 && <span>{`+${meters.length - 3} more`}</span>}
                </span>
                <span className="conf-launch-pill">
                  {!m.modelsError && (
                    <span className="md-pill" data-kind={r.kind}>
                      <Glyph state={r.mark} />
                      <span>{r.badge}</span>
                    </span>
                  )}
                </span>
                <Icon name="chevron" />
              </button>
            );
          })}
        </div>
      </div>

      {prefs && (
        <div className="conf-home-personal">
          <div className="conf-home-head">
            <h4><Icon name="themeSystem" />This browser only</h4>
            <span className="conf-scope">Applies at once</span>
          </div>
          <div className="conf-personal-strip">
            <button type="button" className="conf-personal-tile" onClick={() => onJump(SHORTCUTS.appearance)}>
              <span className="conf-personal-k">{SHORTCUTS.appearance.label}</span>{" "}
              <span className="conf-personal-v">{mode}</span>
              <Icon name="chevron" />
            </button>
            <button type="button" className="conf-personal-tile" onClick={() => onJump(SHORTCUTS.layout)}>
              <span className="conf-personal-k">{SHORTCUTS.layout.label}</span>{" "}
              <span className="conf-personal-v">{layout}</span>
              <Icon name="chevron" />
            </button>
            <button type="button" className="conf-personal-tile" onClick={() => onJump(SHORTCUTS.density)}>
              <span className="conf-personal-k">{SHORTCUTS.density.label}</span>{" "}
              <span className="conf-personal-v">{prefs.density === "compact" ? "On" : "Off"}</span>
              <Icon name="chevron" />
            </button>
          </div>
        </div>
      )}

      <div className="conf-home-section">
        <div className="conf-home-head">
          <h4><Icon name="settings" />Shared board</h4>
          <span className="conf-scope">For everyone</span>
        </div>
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
