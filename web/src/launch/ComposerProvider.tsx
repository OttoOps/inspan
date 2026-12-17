import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { LaunchItem, LaunchResult, LaunchResults, ModelChoice, ModelsView } from "../api/board";
import { asksOf, type Ask } from "../panes/activity";
import { useInspector } from "../panes/inspect";
import { plain, untok } from "../panes/needs";
import { useBoard, useBoardStore } from "../store/react";
import { useDictation } from "../voice/Voice";
import { launchEntries, LAUNCH_FORMS, launchRef, parseIssueRef, refIdentity } from "./refs";

export type ComposerMode = "launch" | "ask";

export const LAUNCH_POLL_MS = 2000;
export const RESERVE_POLL_MS = 60000;

function needsReserveRefresh(choice: ModelChoice | null | undefined): boolean {
  return !!choice && choice.mode !== "pool" && ((choice.reserve ?? 0) > 0 || !!choice.error);
}

export function watchReserves(d: ModelsView | null): boolean {
  if (!d) return false;
  if (d.projectsError || d.capabilitiesError || [d.ticket, d.worker, d.ask].some(needsReserveRefresh)) return true;
  if (d.repoOverrides?.some(needsReserveRefresh) || d.workerRepoOverrides?.some(needsReserveRefresh)) return true;
  return d.launchOverrides?.targets.some(({ ticket, worker }) =>
    [ticket, worker].some(({ effective, inherited, checkedIn, profiles }) =>
      [effective, inherited, checkedIn].some(needsReserveRefresh) || profiles.some((p) => needsReserveRefresh(p.choice)),
    ),
  ) ?? false;
}

export const SLOTS: Record<ComposerMode, string> = { launch: "launch", ask: "ask" };

export type OutRow =
  | { k: "head"; id: string; text: string }
  | { k: "wait"; id: string; issue: string; resolve: string; slot: number }
  | { k: "clarify"; id: string; r: LaunchResult }
  | { k: "good"; id: string; r: LaunchResult }
  | { k: "bad"; id: string; text: string }
  | { k: "note"; id: string; text: string };

export interface Said {
  text: string;
  urgent: boolean;
  n: number;
}

interface Drafts {
  launch: string;
  ask: string;
}

export interface ComposerApi {
  open: boolean;
  mode: ComposerMode;
  unread: boolean;
  focus: { n: number; go: boolean };
  drafts: Drafts;
  picks: ReadonlyMap<string, string>;
  rows: readonly OutRow[];
  said: Said;
  show(mode: ComposerMode, from?: HTMLElement | null): void;
  toggle(mode: ComposerMode, from?: HTMLElement | null): void;
  close(focus?: boolean): void;
  setMode(mode: ComposerMode): void;
  launchRef(ref: string, from?: HTMLElement | null): void;
  setDraft(mode: ComposerMode, text: string): void;
  setPick(ref: string, project: string): void;
  clearPicks(): void;
  replacePicks(picks: ReadonlyMap<string, string>): void;
  setRows(rows: OutRow[]): void;
  swapRow(id: string, r: LaunchResult): void;
  dropRow(id: string): void;
  launched(r: LaunchResults): void;
  announce(text: string, urgent?: boolean): void;
  takeFrom(): HTMLElement | null;
}

const Ctx = createContext<ComposerApi | null>(null);

export function useComposer(): ComposerApi {
  const c = useContext(Ctx);
  if (!c) throw new Error("useComposer needs a ComposerProvider above it");
  return c;
}

export function useOptionalComposer(): ComposerApi | null {
  return useContext(Ctx);
}

let rowSeq = 0;
const rid = () => `r${++rowSeq}`;

export function launchDone(x: LaunchResult): LaunchResult[] {
  return Array.isArray(x.launches) && x.launches.length
    ? x.launches.map((y) => ({ ...y, issue: x.issue, error: y.error || x.error }))
    : [x];
}

export function launchFailure(x: { issue: string; error?: string | null }): string {
  return `${x.issue}: ${String(x.error || "failed").replace(/\.$/, "")}`;
}

export function rowsOf(x: LaunchResult): OutRow[] {
  if (x.pending) return [{ k: "wait", id: rid(), issue: x.issue, resolve: String(x.resolve ?? ""), slot: Number(x.slot ?? 0) }];
  if (x.resolution === "clarify") return [{ k: "clarify", id: rid(), r: x }];
  return launchDone(x).map((y) => (y.ok ? { k: "good", id: rid(), r: y } : { k: "bad", id: rid(), text: `${launchFailure(y)}${y.card ? ` (card ${y.card})` : ""}` }));
}

