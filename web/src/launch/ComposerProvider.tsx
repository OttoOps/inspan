import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { LaunchItem, LaunchModel, LaunchResult, LaunchResults, ModelChoice, ModelOverrides, ModelsView } from "../api/board";
import { asksOf, type Ask } from "../panes/activity";
import { useInspector } from "../panes/inspect";
import { plain } from "../panes/needs";
import { useBoard, useBoardStore } from "../store/react";
import { useDictation } from "../voice/Voice";
import { NO_ONCE, type LaunchRole, type OncePair } from "./badges";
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
  | { k: "wait"; id: string; issue: string; resolve: string; slot: number; models: ModelOverrides | null; at: string }
  | { k: "clarify"; id: string; r: LaunchResult; models: ModelOverrides | null; at: string }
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
  once: OncePair;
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
  setOnce(role: LaunchRole, m: LaunchModel): void;
  resetOnce(role?: LaunchRole): void;
  failed(text: string): void;
  swapRow(id: string, r: LaunchResult): void;
  dropRow(id: string): void;
  launched(r: LaunchResults, models?: ModelOverrides | null, sent?: Date): void;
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

export const unconfirmed = (x: { pending?: boolean | null; resolve?: string | null }) => !!x.pending && !x.resolve;

export function unconfirmedText(x: { issue: string; label?: string | null; error?: string | null }): string {
  return `${x.label || x.issue}: ${String(x.error || "T3 has not confirmed the launch yet").replace(/\.$/, "")}`;
}

export function launchDone(x: LaunchResult): LaunchResult[] {
  return Array.isArray(x.launches) && x.launches.length
    ? x.launches.map((y) => ({ ...y, issue: x.issue, error: y.error || x.error }))
    : [x];
}

export function launchFailure(x: { issue: string; error?: string | null }): string {
  return `${x.issue}: ${String(x.error || "failed").replace(/\.$/, "")}`;
}

const sidFor = (x: { resolve?: string | null; slot?: number | null }) => (x.resolve && x.slot != null ? `${x.resolve}\u0000${x.slot}` : null);

const sidOf = (row: OutRow) => (row.k === "wait" ? sidFor(row) : row.k === "clarify" ? sidFor(row.r) : null);

const SENT_AT = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit", second: "2-digit" });

function oneEach(rows: readonly OutRow[]): OutRow[] {
  const seen = new Set<string>();
  return rows.filter((row) => {
    const s = sidOf(row);
    if (s === null) return true;
    if (seen.has(s)) return false;
    seen.add(s);
    return true;
  });
}

function tidyRows(rows: readonly OutRow[]): OutRow[] {
  return rows.filter((row, i) => row.k !== "head" || (i + 1 < rows.length && rows[i + 1]!.k !== "head"));
}

function nextLaunchRows(prev: readonly OutRow[], fresh: readonly OutRow[]): OutRow[] {
  return [{ k: "head", id: rid(), text: "Launch results" }, ...fresh, { k: "head", id: rid(), text: "Earlier launches" }, ...prev.filter((row) => row.k === "wait" || row.k === "clarify")];
}

export function rowsOf(x: LaunchResult, models: ModelOverrides | null = null, at = ""): OutRow[] {
  if (unconfirmed(x)) return [{ k: "note", id: rid(), text: unconfirmedText(x) }];
  if (x.pending) return [{ k: "wait", id: rid(), issue: x.issue, resolve: String(x.resolve), slot: Number(x.slot ?? 0), models, at }];
  if (x.resolution === "clarify") return [{ k: "clarify", id: rid(), r: x, models, at }];
  return launchDone(x).map((y): OutRow => {
    if (y.ok) return { k: "good", id: rid(), r: y };
    if (y.pending) return { k: "note", id: rid(), text: unconfirmedText({ ...y, issue: y.label || x.issue }) };
    return { k: "bad", id: rid(), text: `${launchFailure(y)}${y.card ? ` (card ${y.card})` : ""}` };
  });
}

