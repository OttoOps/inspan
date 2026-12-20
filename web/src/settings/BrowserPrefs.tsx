import { serverSkin, SKIN_WORD, type Skin } from "../theme/prefs";
import { SettingLink } from "./SectionLinks";
import { useOptionalPrefs } from "../theme/PrefsContext";
import { MODE_OPTIONS, Segmented } from "../theme/Segmented";

const BOARD_DEFAULT = "";

function layoutHelp(layout: Skin | null, board: Skin): string {
  if (!layout) return `Follows the board default (${SKIN_WORD[board]} at page load).`;
  return `This browser keeps ${SKIN_WORD[layout]} even if the board default changes.`;
}

export function BrowserPrefs({ onThemes }: { onThemes?: () => void }) {
  const control = useOptionalPrefs();
  if (!control) return null;
  const { prefs, setPrefs } = control;
  const board = serverSkin();
  return (
    <div className="conf-body" id="settings-browser">
      <p className="meta">Changes apply immediately in this browser only.</p>
      <div className="conf-rows">
        <div className="conf-field" id="pref-appearance">
          <div className="conf-label">
            <span className="conf-name">Appearance</span>
          </div>
          <div className="conf-input conf-choices">
            <Segmented id="pref-mode" legend="Mode" describedBy="pref-appearance-help" options={MODE_OPTIONS} value={prefs.theme} onChange={(theme) => setPrefs({ theme })} />
          </div>
          <p className="meta" id="pref-appearance-help">
            Press <kbd>t</kbd> on the board to switch modes.
          </p>
        </div>
        <div className="conf-field" data-kind="toggle">
          <div className="conf-label">
            <label htmlFor="pref-density">Compact rows</label>
          </div>
          <div className="conf-input">
            <input
              type="checkbox"
              role="switch"
              className="conf-switch"
              id="pref-density"
              aria-describedby="pref-density-help"
              checked={prefs.density === "compact"}
              onChange={(e) => setPrefs({ density: e.target.checked ? "compact" : "comfortable" })}
            />
          </div>
          <p className="meta" id="pref-density-help">
            Tighter rows fit more on screen.
          </p>
        </div>
        <div className="conf-field">
          <div className="conf-label">
            <label htmlFor="pref-layout">Layout</label>
          </div>
          <div className="conf-input">
            <select
              id="pref-layout"
              aria-describedby="pref-layout-help"
              value={prefs.layout ?? BOARD_DEFAULT}
              onChange={(e) => {
                const v = e.target.value;
                setPrefs({ layout: v === "dispatch" || v === "workspace" ? v : null });
              }}
            >
              <option value={BOARD_DEFAULT}>{`Board default (${SKIN_WORD[board]})`}</option>
              <option value="dispatch">Dispatch</option>
              <option value="workspace">Workspace</option>
            </select>
          </div>
          <p className="meta" id="pref-layout-help">
            {layoutHelp(prefs.layout, board)} For a compact overview, open Dispatch and select Glance.{" "}
            <SettingLink label="Change the board default" to={{ sec: "board", label: "Default layout", field: "board.layout" }} />
          </p>
        </div>
        {onThemes && (
          <div className="conf-field">
            <div className="conf-label"><span className="conf-name">Shared themes</span></div>
            <div className="conf-input">
              <button type="button" className="pbtn" id="pref-themes" aria-describedby="pref-themes-help" onClick={onThemes}>
                Choose themes…
              </button>
            </div>
            <p className="meta" id="pref-themes-help">Choose light and dark themes for everyone.</p>
          </div>
        )}
      </div>
    </div>
  );
}
