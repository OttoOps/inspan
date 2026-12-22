import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import type { ModelSlot } from "../api/board";
import { useBoard, useBoardStore } from "../store/react";
import { collectFields } from "./sections";
import { CONF_POOL_POLL_MS, CONF_SECTIONS, getAt, paintProblems, problemLine, sectionLabel, type Section } from "./conf";
import { FieldErrors } from "./fields";
import { useOptionalPrefs } from "../theme/PrefsContext";
import { ThemeImport } from "../theme/ThemeImport";
import { ThemeList, type ThemeSearch } from "../theme/ThemeList";
import { BrowserPrefs } from "./BrowserPrefs";
import { Icon } from "../layout/icons";
import { LEAVING, useLeaving } from "../layout/leaving";
import { SettingsHome } from "./SettingsHome";
import { SettingsNav, SettingsSectionMenu } from "./SettingsNav";
import { SettingsSearch } from "./SettingsSearch";
import { revealField, revealGroup, SettingsJump } from "./SectionLinks";
import { usePhone } from "./phone";
import { PANEL_TITLES, type Destination } from "./search";
import { Items } from "./items";
import { ConfModel, type SettingsModels } from "./model";
import { ModelPickers } from "./ModelPickers";
import { useSettings } from "./SettingsProvider";
import { stashPut, stashTake, useAuthStash, type ConfStash } from "./stash";
import { TypesafeKey } from "./TypesafeKey";
import { ComponentPanel } from "./ComponentPanel";
import { Unridden } from "./Unridden";
import { WorkflowSlots } from "./WorkflowSlots";
import "./settings.css";

const SCOPES: Partial<Record<Section, string>> = {
  overview: "",
  launches: "Shared launch defaults",
  workflow: "Shared workflow and repository overrides",
  browser: "Personal appearance and layout",
  themes: "Shared appearance",
};

function hostFor(holder: HTMLElement) {
  return (el: HTMLElement | null) => {
    if (el && holder.parentNode !== el) el.appendChild(holder);
  };
}

