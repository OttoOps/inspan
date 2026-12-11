import { useMemo, type ReactNode } from "react";
import { asksOf } from "../panes/activity";
import { useBoard } from "../store/react";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { IconButton } from "../layout/IconButton";
import type { IconName } from "../layout/icons";
import type { ThemeClient } from "../api/themes";
import type { ThemeLibrary } from "../theme/library";
import type { PrefStorage, Prefs, PrefsPatch, ThemePref } from "../theme/prefs";
import { ThemePicker } from "../theme/ThemePicker";
import { BrandMark } from "./Brand";
import { NotifyButton } from "./Notify";
import { DriftButton, UpdateButton } from "./ServicePops";

export const NEXT_THEME: Record<ThemePref, ThemePref> = { dark: "system", system: "light", light: "dark" };
export const THEME_WORD: Record<ThemePref, string> = { dark: "Dark", light: "Light", system: "System" };
const THEME_ICON: Record<ThemePref, IconName> = { dark: "themeDark", light: "themeLight", system: "themeSystem" };

export interface TopBarProps {
  prefs: Prefs;
  setPrefs: (patch: PrefsPatch) => void;
  canEdit: boolean;
  editing: boolean;
  onEditingChange: (editing: boolean) => void;
  storage: PrefStorage | null;
  onShortcuts: () => void;
  onSettings?: (from: HTMLElement) => void;
  settingsOpen?: boolean;
  themes?: ThemeClient;
  themeLibrary?: ThemeLibrary;
  themesOpen?: boolean | "describe";
  onThemesOpen?: (open: boolean) => void;
  onThemesImport?: (from: HTMLElement | null) => void;
  children?: ReactNode;
}

export function TopBar({ prefs, setPrefs, canEdit, editing, onEditingChange, storage, onShortcuts, onSettings, settingsOpen = false, themes, themeLibrary, themesOpen = false, onThemesOpen, onThemesImport, children }: TopBarProps) {
  const theme = THEME_WORD[prefs.theme];
  const composer = useOptionalComposer();
  const askOpen = !!composer?.open && composer.mode === "ask";
  const launchOpen = !!composer?.open && composer.mode === "launch";
  const rawAsks = useBoard((s) => s.board?.asks);
  const asks = useMemo(() => asksOf(rawAsks), [rawAsks]);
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
        <IconButton icon="labels" label="Show text labels" className="hbtn ib labels-btn" aria-pressed={prefs.labels} onClick={() => setPrefs({ labels: !prefs.labels })} />
        {themes && onThemesOpen ? <ThemePicker themes={themes} library={themeLibrary} asks={asks} prefs={prefs} setPrefs={setPrefs} open={themesOpen !== false} focusDescribe={themesOpen === "describe"} onOpenChange={onThemesOpen} onImport={onThemesImport} /> : null}
        <IconButton
          icon={THEME_ICON[prefs.theme]}
          label={`Theme: ${theme}`}
          name={`Theme: ${theme}. Switch to ${THEME_WORD[NEXT_THEME[prefs.theme]]}`}
          keys="t"
          className="hbtn ib"
          aria-keyshortcuts="t"
          onClick={() => setPrefs({ theme: NEXT_THEME[prefs.theme] })}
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
