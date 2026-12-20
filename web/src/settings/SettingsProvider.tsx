import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ModelSlot } from "../api/board";
import { isApiError } from "../api/errors";
import { useBoard, useBoardStore } from "../store/react";
import type { PickTarget } from "../theme/picker";
import type { Section } from "./conf";

export type SettingsAccess = "unknown" | "full" | "models";

export interface SettingsControl {
  readonly open: boolean;
  readonly picker: ModelSlot | null;
  readonly access: SettingsAccess;
  readonly opener: HTMLElement | null;
  readonly section: Section | null;
  readonly sectionSeq: number;
  readonly themeTarget: PickTarget;
  show(picker?: ModelSlot | null, from?: HTMLElement | null, section?: Section | null, themeTarget?: PickTarget): void;
  close(): void;
}

const SettingsContext = createContext<SettingsControl | null>(null);

export function useSettings(): SettingsControl {
  const c = useContext(SettingsContext);
  if (!c) throw new Error("useSettings needs a SettingsProvider above it");
  return c;
}

export function useOptionalSettings(): SettingsControl | null {
  return useContext(SettingsContext);
}

export function SettingsProvider({ loopback, children }: { loopback: boolean; children: ReactNode }) {
  const store = useBoardStore();
  const live = useBoard((s) => s.connection === "live");
  const [open, setOpen] = useState(false);
  const [picker, setPicker] = useState<ModelSlot | null>(null);
  const [section, setSection] = useState<{ sec: Section | null; seq: number; target: PickTarget }>({ sec: null, seq: 0, target: "both" });
  const [access, setAccess] = useState<SettingsAccess>(loopback ? "full" : "unknown");
  const opener = useRef<HTMLElement | null>(null);

  const probe = useRef<AbortController | null>(null);
  const settled = useRef(loopback);
  const again = useRef(false);
  const ask = useCallback(() => {
    if (settled.current) return;
    if (probe.current) {
      again.current = true;
      return;
    }
    again.current = false;
    const ctl = new AbortController();
    probe.current = ctl;
    store.settings.get(ctl.signal).then(
      () => {
        settled.current = true;
        setAccess("full");
      },
      (e: unknown) => {
        if (ctl.signal.aborted) return;
        probe.current = null;
        if (isApiError(e) && e.status === 403) {
          settled.current = true;
          setAccess("models");
        } else if (again.current) ask();
      },
    );
  }, [store]);
  useEffect(() => {
    if (live) ask();
  }, [live, ask]);
  useEffect(
    () => () => {
      probe.current?.abort();
      probe.current = null;
    },
    [],
  );

  const show = useCallback(
    (p: ModelSlot | null = null, from: HTMLElement | null = null, sec: Section | null = null, target: PickTarget = "both") => {
      ask();
      opener.current = from ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
      setPicker(p);
      setSection((was) => ({ sec, seq: sec ? was.seq + 1 : was.seq, target }));
      setOpen(true);
    },
    [ask],
  );

  const close = useCallback(() => {
    setOpen(false);
    const back = opener.current;
    opener.current = null;
    if (back?.isConnected) back.focus();
  }, []);

  const value = useMemo<SettingsControl>(
    () => ({ open, picker, access, opener: opener.current, section: section.sec, sectionSeq: section.seq, themeTarget: section.target, show, close }),
    [open, picker, access, section, show, close],
  );
  return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>;
}
