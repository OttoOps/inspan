import type { ReactNode } from "react";
import { Icon, type IconName } from "../layout/icons";
import type { PrefStorage, Prefs, Skin, ThemePref } from "../theme/prefs";
import { BrandMark } from "./Brand";
import { DriftButton, UpdateButton } from "./ServicePops";

export const NEXT_THEME: Record<ThemePref, ThemePref> = { dark: "light", light: "system", system: "dark" };
const THEME_WORD: Record<ThemePref, string> = { dark: "Dark", light: "Light", system: "System" };
const THEME_ICON: Record<ThemePref, IconName> = { dark: "themeDark", light: "themeLight", system: "themeSystem" };
const NEXT_SKIN: Record<Skin, Skin> = { dispatch: "workspace", workspace: "dispatch" };
const SKIN_WORD: Record<Skin, string> = { dispatch: "Dispatch", workspace: "Workspace" };
const SKIN_ICON: Record<Skin, IconName> = { dispatch: "layoutDispatch", workspace: "layoutWorkspace" };
const ELSEWHERE = "Launch, Ask, the dependency graph, Activity and Settings are on the full board";

export interface TopBarProps {
  prefs: Prefs;
  setPrefs: (patch: Partial<Prefs>) => void;
  canEdit: boolean;
  editing: boolean;
  onEditingChange: (editing: boolean) => void;
  storage: PrefStorage | null;
  onShortcuts: () => void;
  children?: ReactNode;
}

export function TopBar({ prefs, setPrefs, canEdit, editing, onEditingChange, storage, onShortcuts, children }: TopBarProps) {
  const compact = prefs.density === "compact";
  const theme = THEME_WORD[prefs.theme];
  const skin = SKIN_WORD[prefs.skin];
  return (
    <header className="top">
      <span className="brand">
        <BrandMark />
        <h1>Inspan</h1>
      </span>
      {children}
      <div className="tools">
        {canEdit ? (
          <button className="hbtn" type="button" aria-pressed={editing} onClick={() => onEditingChange(!editing)}>
            <Icon name="editLayout" />
            <span className="hl">Edit layout</span>
          </button>
        ) : null}
        <a className="hbtn full-board" href="/" title={ELSEWHERE}>
          <Icon name="fullBoard" />
          <span className="hl">Full board</span>
        </a>
        <UpdateButton storage={storage} />
        <DriftButton />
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
