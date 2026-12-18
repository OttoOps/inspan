import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import type { ModelSlot } from "../api/board";
import { useBoard, useBoardStore } from "../store/react";
import { collectFields } from "./sections";
import { CONF_POOL_POLL_MS, CONF_SECTIONS, errorWords, getAt, paintProblems, problemLine, SECTION_IDS, type Section } from "./conf";
import { FieldErrors } from "./fields";
import { useOptionalPrefs } from "../theme/PrefsContext";
import { ThemeImport } from "../theme/ThemeImport";
import { ThemeList } from "../theme/ThemeList";
import { BrowserPrefs } from "./BrowserPrefs";
import { Items } from "./items";
import { ConfModel, type SettingsModels } from "./model";
import { ModelPickers } from "./ModelPickers";
import { useSettings } from "./SettingsProvider";
import { stashPut, stashTake, useAuthStash, type ConfStash } from "./stash";
import { TypesafeKey } from "./TypesafeKey";
import { Unridden } from "./Unridden";
import { WorkflowSlots } from "./WorkflowSlots";
import "./settings.css";

const NAV_KEYS: Readonly<Record<string, (i: number, n: number) => number>> = {
  ArrowDown: (i) => i + 1,
  ArrowUp: (i) => i - 1,
  Home: () => 0,
  End: (_, n) => n - 1,
};

function hostFor(holder: HTMLElement) {
  return (el: HTMLElement | null) => {
    if (el && holder.parentNode !== el) el.appendChild(holder);
  };
}

function isPhone(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(max-width: 699px)").matches;
}

