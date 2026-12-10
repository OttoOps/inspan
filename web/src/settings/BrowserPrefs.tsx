import { serverSkin, SKIN_WORD, type Skin } from "../theme/prefs";
import { useOptionalPrefs } from "../theme/PrefsContext";
import { MODE_OPTIONS, Segmented } from "../theme/Segmented";

const BOARD_DEFAULT = "";

function layoutHelp(layout: Skin | null, board: Skin): string {
  if (!layout) return `Follows the board's default layout, ${SKIN_WORD[board]} when this page loaded.`;
  return `This browser keeps ${SKIN_WORD[layout]} whatever the board's default says. Pick Board default to follow it again.`;
}

export function BrowserPrefs({ onThemes }: { onThemes?: () => void }) {
  const control = useOptionalPrefs();
  if (!control) return null;
  const { prefs, setPrefs } = control;
  const board = serverSkin();
  return (
    <div className="conf-body" id="settings-browser">
      <p className="meta">These apply right away, in this browser only. Save settings does not change them.</p>
      <div className="conf-grid">
        <div className="conf-field" id="pref-appearance">
          <div className="conf-label">
            <span className="conf-name">Appearance</span>
          </div>
          <div className="conf-input pref-appearance">
            <Segmented id="pref-mode" legend="Mode" options={MODE_OPTIONS} value={prefs.theme} onChange={(theme) => setPrefs({ theme })} />
            {onThemes ? (
              <button type="button" className="pbtn" id="pref-themes" aria-describedby="pref-appearance-help" onClick={onThemes}>
                Choose themes…
              </button>
            ) : null}
          </div>
          <p className="meta" id="pref-appearance-help">
            {onThemes
              ? "The mode applies to this browser only, and the t key cycles it. Themes are saved on the board for every browser: one for both modes, or one each for light and dark."
              : "The mode applies to this browser only, and the t key cycles it."}
          </p>
        </div>
        <div className="conf-field">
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
            {layoutHelp(prefs.layout, board)}
          </p>
        </div>
      </div>
    </div>
  );
}