export function SettingsDialog() {
  const settings = useSettings();
  const store = useBoardStore();
  const models = useBoard((s) => s.models);
  const full = settings.access === "full";
  const compact = usePhone();
  const dialog = useRef<HTMLDialogElement>(null);
  const panels = useRef<HTMLDivElement>(null);
  const bodies = useRef(new Map<Section, HTMLDivElement>());
  const search = useRef<HTMLInputElement>(null);
  const jump = useRef<string | null>(null);
  const themeSearch = useRef<ThemeSearch>(null);
  const [themeFeedback, setThemeFeedback] = useState<HTMLDivElement | null>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const actions = useRef<HTMLDivElement>(null);
  const feedback = useRef<HTMLParagraphElement>(null);
  const notesBox = useRef<HTMLDivElement>(null);
  const notesFocus = useRef(false);
  const confirmFrom = useRef<Element | null>(null);
  const limitedView = useRef(false);
  const browserFocus = useRef<string | null>(null);
  const refocus = useRef<string | null>(null);
  const themesAfter = useRef(false);
  const [modelEdits, setModelEdits] = useState<Partial<Record<ModelSlot, { dirty: boolean; busy: boolean }>>>({});
  const [slotEdits, setSlotEdits] = useState({ dirty: false, busy: false });
  const onEditState = useCallback((slot: ModelSlot, dirty: boolean, busy: boolean) => {
    setModelEdits((old) => ({ ...old, [slot]: { dirty, busy } }));
  }, []);
  const onSlotState = useCallback((dirty: boolean, busy: boolean) => setSlotEdits({ dirty, busy }), []);
  const [overrideDirty, setOverrideDirty] = useState(false);
  const modelDirty = overrideDirty || Object.values(modelEdits).some((edit) => edit.dirty);
  const savingModel = Object.values(modelEdits).some((edit) => edit.busy);
  const wfDirty = useRef(false);
  const wfBusyRef = useRef(false);
  const [roleEdits, setRoleEdits] = useState(false);
  const [wfBusy, setWfBusy] = useState(false);
  const onWfDirty = useCallback((dirty: boolean) => {
    wfDirty.current = dirty;
    setRoleEdits(dirty);
  }, []);
  const onWfBusy = useCallback((busy: boolean) => {
    wfBusyRef.current = busy;
    setWfBusy(busy);
  }, []);
  const [m] = useState(
    () =>
      new ConfModel({
        get: () => store.settings.get(),
        save: (body) => store.settings.save(body),
        pools: () => store.settings.pools(),
        refreshModels: () => void store.refreshModels(),
        flowChanged: () => {
          const st = store.getState();
          if (st.board?.flow || st.flow.data) void store.refreshFlow();
        },
        takeStash: () => stashTake<ConfStash>("conf"),
        activeConf: (sec) => {
          const body = bodies.current.get(sec);
          const active = document.activeElement;
          return body && active instanceof HTMLElement && body.contains(active) ? active.closest<HTMLElement>("[data-conf]")?.dataset.conf : undefined;
        },
      }),
  );
  useSyncExternalStore(m.subscribe, m.getVersion);
  useAuthStash("conf", () => (full && settings.open ? m.stash() : null));
  useAuthStash("dialog", () => (settings.open ? { picker: settings.picker } : null));
  const reopen = useRef(settings.show);
  useEffect(() => {
    const back = stashTake<{ picker: ModelSlot | null }>("dialog");
    if (back) reopen.current(back.picker ?? null, null);
  }, []);
  useEffect(() => {
    if (settings.access !== "models") return;
    stashPut("conf", null);
    stashPut("workflow", null);
    stashPut("workflow-tiers", null);
    stashPut("workflow-roles", null);
    stashPut("models:overrides", null);
  }, [settings.access]);
  m.models = models.data as SettingsModels | null;
  m.modelsError = models.error ? "Could not refresh models: " + models.error.message : "";
  const [alertText, setAlertText] = useState("");
  const [pickerHome] = useState(() => document.createElement("div"));
  const [flowHome] = useState(() => document.createElement("div"));
  const [opens, setOpens] = useState(0);
  const [wfReset, setWfReset] = useState(0);
  const [jumpPicker, setJumpPicker] = useState<{ slot: ModelSlot; seq: number } | null>(null);
  const [wasOpen, setWasOpen] = useState(false);
  if (settings.open !== wasOpen) {
    setWasOpen(settings.open);
    if (settings.open) setOpens((n) => n + 1);
  }

  const overview = m.tab === "overview";
  const backTo = useRef<Section | null>(null);
  const focusNav = () => {
    const root = dialog.current;
    if (compact && overview) {
      const dest = backTo.current && root?.querySelector<HTMLElement>(`[data-settings-destination="${backTo.current}"]`);
      if (dest) {
        revealGroup(dest);
        dest.focus();
      } else root?.querySelector<HTMLElement>("#settings-h")?.focus();
      return;
    }
    if (compact && document.activeElement?.id === "settings-section") return;
    root?.querySelector<HTMLElement>(compact ? "#settings-back" : `#conf-tab-${m.tab}`)?.focus();
  };

  const choose = (sec: Section) => {
    if (sec === "overview") backTo.current = m.tab;
    m.focusReq = { nav: true };
    m.showSection(sec);
  };

  const goTo = (d: Destination) => {
    if (d.field !== undefined) return m.goTo(d.field);
    const match = d.sec === "launches" ? d.selector?.match(/\[data-picker="(ticket|worker|ask)"\]/) : null;
    if (match) {
      const slot = match[1] as ModelSlot;
      setJumpPicker((prev) => ({ slot, seq: (prev?.seq ?? 0) + 1 }));
    }
    jump.current = d.selector ?? ".conf-title";
    m.showSection(d.sec);
  };

  const leaving = useLeaving(settings.open, dialog);

  const picker = settings.picker;
  useLayoutEffect(() => {
    if (!settings.open) browserFocus.current = null;
    if (settings.open && full && !m.isOpen) {
      backTo.current = null;
      const kept = browserFocus.current;
      browserFocus.current = null;
      const pending = savingModel || (limitedView.current && modelDirty) ? "launches" : slotEdits.busy ? "workflow" : null;
      m.open(picker, kept ? "browser" : settings.section ?? (picker ? null : pending));
      if (kept || settings.section) m.focusReq = null;
      if (kept) refocus.current = kept;
    } else if (!settings.open && m.isOpen) m.closed();
    limitedView.current = settings.open && !full;
  }, [settings.open, full, picker, m, settings.section, savingModel, modelDirty, slotEdits.busy]);

  useLayoutEffect(() => {
    const id = refocus.current;
    if (!id || !settings.open) return;
    const el = panels.current?.querySelector<HTMLElement>(`#${id}`);
    if (!el) return;
    el.focus();
    if (document.activeElement === el) refocus.current = null;
  });

  const scrollSeq = m.scrollSeq;
  useLayoutEffect(() => {
    const box = panels.current;
    if (!box || !settings.open) return;
    box.scrollTop = 0;
    const selector = jump.current;
    jump.current = null;
    if (!selector) return;
    const root = box.querySelector<HTMLElement>(`#conf-panel-${m.tab}`);
    const heading = compact ? dialog.current?.querySelector<HTMLElement>(m.tab === "overview" ? "#settings-h" : "#settings-section") : root?.querySelector<HTMLElement>(".conf-title");
    if (!root || !heading) return;
    const focusTarget = () => {
      const el = root.querySelector<HTMLElement>(selector);
      if (!el) return false;
      revealGroup(el);
      el.focus({ preventScroll: true });
      if (document.activeElement !== el) return false;
      el.scrollIntoView?.({ block: "center" });
      return true;
    };
    if (focusTarget()) return;
    heading.focus();
    if (m.tab !== "workflow" || root.querySelector(".wf-sec, #wf-load-err")) return;
    const observer = new MutationObserver(() => {
      if (document.activeElement !== heading || focusTarget() || root.querySelector(".wf-sec, #wf-load-err")) observer.disconnect();
    });
    observer.observe(root, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [scrollSeq, settings.open, m]);

  useLayoutEffect(() => {
    const req = m.focusReq;
    if (!req || !settings.open) return;
    m.focusReq = null;
    if (req.nav) return void focusNav();
    const root = (req.sec && bodies.current.get(req.sec)) || panels.current;
    if (!root) return;
    const field = [...root.querySelectorAll<HTMLElement>("[data-conf], [data-uid]")].find((x) =>
      req.uid !== undefined ? x.dataset.uid === req.uid : x.dataset.conf === req.key,
    );
    const el = field && revealField(field);
    el?.focus();
    if (req.uid && el) {
      if (document.activeElement === el) el.scrollIntoView?.({ block: "center" });
      else focusNav();
    }
  });

  const alertSeq = m.alertSeq;
  useEffect(() => {
    if (!alertSeq) return;
    setAlertText("");
    const t = setTimeout(() => setAlertText(m.alertText), 60);
    return () => clearTimeout(t);
  }, [alertSeq, m]);

  const confirming = m.confirming;
  const showActions = settings.open && full && (m.busy || m.dirty() || m.canSave());
  useLayoutEffect(() => {
    if (!showActions && !confirming && actions.current?.contains(document.activeElement)) feedback.current?.focus();
  }, [showActions, confirming]);

  useLayoutEffect(() => {
    if (!settings.open) return;
    if (confirming) {
      keep.current?.focus();
      return;
    }
    const back = confirmFrom.current;
    if (!back) return;
    confirmFrom.current = null;
    if (back instanceof HTMLElement && back.isConnected && dialog.current?.contains(back)) back.focus();
    else focusNav();
  }, [confirming]);

  const open = settings.open;
  useEffect(() => {
    if (!open || !full) return;
    const t = setInterval(() => {
      if (m.tab === "pools" && !m.liveBusy && !document.hidden) void m.refreshPoolStates();
    }, CONF_POOL_POLL_MS);
    return () => clearInterval(t);
  }, [open, full, m]);

  useEffect(() => {
    if (!full) return;
    const onUnload = (e: BeforeUnloadEvent) => {
      if (!m.dirty() && !(open && (wfDirty.current || wfBusyRef.current))) return;
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", onUnload);
    return () => window.removeEventListener("beforeunload", onUnload);
  }, [full, open, m]);

  const closeRef = useRef(() => {});
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing || e.defaultPrevented) return;
      if (e.target instanceof Node && dialog.current?.contains(e.target)) return;
      e.preventDefault();
      closeRef.current();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open]);

  const notes = full ? m.notes() : [];
  const notesKey = JSON.stringify(notes);
  useLayoutEffect(() => {
    const box = notesBox.current;
    if (!notesFocus.current || !box) return;
    const active = document.activeElement;
    if (box.contains(active)) return;
    notesFocus.current = false;
    if (!active || active === document.body) focusNav();
  }, [notesKey]);

  const prefsControl = useOptionalPrefs();
  const openThemes = prefsControl?.openThemes;
  const clients = prefsControl?.themeClients;
  const importFocus = settings.section === "themes" ? settings.sectionSeq : 0;
  const themesPanel = (shown: boolean) =>
    clients ? (
      <ThemeList
        library={clients.library}
        openVsx={clients.openVsx}
        sessions={clients.sessions}
        active={shown}
        importFocus={importFocus}
        initialTarget={settings.themeTarget}
        deferSearch={themeSearch}
        feedbackHost={themeFeedback}
      >
        {(suspended, target) => <ThemeImport themes={clients.themes} openVsx={clients.openVsx} library={clients.library} active={shown && !suspended} target={target} />}
      </ThemeList>
    ) : (
      <p className="meta">Themes cannot be imported here.</p>
    );
  const toThemes = openThemes
    ? () => {
        if (m.busy || wfBusyRef.current) return;
        if (full && (m.dirty() || wfDirty.current)) {
          ask(true);
          themesAfter.current = true;
          return;
        }
        openThemes();
      }
    : undefined;

  const ask = (on: boolean) => {
    themesAfter.current = false;
    if (on) confirmFrom.current = document.activeElement;
    m.confirming = on;
    m.emit();
  };

  const closeReq = () => {
    if (m.busy || wfBusyRef.current) return;
    if (m.confirming) return ask(false);
    if (full && (m.dirty() || wfDirty.current)) return ask(true);
    settings.close();
  };

  useLayoutEffect(() => {
    closeRef.current = closeReq;
  });

  const onKeyDown = (e: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (e.nativeEvent.isComposing || e.defaultPrevented) return;
    if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey && search.current &&
        e.target instanceof HTMLElement && !e.target.matches("input, select, textarea, [contenteditable]")) {
      e.preventDefault();
      e.stopPropagation();
      search.current.focus();
      return;
    }
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    closeReq();
  };

  const save = () => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && panels.current?.contains(active)) active.blur();
    void m.save();
  };

  const sections = open && full ? m.sections() : new Map<Section, never[]>();
  const fields = [...sections].flatMap(([sec, items]) => collectFields(sec, items));
  const scope = SCOPES[m.tab];
  const head = (menu?: ReactNode) => (
    <div className="conf-head">
      {full && compact && !overview && (
        <button className="pbtn quiet" type="button" id="settings-back" aria-label="Back to all settings" aria-description={PANEL_TITLES[m.tab]} onClick={() => choose("overview")}>
          <Icon name="chevron" />
        </button>
      )}
      <div className="conf-heading">
        <h2 id="settings-h" tabIndex={-1}>Settings</h2>
        {menu}
        {full ? (
          <p className="conf-path clip" id="settings-path" hidden={overview} title={m.data?.path}>
            {scope ?? (
              <>
                {compact && m.tab === "json" ? null : <span>Shared board · Save to apply</span>}
                {(!compact || m.tab === "json") && <span className="mono"><bdi dir="ltr">{m.data?.path}</bdi></span>}
              </>
            )}
          </p>
        ) : null}
      </div>
      {full && (
        <SettingsSearch
          input={search}
          fields={fields}
          features={{ overrides: !!m.models?.launchOverrides, themes: !!clients, themeChat: !!clients?.sessions }}
          onPick={(d) => themeSearch.current ? themeSearch.current(d.label, () => goTo(d)) : goTo(d)}
        />
      )}
      <button className="pbtn quiet" type="button" id="settings-close" aria-label="Close" title="Close settings (Esc)" onClick={closeReq}>
        <Icon name="dismiss" />
      </button>
    </div>
  );

  const askHeld = full && (m.busy || m.dirty());
  let body = null;
  if (open && !full) {
    body = (
      <>
        {head()}
        <div id="settings-models">
          <div className="md-zone is-shared">
            <div className="md-zone-head">
              <h3>Launch models</h3>
            </div>
            <div ref={hostFor(pickerHome)} />
          </div>
          <section
            className="conf-panel md-zone is-personal"
            aria-labelledby="settings-browser-h"
            onFocus={(e) => {
              browserFocus.current = e.target.id || null;
            }}
            onBlur={(e) => {
              if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) browserFocus.current = null;
            }}
          >
            <h3 id="settings-browser-h" tabIndex={-1}>This browser</h3>
            <BrowserPrefs />
          </section>
          <section className="conf-panel md-zone is-shared" aria-labelledby="settings-themes-h">
            <div className="md-zone-head">
              <h3 id="settings-themes-h" tabIndex={-1}>Themes</h3>
              <span className="conf-scope">Everyone on the board</span>
            </div>
            {themesPanel(true)}
          </section>
        </div>
      </>
    );
  } else if (open) {
    const painted = paintProblems(fields, m.problems(fields), m.bad);
    const dirty = m.dirty();
    const tab = m.tab;
    const modified = m.modifiedSections(fields);
    const pending = [...modified].map((sec) => sec === "launches" ? "Launch permissions" : sectionLabel(sec));
    if (modelDirty) modified.add("launches");
    if (slotEdits.dirty || roleEdits) modified.add("workflow");
    const status = m.status();
    body = (
      <FieldErrors.Provider value={painted.errors}>
        {head(<SettingsSectionMenu tab={tab} counts={painted.counts} modified={modified} onSelect={choose} />)}
        <div
          className="conf-notes"
          id="settings-notes"
          ref={notesBox}
          onFocus={() => {
            notesFocus.current = true;
          }}
          onBlur={(e) => {
            if (e.relatedTarget && !notesBox.current?.contains(e.relatedTarget)) notesFocus.current = false;
          }}
        >
          {notes.map((n, i) => (
            <div className={"conf-note " + n.tone} key={`${i}:${n.head}`}>
              <strong>{n.head}</strong>
              {n.text ? <span>{n.text}</span> : null}
              {n.errors?.map((e, j) => (
                <button className="linkish" type="button" key={`${j}:${e.field}`} onClick={() => m.goTo(e.field)}>
                  {problemLine(e)}
                </button>
              ))}
              {n.retry ? (
                <button className="pbtn conf-retry" type="button" onClick={() => void m.refresh()}>
                  {n.retry}
                </button>
              ) : null}
              {n.load ? (
                <button className="pbtn" type="button" onClick={() => m.discard()}>
                  Discard my edits and load the file
                </button>
              ) : null}
            </div>
          ))}
        </div>
        <div className={overview ? "conf-main is-home" : "conf-main"}>
          <SettingsNav tab={tab} counts={painted.counts} modified={modified} onSelect={choose} />
          <div className="conf-panels" id="settings-panels" ref={panels} tabIndex={m.locked(tab) ? 0 : undefined}>
            {CONF_SECTIONS.map(([sec]) => (
              <section key={sec} className="conf-panel" id={`conf-panel-${sec}`} role="tabpanel" aria-labelledby={`conf-tab-${sec}`} hidden={sec !== tab}>
                <h3 className={compact || sec === "overview" ? "sr" : "conf-title"} tabIndex={-1}>{PANEL_TITLES[sec]}</h3>
                {sec === "overview" && (
                  <SettingsHome m={m} compact={compact} counts={painted.counts} modified={modified} onChoose={choose} onJump={goTo} />
                )}
                {sec === "launches" ? (
                  <>
                    <div id="settings-pickers" ref={hostFor(pickerHome)} />
                  </>
                ) : null}
                {sec === "workflow" ? <div ref={hostFor(flowHome)} /> : null}
                {sec === "browser" ? <BrowserPrefs onThemes={toThemes} /> : null}
                {sec === "themes" ? themesPanel(tab === "themes") : null}
                {sec === "typesafe" && sec === tab ? (
                  <>
                    <p className="meta">Each question’s content leaves this machine and may incur charges.</p>
                    <TypesafeKey active={open} held={askHeld} revision={m.revision} onSaving={() => m.askSaving("Saving the TypeSafe key.")} onSaved={() => m.askSaved()} />
                  </>
                ) : null}
                <div
                  key={m.builds[sec]}
                  className="conf-body"
                  inert={m.locked(sec)}
                  ref={(el) => {
                    if (el) bodies.current.set(sec, el);
                    else bodies.current.delete(sec);
                  }}
                >
                  {sec === "overview" || sec !== tab || sec === "workflow" || sec === "browser" || sec === "themes" ? null : m.draft ? (
                    <Items m={m} items={sections.get(sec) ?? []} />
                  ) : (
                    <p className="meta">{m.data ? "This file can't be edited here." : "Loading settings..."}</p>
                  )}
                </div>
                {sec === "components" && sec === tab && open ? <ComponentPanel choose={choose} /> : null}
                {sec === "decisions" && sec === tab ? <Unridden active={open} local={getAt(m.draft ?? undefined, ["decisions", "provider"]) === "unridden"} /> : null}
              </section>
            ))}
          </div>
        </div>
        <div className={showActions || confirming || status ? "conf-foot" : "sr"}>
          <p className={"conf-said" + (m.bad.size ? " bad" : "")} id="settings-status" role="status" ref={feedback} tabIndex={-1}>
            {status}
            {pending.length > 0 && !confirming && !m.busy && !m.bad.size && (
              <span className="conf-pending">
                {pending.slice(0, 3).join(" · ")}
                {pending.length > 3 ? ` +${pending.length - 3} more` : ""}
              </span>
            )}
          </p>
          <p className="sr" id="settings-alert" role="alert">
            {alertText}
          </p>
          <div className="conf-acts" id="settings-confirm" role="group" aria-labelledby="settings-confirm-q" hidden={!confirming}>
            <span id="settings-confirm-q">Discard your unsaved changes?</span>
            <button ref={keep} className="pbtn" type="button" id="settings-keep" onClick={() => ask(false)}>
              Keep editing
            </button>
            <button
              className="pbtn"
              type="button"
              id="settings-drop"
              disabled={m.busy || wfBusy}
              onClick={() => {
                if (m.busy || wfBusyRef.current) return;
                confirmFrom.current = null;
                const then = themesAfter.current && openThemes;
                themesAfter.current = false;
                if (!m.dropAndClose()) return;
                wfDirty.current = false;
                setWfReset((n) => n + 1);
                if (then) then();
                else settings.close();
              }}
            >
              Discard and close
            </button>
          </div>
          <div className="conf-acts" id="settings-acts" ref={actions} hidden={confirming || !showActions}>
            <button
              className="pbtn quiet"
              type="button"
              id="settings-discard"
              aria-disabled={dirty && !m.busy ? undefined : "true"}
              onClick={() => {
                if (m.dirty()) m.discard();
              }}
            >
              Discard changes
            </button>
            <button className="pbtn conf-go" type="button" id="settings-save" aria-disabled={m.canSave() ? undefined : "true"} onClick={save}>
              Save settings
            </button>
          </div>
        </div>
      </FieldErrors.Provider>
    );
  }

  const lastBody = useRef<ReactNode>(null);
  useLayoutEffect(() => {
    if (open) lastBody.current = body;
  });

  return (
    <dialog
      ref={dialog}
      id="settings-dlg"
      className={"settings-dlg" + (full ? "" : " models-only")}
      aria-labelledby="settings-h"
      onKeyDown={onKeyDown}
      onCancel={(e) => {
        e.preventDefault();
        closeReq();
      }}
      onClose={(e) => {
        if (settings.open && !e.currentTarget.open) settings.close();
      }}
      {...(leaving ? LEAVING : null)}
    >
      <SettingsJump.Provider value={full ? goTo : null}>
        <Fragment key={opens}>{open ? body : leaving ? lastBody.current : null}</Fragment>
        <div className="conf-theme-feedback" ref={setThemeFeedback} />
        {opens
          ? createPortal(
              <ModelPickers
                full={full}
                focus={full || compact || settings.section === "themes" ? picker : (picker ?? "ticket")}
                expand={!!picker}
                jump={jumpPicker}
                opened={opens}
                askHeld={askHeld}
                onEditState={onEditState}
                onOverrideChange={setOverrideDirty}
                onAskSaving={() => m.askSaving()}
                onAskSaved={() => m.askSaved()}
                keep={open}
              />,
              pickerHome,
            )
          : null}
        {opens && full
          ? createPortal(
              <WorkflowSlots
                active={open && m.tab === "workflow"}
                opened={opens}
                reset={wfReset}
                keep={open}
                onSlotState={onSlotState}
                onDirtyChange={onWfDirty}
                onBusyChange={onWfBusy}
              />,
              flowHome,
            )
          : null}
      </SettingsJump.Provider>
    </dialog>
  );
}
