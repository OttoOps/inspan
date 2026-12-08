import type { ReactNode } from "react";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { IconButton } from "../layout/IconButton";
import type { IconName } from "../layout/icons";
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
            <IconButton
              icon="ask"
              label="Ask"
              name={composer.unread ? "Ask, an answer is ready" : "Ask"}
              keys="a"
              className="hbtn ask-btn"
              data-composer="ask"
              aria-controls="composer"
              aria-expanded={askOpen}
              aria-keyshortcuts="a"
              data-unread={composer.unread ? "" : undefined}
              onClick={(e) => composer.toggle("ask", e.currentTarget)}
            />
            <IconButton
              icon="launch"
              label="Launch"
              keys="l"
              className="hbtn is-go"
              data-composer="launch"
              aria-controls="composer"
              aria-expanded={launchOpen}
              aria-keyshortcuts="l"
              onClick={(e) => composer.toggle("launch", e.currentTarget)}
            />
          </>
        ) : null}
        {canEdit ? (
          <IconButton icon="editLayout" label="Edit layout" className="hbtn" aria-pressed={editing} onClick={() => onEditingChange(!editing)} />
        ) : null}
        <UpdateButton storage={storage} />
        <DriftButton />
        <NotifyButton />
        <IconButton
          icon="density"
          label="Compact rows"
          keys="d"
          className="hbtn ib density-btn"
          aria-pressed={compact}
          aria-keyshortcuts="d"
          onClick={() => setPrefs({ density: compact ? "comfortable" : "compact" })}
        />
        <IconButton icon="labels" label="Show text labels" className="hbtn ib labels-btn" aria-pressed={prefs.labels} onClick={() => setPrefs({ labels: !prefs.labels })} />
        <IconButton
          icon={THEME_ICON[prefs.theme]}
          label={`Theme: ${theme}`}
          name={`Theme: ${theme}. Switch to ${THEME_WORD[NEXT_THEME[prefs.theme]]}`}
          keys="t"
          className="hbtn ib"
          aria-keyshortcuts="t"
          onClick={() => setPrefs({ theme: NEXT_THEME[prefs.theme] })}
        />
        <IconButton
          icon={SKIN_ICON[prefs.skin]}
          label={`Layout: ${skin}`}
          name={`Layout: ${skin}. Switch to ${SKIN_WORD[NEXT_SKIN[prefs.skin]]}`}
          className="hbtn ib"
          onClick={() => setPrefs({ skin: NEXT_SKIN[prefs.skin] })}
        />
        {onSettings ? (
          <IconButton
            icon="settings"
            label="Settings"
            className="hbtn ib settings-btn"
            aria-haspopup="dialog"
            aria-expanded={settingsOpen}
            onClick={(e) => onSettings(e.currentTarget)}
          />
        ) : null}
        <IconButton
          icon="keyboard"
          label="Keyboard shortcuts"
          keys="?"
          className="hbtn ib keys-btn"
          aria-haspopup="dialog"
          aria-keyshortcuts="?"
          onClick={onShortcuts}
        />
      </div>
    </header>
  );
}
