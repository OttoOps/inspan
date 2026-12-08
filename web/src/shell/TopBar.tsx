import type { ReactNode } from "react";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { Icon, type IconName } from "../layout/icons";
import type { PrefStorage, Prefs, Skin, ThemePref } from "../theme/prefs";
import { BrandMark } from "./Brand";
import { NotifyButton } from "./Notify";
import { DriftButton, UpdateButton } from "./ServicePops";

export const NEXT_THEME: Record<ThemePref, ThemePref> = { dark: "light", light: "system", system: "dark" };
export const THEME_WORD: Record<ThemePref, string> = { dark: "Dark", light: "Light", system: "System" };
const THEME_ICON: Record<ThemePref, IconName> = { dark: "themeDark", light: "themeLight", system: "themeSystem" };
const NEXT_SKIN: Record<Skin, Skin> = { dispatch: "workspace", workspace: "dispatch" };
export const SKIN_WORD: Record<Skin, string> = { dispatch: "Dispatch", workspace: "Workspace" };
const SKIN_ICON: Record<Skin, IconName> = { dispatch: "layoutDispatch", workspace: "layoutWorkspace" };

export interface TopBarProps {
  prefs: Prefs;
  setPrefs: (patch: Partial<Prefs>) => void;
  canEdit: boolean;
  editing: boolean;
  onEditingChange: (editing: boolean) => void;
  storage: PrefStorage | null;
  onShortcuts: () => void;
  onSettings?: (from: HTMLElement) => void;
  settingsOpen?: boolean;
  children?: ReactNode;
}

export function TopBar({ prefs, setPrefs, canEdit, editing, onEditingChange, storage, onShortcuts, onSettings, settingsOpen = false, children }: TopBarProps) {
  const compact = prefs.density === "compact";
  const theme = THEME_WORD[prefs.theme];
  const skin = SKIN_WORD[prefs.skin];
  const composer = useOptionalComposer();
  const askOpen = !!composer?.open && composer.mode === "ask";
  const launchOpen = !!composer?.open && composer.mode === "launch";
  return (
    <header className="top">
      <span className="brand">
        <BrandMark />
        <h1>Inspan</h1>
      </span>
      {children}
      <div className="tools">
        {composer ? (
          <>
            <button
              className="hbtn ask-btn"
              type="button"
              data-composer="ask"
              aria-controls="composer"
              aria-expanded={askOpen}
              aria-keyshortcuts="a"
              aria-label={composer.unread ? "Ask, an answer is ready" : undefined}
              data-unread={composer.unread ? "" : undefined}
              title="Ask your agent (a)"
              onClick={(e) => composer.toggle("ask", e.currentTarget)}
            >
              <Icon name="ask" />
              <span className="hl">Ask</span>
            </button>
            <button
              className="hbtn is-go"
              type="button"
              data-composer="launch"
              aria-controls="composer"
              aria-expanded={launchOpen}
              aria-keyshortcuts="l"
              title="Launch tickets (l)"
              onClick={(e) => composer.toggle("launch", e.currentTarget)}
            >
              <Icon name="launch" />
              <span>Launch</span>
            </button>
          </>
        ) : null}
        {canEdit ? (
          <button className="hbtn" type="button" aria-pressed={editing} onClick={() => onEditingChange(!editing)}>
            <Icon name="editLayout" />
            <span className="hl">Edit layout</span>
          </button>
        ) : null}
        <UpdateButton storage={storage} />
        <DriftButton />
        <NotifyButton />
        <button
          className="hbtn ib density-btn"
          type="button"
          aria-pressed={compact}
          aria-label="Compact rows"
          aria-keyshortcuts="d"
          title="Compact rows (d)"
          onClick={() => setPrefs({ density: compact ? "comfortable" : "compact" })}
        >
          <Icon name="density" />
        </button>
        <button
          className="hbtn ib labels-btn"
          type="button"
          aria-pressed={prefs.labels}
          aria-label="Show text labels"
          title="Show text labels"
          onClick={() => setPrefs({ labels: !prefs.labels })}
        >
          <Icon name="labels" />
        </button>
        <button
          className="hbtn ib"
          type="button"
          aria-label={`Theme: ${theme}. Switch to ${THEME_WORD[NEXT_THEME[prefs.theme]]}`}
          aria-keyshortcuts="t"
          title={`Theme: ${theme} (t)`}
          onClick={() => setPrefs({ theme: NEXT_THEME[prefs.theme] })}
        >
          <Icon name={THEME_ICON[prefs.theme]} />
        </button>
        <button
          className="hbtn ib"
          type="button"
          aria-label={`Layout: ${skin}. Switch to ${SKIN_WORD[NEXT_SKIN[prefs.skin]]}`}
          title={`Layout: ${skin}`}
          onClick={() => setPrefs({ skin: NEXT_SKIN[prefs.skin] })}
        >
          <Icon name={SKIN_ICON[prefs.skin]} />
        </button>
        {onSettings ? (
          <button
            className="hbtn ib settings-btn"
            type="button"
            aria-haspopup="dialog"
            aria-expanded={settingsOpen}
            aria-label="Settings"
            title="Settings"
            onClick={(e) => onSettings(e.currentTarget)}
          >
            <Icon name="settings" />
          </button>
        ) : null}
        <button
          className="hbtn ib keys-btn"
          type="button"
          aria-haspopup="dialog"
          aria-label="Keyboard shortcuts"
          aria-keyshortcuts="?"
          title="Keyboard shortcuts (?)"
          onClick={onShortcuts}
        >
          <Icon name="keyboard" />
        </button>
      </div>
    </header>
  );
}