export function SettingsDialog() {
  const settings = useSettings();
  const store = useBoardStore();
  const models = useBoard((s) => s.models);
  const full = settings.access === "full";
  const dialog = useRef<HTMLDialogElement>(null);
  const panels = useRef<HTMLDivElement>(null);
  const bodies = useRef(new Map<Section, HTMLDivElement>());
  const tabs = useRef(new Map<Section, HTMLButtonElement>());
  const pick = useRef<HTMLSelectElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const notesBox = useRef<HTMLDivElement>(null);
  const notesFocus = useRef(false);
  const confirmFrom = useRef<Element | null>(null);
  const browserFocus = useRef<string | null>(null);
  const refocus = useRef<string | null>(null);
  const themesAfter = useRef(false);
  const wfDirty = useRef(false);
  const wfBusyRef = useRef(false);
  const [wfBusy, setWfBusy] = useState(false);
  const onWfDirty = useCallback((dirty: boolean) => {
    wfDirty.current = dirty;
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
          return body && active instanceof HTMLElement && body.contains(active) ? active.dataset.conf : undefined;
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
  const [wasOpen, setWasOpen] = useState(false);
  if (settings.open !== wasOpen) {
    setWasOpen(settings.open);
    if (settings.open) setOpens((n) => n + 1);
  }

  const focusNav = () => (isPhone() ? pick.current : tabs.current.get(m.tab))?.focus();

  useLayoutEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (settings.open && !d.open) {
      if (typeof d.showModal === "function") d.showModal();
      else d.setAttribute("open", "");
    } else if (!settings.open && d.open) {
      if (typeof d.close === "function") d.close();
      else d.removeAttribute("open");
    }
  }, [settings.open]);

  const picker = settings.picker;
  useLayoutEffect(() => {
    if (!settings.open) browserFocus.current = null;
    if (settings.open && full && !m.isOpen) {
      m.open(picker);
      const kept = browserFocus.current;
      browserFocus.current = null;
      if (kept) {
        m.showSection("browser");
        m.focusReq = null;
        refocus.current = kept;
      } else if (settings.section) {
        m.showSection(settings.section);
        m.focusReq = null;
      }
    } else if (!settings.open && m.isOpen) m.closed();
  }, [settings.open, full, picker, m, settings.section]);

  useLayoutEffect(() => {
    const id = refocus.current;
    if (!id || !settings.open) return;
    const el = panels.current?.querySelector<HTMLElement>(`#${id}`);
    if (!el) return;
    el.focus();
    if (document.activeElement === el) refocus.current = null;
  });

  useLayoutEffect(() => {
    const req = m.focusReq;
    if (!req || !settings.open) return;
    m.focusReq = null;
    if (req.nav) return void focusNav();
    const root = (req.sec && bodies.current.get(req.sec)) || panels.current;
    if (!root) return;
    let el = [...root.querySelectorAll<HTMLElement>("[data-conf], [data-uid]")].find((x) =>
      req.uid !== undefined ? x.dataset.uid === req.uid : x.dataset.conf === req.key,
    );
    if (el?.classList.contains("conf-checks")) el = el.querySelector("input") ?? el;
    el?.focus();
  });

  const scrollSeq = m.scrollSeq;
  useLayoutEffect(() => {
    if (panels.current) panels.current.scrollTop = 0;
  }, [scrollSeq]);

  const alertSeq = m.alertSeq;
  useEffect(() => {
    if (!alertSeq) return;
    setAlertText("");
    const t = setTimeout(() => setAlertText(m.alertText), 60);
    return () => clearTimeout(t);
  }, [alertSeq, m]);

  const confirming = m.confirming;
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
      <ThemeList library={clients.library} openVsx={clients.openVsx} sessions={clients.sessions} active={shown}>
        {(suspended) => <ThemeImport themes={clients.themes} openVsx={clients.openVsx} library={clients.library} active={shown && !suspended} focusSeq={importFocus} />}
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
    if (e.key !== "Escape" || e.nativeEvent.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    closeReq();
  };

  const onTabKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const step = NAV_KEYS[e.key];
    if (!step) return;
    e.preventDefault();
    const n = SECTION_IDS.length;
    const next = SECTION_IDS[(step(SECTION_IDS.indexOf(m.tab), n) + n) % n] as Section;
    m.showSection(next);
    tabs.current.get(next)?.focus();
  };

  const save = () => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && panels.current?.contains(active)) active.blur();
    void m.save();
  };

  const head = (
    <div className="conf-head">
      <div>
        <h2 id="settings-h">Settings</h2>
        {full ? (
          <p className="conf-path mono clip" id="settings-path" title={m.data?.path}>
            {m.data?.path ?? ""}
          </p>
        ) : null}
      </div>
      <button className="pbtn quiet" type="button" id="settings-close" onClick={closeReq}>
        Close
      </button>
    </div>
  );

  const askHeld = full && (m.busy || m.dirty());
  let body = null;
  if (open && !full) {
    body = (
      <>
        {head}
        <div id="settings-models">
          <div ref={hostFor(pickerHome)} />
          <section
            className="conf-panel"
            aria-labelledby="settings-browser-h"
            onFocus={(e) => {
              browserFocus.current = e.target.id || null;
            }}
            onBlur={(e) => {
              if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) browserFocus.current = null;
            }}
          >
            <h3 id="settings-browser-h">This browser</h3>
            <BrowserPrefs onThemes={toThemes} />
          </section>
          <section className="conf-panel" aria-labelledby="settings-themes-h">
            <h3 id="settings-themes-h">Themes</h3>
            {themesPanel(true)}
          </section>
        </div>
      </>
    );
  } else if (open) {
    const sections = m.sections();
    const fields = [...sections].flatMap(([sec, items]) => collectFields(sec, items));
    const painted = paintProblems(fields, m.problems(), m.bad);
    const dirty = m.dirty();
    const tab = m.tab;
    body = (
      <FieldErrors.Provider value={painted.errors}>
        {head}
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
                <button className="pbtn" type="button" onClick={() => void m.refresh()}>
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
        <div className="conf-main">
          <div className="conf-nav">
            <select ref={pick} id="settings-section" aria-label="Settings section" value={tab} onChange={(e) => m.showSection(e.target.value as Section)}>
              {CONF_SECTIONS.map(([sec, label]) => {
                const words = errorWords(painted.counts.get(sec) ?? 0);
                return (
                  <option key={sec} value={sec}>
                    {words ? `${label} (${words})` : label}
                  </option>
                );
              })}
            </select>
            <div className="conf-tabs" id="settings-tabs" role="tablist" aria-label="Settings sections" aria-orientation="vertical" onKeyDown={onTabKey}>
              {CONF_SECTIONS.map(([sec, label]) => (
                <button
                  key={sec}
                  ref={(el) => {
                    if (el) tabs.current.set(sec, el);
                    else tabs.current.delete(sec);
                  }}
                  className="conf-tab"
                  type="button"
                  role="tab"
                  id={`conf-tab-${sec}`}
                  aria-controls={`conf-panel-${sec}`}
                  aria-selected={sec === tab}
                  tabIndex={sec === tab ? 0 : -1}
                  onClick={() => m.showSection(sec)}
                >
                  <span>{label}</span>
                  <span className="conf-flag">{errorWords(painted.counts.get(sec) ?? 0)}</span>
                </button>
              ))}
            </div>
          </div>
          <div className="conf-panels" id="settings-panels" ref={panels} tabIndex={m.locked(tab) ? 0 : undefined}>
            {CONF_SECTIONS.map(([sec, label]) => (
              <section key={sec} className="conf-panel" id={`conf-panel-${sec}`} role="tabpanel" aria-labelledby={`conf-tab-${sec}`} hidden={sec !== tab}>
                <h3>{label}</h3>
                {sec === "launches" ? (
                  <>
                    <p className="meta">The ticket, worker and ask models save on their own, with their own Save buttons.</p>
                    <p className="meta" id="settings-ask-hold" hidden={!askHeld}>
                      Save or discard your other changes before you save the ask model.
                    </p>
                    <div id="settings-pickers" ref={hostFor(pickerHome)} />
                  </>
                ) : null}
                {sec === "workflow" ? <div ref={hostFor(flowHome)} /> : null}
                {sec === "browser" ? <BrowserPrefs onThemes={toThemes} /> : null}
                {sec === "themes" ? themesPanel(tab === "themes") : null}
                <div
                  key={m.builds[sec]}
                  className="conf-body"
                  inert={m.locked(sec)}
                  ref={(el) => {
                    if (el) bodies.current.set(sec, el);
                    else bodies.current.delete(sec);
                  }}
                >
                  {sec !== tab || sec === "workflow" || sec === "browser" || sec === "themes" ? null : m.draft ? (
                    <Items m={m} items={sections.get(sec) ?? []} />
                  ) : (
                    <p className="meta">{m.data ? "This file can't be edited here." : "Loading settings..."}</p>
                  )}
                </div>
                {sec === "decisions" && sec === tab ? <Unridden active={open} local={getAt(m.draft ?? undefined, ["decisions", "provider"]) === "unridden"} /> : null}
                {sec === "typesafe" && sec === tab ? (
                  <TypesafeKey active={open} held={askHeld} revision={m.revision} onSaving={() => m.askSaving("Saving the TypeSafe key.")} onSaved={() => m.askSaved()} />
                ) : null}
              </section>
            ))}
          </div>
        </div>
        <div className="conf-foot">
          <p className={"conf-said" + (m.bad.size ? " bad" : "")} id="settings-status" role="status">
            {m.status()}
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
          <div className="conf-acts" id="settings-acts" hidden={confirming}>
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
      onClose={() => {
        if (settings.open) settings.close();
      }}
    >
      {body}
      {opens
        ? createPortal(
            <ModelPickers
              full={full}
              focus={full || settings.section === "themes" ? picker : (picker ?? "ticket")}
              opened={opens}
              askHeld={askHeld}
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
              onDirtyChange={onWfDirty}
              onBusyChange={onWfBusy}
            />,
            flowHome,
          )
        : null}
    </dialog>
  );
}
