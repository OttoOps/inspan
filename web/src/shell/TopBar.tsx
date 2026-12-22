import { useMemo, useRef, useState, type ReactNode } from "react";
import { asksOf } from "../panes/activity";
import { useBoard } from "../store/react";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { IconButton } from "../layout/IconButton";
import { Icon, type IconName } from "../layout/icons";
import type { ThemeClient } from "../api/themes";
import type { ThemeLibrary } from "../theme/library";
import type { PrefStorage, Prefs, PrefsPatch, ThemePref } from "../theme/prefs";
import { ThemePicker, type ThemePickerProps } from "../theme/ThemePicker";
import { BrandMark, BrandVersion } from "./Brand";
import { HeaderMenu, type HeaderEntry } from "./HeaderMenu";
import { useNotifications } from "./Notify";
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
  sidebar?: boolean;
  storage: PrefStorage | null;
  onShortcuts: () => void;
  onSettings?: (from: HTMLElement) => void;
  themes?: ThemeClient;
  themeLibrary?: ThemeLibrary;
  themesOpen?: boolean | "describe";
  onThemesOpen?: (open: boolean) => void;
  onThemesImport?: ThemePickerProps["onImport"];
  children?: ReactNode;
}

export function TopBar({ prefs, setPrefs, canEdit, editing, onEditingChange, sidebar = false, storage, onShortcuts, onSettings, themes, themeLibrary, themesOpen = false, onThemesOpen, onThemesImport, children }: TopBarProps) {
  const theme = THEME_WORD[prefs.theme];
  const composer = useOptionalComposer();
  const askOpen = !!composer?.open && composer.mode === "ask";
  const launchOpen = !!composer?.open && composer.mode === "launch";
  const rawAsks = useBoard((s) => s.board?.asks);
  const asks = useMemo(() => asksOf(rawAsks), [rawAsks]);
  const menu = useRef<HTMLButtonElement>(null);
  const { said, control: notify } = useNotifications();
  const picker = themes && onThemesOpen;
  const items: HeaderEntry[] = [
    canEdit && { id: "edit", icon: "editLayout", label: "Edit layout", checked: editing, run: () => onEditingChange(!editing) },
    { id: "labels", icon: "labels", label: "Show text labels", checked: prefs.labels, run: () => setPrefs({ labels: !prefs.labels }) },
    "sep",
    {
      id: "theme",
      icon: THEME_ICON[prefs.theme],
      label: `Theme: ${theme}`,
      name: `Theme: ${theme}. Switch to ${THEME_WORD[NEXT_THEME[prefs.theme]]}`,
      keys: "t",
      run: () => setPrefs({ theme: NEXT_THEME[prefs.theme] }),
    },
    picker && { id: "themes", icon: "palette", label: "Themes", keys: "Shift+T", dialog: true, run: () => onThemesOpen(true) },
    "sep",
    notify && { id: "notify", icon: "bell", label: notify.word, hint: notify.hint, disabled: !notify.canAsk, run: () => void notify.ask() },
    onSettings && { id: "settings", icon: "settings", label: "Settings", dialog: true, run: () => onSettings(menu.current ?? document.body) },
    { id: "keys", icon: "keyboard", label: "Keyboard shortcuts", keys: "?", dialog: true, run: onShortcuts },
  ];
  const [expanded, setExpanded] = useState(false);
  return (
    <header className="top">
      <button type="button" className="glance-menu" aria-label="Glance, board views and filters" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
        <svg width="28" height="26" viewBox="0 0 28 26" fill="none" strokeWidth="4.5" strokeLinecap="round" aria-hidden="true">
          <path stroke="var(--pg-mint)" d="M3 20V9Q3 4 8 4H11" />
          <path stroke="var(--pg-sky)" d="M11 22V12Q11 7 16 7H19" />
          <path stroke="var(--pg-violet)" d="M19 23V15Q19 10 24 10H25" />
        </svg>
        Glance <Icon name={expanded ? "collapse" : "expand"} small />
      </button>
      <span className="brand">
        <BrandMark />
        <h1>Inspan</h1>
        {sidebar ? null : <BrandVersion />}
      </span>
      {children}
      <span className="sr" role="status" aria-atomic="true">
        {said}
      </span>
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
        <UpdateButton storage={storage} />
        <DriftButton />
        <HeaderMenu items={items} button={menu}>
          {picker ? <ThemePicker themes={themes} library={themeLibrary} asks={asks} prefs={prefs} setPrefs={setPrefs} open={themesOpen !== false} focusDescribe={themesOpen === "describe"} onOpenChange={onThemesOpen} onImport={onThemesImport} opener={menu} /> : null}
        </HeaderMenu>
      </div>
    </header>
  );
}