export function launchSaid(results: readonly LaunchResult[]): { ok: string; bad: string } {
  const settled = results.filter((x) => !x.pending && x.resolution !== "clarify").flatMap(launchDone);
  const good = settled.filter((x) => x.ok);
  const sent = [...results.filter(unconfirmed), ...settled.filter((x) => !x.ok && x.pending)];
  const bad = settled.filter((x) => !x.ok && !x.pending);
  const resolving = results.filter((x) => x.pending && x.resolve);
  const asked = results.filter((x) => x.resolution === "clarify");
  const ok = [
    good.length ? `Launched ${good.map((x) => x.label).join(", ")}.` : "",
    ...good
      .filter((x) => x.epicRun?.unread?.trim())
      .map((x) => `${x.label || x.issue} launched as a plain ticket: ${x.epicRun!.unread!.trim().replace(/\.+$/, "")}.`),
    ...good
      .filter((x) => x.issueStatus?.set === false && (x.issueStatus.reason === "openPr" || x.issueStatus.reason === "deferred"))
      .map((x) => `${x.label || x.issue} kept its Status (${x.issueStatus!.reason === "openPr" ? "existing open PR found" : "open PR check deferred"}).`),
    ...sent.map((x) => `${unconfirmedText(x)}.`),
    resolving.length ? `Resolving ${resolving.map((x) => x.issue).join(", ")} with the board model.` : "",
    ...asked.map((x) => `${x.issue}: ${plain(x.question ?? "")}`),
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
  const [once, setOnceState] = useState<OncePair>(NO_ONCE);
  const [rows, setRowsState] = useState<readonly OutRow[]>([]);
  const [said, setSaid] = useState<Said>({ text: "", urgent: false, n: 0 });
  const [unread, setUnread] = useState(false);
  const from = useRef<HTMLElement | null>(null);
  const goingBack = useRef<{ to: HTMLElement | null; mode: ComposerMode } | null>(null);
  const gen = useRef(0);
  const polls = useRef(new Map<string, { t: ReturnType<typeof setTimeout> | null }>());
  const answered = useRef<Set<string> | null>(null);
  const closed = useRef(new Set<string>());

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
      goingBack.current = focus ? { to: from.current, mode } : null;
      from.current = null;
    },
    [open, mode, dict],
  );

  useLayoutEffect(() => {
    const back = goingBack.current;
    if (open || !back) return;
    goingBack.current = null;
    if (back.to?.isConnected && !back.to.closest("[hidden], [inert]")) back.to.focus();
    else document.querySelector<HTMLElement>(`.top [data-composer="${back.mode}"]`)?.focus();
  }, [open]);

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
    const rows = tidyRows(oneEach(next));
    rowsNow.current = rows;
    setRowsState(rows);
    for (const [id, p] of polls.current) {
      if (p.t === null || rows.some((row) => row.k === "wait" && row.resolve === id)) continue;
      clearTimeout(p.t);
      polls.current.delete(id);
    }
  }, []);

  const stopPolls = useCallback(() => {
    gen.current += 1;
    for (const p of polls.current.values()) clearTimeout(p.t ?? undefined);
    polls.current.clear();
  }, []);

  const sayLaunch = useCallback(
    (y: LaunchResult) => {
      if (y.pending && !unconfirmed(y)) return;
      if (y.resolution === "clarify") return announce(`${y.issue}: ${plain(y.question ?? "")}`);
      const s = launchSaid([y]);
      if (s.ok) announce(s.ok);
      if (s.bad) announce(s.bad, true);
    },
    [announce],
  );

  const poll = useCallback(
    (id: string, mine: number) => {
      if (polls.current.has(id)) return;
      const me: { t: ReturnType<typeof setTimeout> | null } = { t: null };
      polls.current.set(id, me);
      const live = () => mine === gen.current && polls.current.get(id) === me;
      const tick = async () => {
        me.t = null;
        if (!live()) return;
        let r: LaunchResults | null = null;
        try {
          r = await store.launchStatus(id);
        } catch {
          r = null;
        }
        if (!live()) return;
        let waiting = false;
        let gone = false;
        const done: LaunchResult[] = [];
        const moved = new Set<string>();
        const out: OutRow[] = [];
        const asked = new Set(rowsNow.current.flatMap((row) => (row.k === "clarify" && sidOf(row) ? [sidOf(row)] : [])));
        for (const row of rowsNow.current) {
          if (row.k !== "wait" || row.resolve !== id) {
            out.push(row);
            continue;
          }
          const y = r?.results?.[row.slot];
          if (y && (!y.pending || unconfirmed(y))) {
            const full = { ...y, issue: y.issue || row.issue };
            const s = sidFor(full);
            if (s && (closed.current.has(s) || (full.resolution === "clarify" && asked.has(s)))) {
              gone = true;
              continue;
            }
            if (s && full.resolution !== "clarify") closed.current.add(s);
            done.push(full);
            out.push(...rowsOf(full, row.models, row.at));
          } else if (y?.resolve && String(y.resolve) !== id) {
            const to = { ...row, resolve: String(y.resolve) };
            gone = true;
            if (closed.current.has(sidOf(to)!) || asked.has(sidOf(to))) continue;
            moved.add(to.resolve);
            out.push(to);
          } else {
            waiting = true;
            out.push(row);
          }
        }
        if (done.length || moved.size || gone) put(out);
        for (const y of done) sayLaunch(y);
        for (const next of moved) poll(next, gen.current);
        if (waiting) me.t = setTimeout(tick, LAUNCH_POLL_MS);
        else polls.current.delete(id);
      };
      me.t = setTimeout(tick, LAUNCH_POLL_MS);
    },
    [store, put, sayLaunch],
  );

  const launched = useCallback(
    (r: LaunchResults, models: ModelOverrides | null = null, sent = new Date()) => {
      const unresolved = r.results.some((x) => !x.ok && x.resolution === "unresolved");
      const at = SENT_AT.format(sent);
      const prev = rowsNow.current;
      const open = new Map(prev.flatMap((p) => ((p.k === "clarify" || p.k === "wait") && sidOf(p) ? [[sidOf(p), p] as const] : [])));
      const fresh = r.results.flatMap((x) => {
        const s = sidFor(x);
        if (s && !x.pending && x.resolution !== "clarify") closed.current.add(s);
        else if (s) closed.current.delete(s);
        const old = s ? open.get(s) : undefined;
        if (old?.k === "clarify" || (old?.k === "wait" && x.pending)) return [old];
        return rowsOf(x, old?.models ?? models, old?.at ?? at);
      });
      const taken = new Set(r.results.map(sidFor));
      const kept = prev.filter((p) => !fresh.includes(p) && !(p.k === "wait" && taken.has(sidOf(p))));
      put(nextLaunchRows(kept, [...fresh, ...(unresolved ? [{ k: "note" as const, id: rid(), text: LAUNCH_FORMS }] : [])]));
      for (const id of new Set(rowsNow.current.flatMap((row) => (row.k === "wait" ? [row.resolve] : [])))) poll(id, gen.current);
    },
    [put, poll],
  );

  const failed = useCallback((text: string) => put(nextLaunchRows(rowsNow.current, [{ k: "bad", id: rid(), text }])), [put]);

  const swapRow = useCallback(
    (id: string, r: LaunchResult) => {
      const was = rowsNow.current.find((row) => row.id === id);
      if (!was) return;
      const open = was.k === "wait" || was.k === "clarify" ? was : null;
      if (sidOf(was)) closed.current.add(sidOf(was)!);
      put(rowsNow.current.flatMap((row) => (row.id === id ? rowsOf(r, open?.models ?? null, open?.at) : [row])));
      if (r.pending && r.resolve) poll(String(r.resolve), gen.current);
      sayLaunch(r);
    },
    [put, poll, sayLaunch],
  );

  const dropRow = useCallback(
    (id: string) => {
      const was = rowsNow.current.find((row) => row.id === id);
      if (was && sidOf(was)) closed.current.add(sidOf(was)!);
      put(rowsNow.current.filter((row) => row.id !== id));
    },
    [put],
  );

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

  useEffect(() => {
    if (!open) setOnceState(NO_ONCE);
  }, [open]);

  const asks: Ask[] = useMemo(() => asksOf(board?.asks), [board?.asks]);
  useEffect(() => {
    if (!board) return;
    const first = answered.current === null;
    const seen = (answered.current ??= new Set());
    for (const a of asks) {
      if (a.status !== "answered" || !a.answer || seen.has(a.id)) continue;
      seen.add(a.id);
      if (!first) {
        announce(`Answer to "${plain(a.question)}": ${plain(a.answer).slice(0, 300)}`);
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
      once,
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
      setOnce: (role, m) => setOnceState((p) => ({ ...p, [role]: m })),
      resetOnce: (role) => setOnceState((p) => (role ? { ...p, [role]: NO_ONCE[role] } : NO_ONCE)),
      failed,
      swapRow,
      dropRow,
      launched,
      announce,
      takeFrom: () => from.current,
    }),
    [open, mode, unread, focus, drafts, picks, once, rows, said, show, toggle, close, setMode, launchRef, failed, swapRow, dropRow, launched, announce],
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