export function launchSaid(results: readonly LaunchResult[]): { ok: string; bad: string } {
  const settled = results.filter((x) => !x.pending && x.resolution !== "clarify").flatMap(launchDone);
  const good = settled.filter((x) => x.ok);
  const bad = settled.filter((x) => !x.ok);
  const resolving = results.filter((x) => x.pending);
  const asked = results.filter((x) => x.resolution === "clarify");
  const ok = [
    good.length ? `Launched ${good.map((x) => x.label).join(", ")}.` : "",
    resolving.length ? `Resolving ${resolving.map((x) => x.issue).join(", ")} with the board model.` : "",
    ...asked.map((x) => `${x.issue}: ${x.question}`),
  ]
    .filter(Boolean)
    .join(" ");
  return { ok, bad: bad.length ? `Not launched: ${bad.map(launchFailure).join("; ")}.` : "" };
}

export function ComposerProvider({ children }: { children: ReactNode }) {
  const store = useBoardStore();
  const dict = useDictation();
  const { close: closeInspector } = useInspector();
  const auth = useBoard((s) => s.auth);
  const board = useBoard((s) => s.board);
  const [open, setOpen] = useState(false);
  const [mode, setModeState] = useState<ComposerMode>("launch");
  const [focus, setFocus] = useState({ n: 0, go: false });
  const [drafts, setDrafts] = useState<Drafts>({ launch: "", ask: "" });
  const [picks, setPicks] = useState<ReadonlyMap<string, string>>(new Map());
  const [rows, setRowsState] = useState<readonly OutRow[]>([]);
  const [said, setSaid] = useState<Said>({ text: "", urgent: false, n: 0 });
  const [unread, setUnread] = useState(false);
  const from = useRef<HTMLElement | null>(null);
  const gen = useRef(0);
  const polls = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const answered = useRef<Set<string> | null>(null);

  const announce = useCallback((text: string, urgent = false) => setSaid((s) => ({ text, urgent, n: s.n + 1 })), []);

  const opener = (el: HTMLElement | null | undefined) => {
    if (el !== undefined) return el;
    const a = document.activeElement;
    return a instanceof HTMLElement && a !== document.body ? a : null;
  };

  const setMode = useCallback(
    (m: ComposerMode) => {
      dict.stopIf((id) => id !== SLOTS[m] && (id === SLOTS.launch || id === SLOTS.ask));
      setModeState(m);
      if (m === "ask") setUnread(false);
      void dict.probe(false);
    },
    [dict],
  );

  const show = useCallback(
    (m: ComposerMode, el?: HTMLElement | null) => {
      if (!open) {
        from.current = opener(el);
        closeInspector(false);
      }
      setFocus((f) => ({ n: f.n + 1, go: false }));
      setOpen(true);
      setMode(m);
    },
    [open, closeInspector, setMode],
  );

  const close = useCallback(
    (focus = false) => {
      if (!open) return;
      dict.stopIf((id) => id === SLOTS.launch || id === SLOTS.ask);
      setOpen(false);
      const back = from.current;
      from.current = null;
      if (!focus) return;
      requestAnimationFrame(() => {
        if (back?.isConnected && !back.closest("[hidden]")) back.focus();
        else document.querySelector<HTMLElement>(`.top [data-composer="${mode}"]`)?.focus();
      });
    },
    [open, mode, dict],
  );

  const toggle = useCallback(
    (m: ComposerMode, el?: HTMLElement | null) => {
      if (open && mode === m) close(true);
      else show(m, el);
    },
    [open, mode, close, show],
  );

  const launchRef = useCallback(
    (ref: string, el?: HTMLElement | null) => {
      show("launch", el);
      setDrafts((d) => {
        if (launchEntries(d.launch).some((x) => refIdentity(x) === refIdentity(ref))) return d;
        const kept = d.launch.replace(/\s+$/, "");
        return { ...d, launch: kept ? `${kept}\n${ref}` : ref };
      });
      setFocus((f) => ({ n: f.n + 1, go: true }));
    },
    [show],
  );

  const rowsNow = useRef<readonly OutRow[]>([]);
  const put = useCallback((next: readonly OutRow[]) => {
    rowsNow.current = next;
    setRowsState(next);
  }, []);

  const stopPolls = useCallback(() => {
    for (const t of polls.current.values()) clearTimeout(t);
    polls.current.clear();
  }, []);

  const setRows = useCallback(
    (next: OutRow[]) => {
      gen.current += 1;
      stopPolls();
      put(next);
    },
    [stopPolls, put],
  );

  const sayLaunch = useCallback(
    (y: LaunchResult) => {
      if (y.pending) return;
      if (y.resolution === "clarify") return announce(`${y.issue}: ${y.question}`);
      const s = launchSaid([y]);
      if (s.ok) announce(s.ok);
      if (s.bad) announce(s.bad, true);
    },
    [announce],
  );

  const poll = useCallback(
    (id: string, mine: number) => {
      if (polls.current.has(id)) return;
      const tick = async () => {
        polls.current.delete(id);
        if (mine !== gen.current) return;
        let r: LaunchResults | null = null;
        try {
          r = await store.launchStatus(id);
        } catch {
          r = null;
        }
        if (mine !== gen.current) return;
        let waiting = false;
        const done: LaunchResult[] = [];
        const out: OutRow[] = [];
        for (const row of rowsNow.current) {
          if (row.k !== "wait" || row.resolve !== id) {
            out.push(row);
            continue;
          }
          const y = r?.results?.[row.slot];
          if (y && !y.pending) {
            const full = { ...y, issue: y.issue || row.issue };
            done.push(full);
            out.push(...rowsOf(full));
          } else {
            waiting = true;
            out.push(row);
          }
        }
        if (done.length) put(out);
        for (const y of done) sayLaunch(y);
        if (waiting) polls.current.set(id, setTimeout(tick, LAUNCH_POLL_MS));
      };
      polls.current.set(id, setTimeout(tick, LAUNCH_POLL_MS));
    },
    [store, put, sayLaunch],
  );

  const launched = useCallback(
    (r: LaunchResults) => {
      const unresolved = r.results.some((x) => !x.ok && x.resolution === "unresolved");
      setRows([{ k: "head", id: rid(), text: "Launch results" }, ...r.results.flatMap(rowsOf), ...(unresolved ? [{ k: "note" as const, id: rid(), text: LAUNCH_FORMS }] : [])]);
      const mine = gen.current;
      for (const id of new Set(r.results.filter((x) => x.pending && x.resolve).map((x) => String(x.resolve)))) poll(id, mine);
    },
    [setRows, poll],
  );

  const swapRow = useCallback(
    (id: string, r: LaunchResult) => {
      if (!rowsNow.current.some((row) => row.id === id)) return;
      put(rowsNow.current.flatMap((row) => (row.id === id ? rowsOf(r) : [row])));
      if (r.pending && r.resolve) poll(String(r.resolve), gen.current);
      sayLaunch(r);
    },
    [put, poll, sayLaunch],
  );

  const dropRow = useCallback((id: string) => put(rowsNow.current.filter((row) => row.id !== id)), [put]);

  useEffect(() => () => stopPolls(), [stopPolls]);

  const models = useBoard((s) => s.models.data);
  const watching = useMemo(() => watchReserves(models), [models]);
  useEffect(() => {
    if (!watching || auth) return;
    const t = setInterval(() => {
      if (document.visibilityState === "hidden" || store.getState().models.loading) return;
      void store.refreshModels();
    }, RESERVE_POLL_MS);
    return () => clearInterval(t);
  }, [watching, auth, store]);

  useEffect(() => {
    if (auth) {
      setOpen(false);
      stopPolls();
    }
  }, [auth, stopPolls]);

  const asks: Ask[] = useMemo(() => asksOf(board?.asks), [board?.asks]);
  useEffect(() => {
    if (!board) return;
    const first = answered.current === null;
    const seen = (answered.current ??= new Set());
    for (const a of asks) {
      if (a.status !== "answered" || !a.answer || seen.has(a.id)) continue;
      seen.add(a.id);
      if (!first) {
        announce(`Answer to "${a.question}": ${plain(untok(a.answer)).slice(0, 300)}`);
        if (!(open && mode === "ask")) setUnread(true);
      }
    }
  }, [asks, board, announce, open, mode]);

  const api = useMemo<ComposerApi>(
    () => ({
      open,
      mode,
      unread,
      focus,
      drafts,
      picks,
      rows,
      said,
      show,
      toggle,
      close,
      setMode,
      launchRef,
      setDraft: (m, text) => setDrafts((d) => ({ ...d, [m]: text })),
      setPick: (ref, project) =>
        setPicks((p) => {
          const next = new Map(p);
          if (project) next.set(ref, project);
          else next.delete(ref);
          return next;
        }),
      clearPicks: () => setPicks(new Map()),
      replacePicks: (next) => setPicks(new Map(next)),
      setRows,
      swapRow,
      dropRow,
      launched,
      announce,
      takeFrom: () => from.current,
    }),
    [open, mode, unread, focus, drafts, picks, rows, said, show, toggle, close, setMode, launchRef, setRows, swapRow, dropRow, launched, announce],
  );

  return <Ctx.Provider value={api}>{children}</Ctx.Provider>;
}

export function launchPayload(issues: readonly string[], picks: ReadonlyMap<string, string>): LaunchItem[] {
  return issues.map((ref) => {
    const project = picks.get(ref);
    const issue = launchRef(ref);
    return project ? { issue, project } : issue;
  });
}

export function hasNonGithub(issues: readonly string[]): boolean {
  return issues.some((ref) => {
    const p = parseIssueRef(ref);
    return !!p && p.tracker !== "github";
  });
}
