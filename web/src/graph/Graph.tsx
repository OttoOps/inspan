import { Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import type { SyncReply } from "../api/board";
import type { GraphEdge } from "../api/generated/GraphEdge";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { ctxOf, graphState, graphTarget, graphTicket, isPendingNode, pendingTicket, type Ctx } from "../inspector/model";
import type { PaneSummary } from "../layout/registry";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { isInspected, useInspector } from "../panes/inspect";
import { Mark } from "../panes/Mark";
import { CardGo } from "../panes/RefChip";
import { usePaneMemory } from "../panes/memory";
import { age, refKey, safeUrl } from "../panes/needs";
import { edgeLabel, triageOf, triageRunning } from "../panes/queue";
import { focusFirst } from "../panes/focusBack";
import { TriageBox } from "../panes/Triage";
import { titleOf } from "../panes/tickets";
import { useDispatch } from "../panes/useDispatch";
import { useShortcutsOn } from "../shell/shortcuts";
import { stamp } from "../shell/time";
import { useRowMenu, type MenuItem, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { activeTriage } from "../store/store";
import { CONFIRM_KEY, FIELD_KEY, useEdits, type FieldAsk, type PendingConfirm } from "./edits";
import { GEO, graphLayout, RUN_BTN_W, type Layout } from "./layout";
import {
  asNode,
  bodyEdges,
  edgeActs,
  edgeMarker,
  edgeRowKey,
  edgeTooltip,
  edgeTuple,
  epicRef,
  graphData,
  graphNote,
  graphSig,
  LANE_WORDS,
  laneRunnable,
  linkWord,
  markGraph,
  openBlockers,
  optedOut,
  readAdvisory,
  refOf,
  saveAdvisory,
  warnHead,
  type Advisory,
  type GNode,
  type GraphData,
} from "./model";
import { GraphZoom, tileSel, xnodeSel, ZoomBar, zoomFocus } from "./GraphZoom";
import { useOpenRun } from "./RunDialog";
import { useTraceAsk } from "./trace";
import { readZoomPref, saveZoomPref, zoomLead, zoomModel, zoomModeOf, zoomName, zoomTop, type ZoomPref, type ZoomState } from "./zoom";
import "./graph.css";
import { useOptionalComposer } from "../launch/ComposerProvider";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const MARKERS = ["base", "body", "git", "code", "up", "down"] as const;
const STEP: Readonly<Record<string, number>> = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, Home: -1e9, End: 1e9 };
const ZOOM0: Omit<ZoomState, "pref"> = { view: null, open: null, trace: null };

function phaseOf(n: GNode): string[] {
  const phase: string[] = [];
  if (isPendingNode(asNode(n))) {
    const s = n.ticket?.status || "launching";
    if (/run|launch/.test(s)) phase.push("running");
  }
  if (n.ready) phase.push("ready");
  if (n.external) phase.push("external");
  if (n.flowList === "blocked") phase.push("blocked");
  if (n.state === "closed") phase.push("done");
  return phase;
}

function nodeHit(n: GNode, ctx: Ctx, filter: BoardFilter): boolean {
  const t = graphTicket(asNode(n), ctx) ?? pendingTicket(asNode(n), ctx);
  const extra = [n.id, n.track, n.milestone?.title ?? null];
  if (t) return filter.ticketWith(t, [n.label, n.title, n.repo, ...extra]);
  return filter.flowIssue({ repo: n.repo, label: n.label, title: n.title, extra }, phaseOf(n));
}

function useGraphModel() {
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const now = useNow(AGE_TICK_MS);
  const view = useDispatch(now);
  const snap = useBoard((s) => s.flow);
  const filter = useBoardFilter();
  const failed = !!snap.error;
  const tickets = view?.d.tickets;
  const data = useMemo(() => graphData(snap.data, tickets ?? [], failed), [snap.data, tickets, failed]);
  const ctx = useMemo(() => (view ? ctxOf(view.board, view.fx, view.d, now) : null), [view, now]);
  const hits = useMemo(() => (ctx && filter.on ? new Set(data.nodes.filter((n) => nodeHit(n, ctx, filter)).map((n) => n.id)) : null), [ctx, data, filter]);
  return { board: view?.board ?? null, snap, data, ctx, hits, filter, now };
}

function freshText(v: { stale?: boolean | null; syncedAt?: string | null } | null, failed: boolean, now: number): string {
  if (!v || !(v.stale || failed)) return "";
  return `GitHub sync ${v.syncedAt ? `${age(v.syncedAt, now)} ago` : "stale"}`;
}

export function useGraphSummary(): PaneSummary {
  const { board, snap, data, hits, filter, now } = useGraphModel();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    const total = data.nodes.length;
    const fresh = freshText(snap.data, !!snap.error, now);
    const at = fresh ? snap.data?.syncedAt : null;
    const title = at ? `Last GitHub sync ${stamp(at) ?? at}. Live ticket state is current.` : undefined;
    return { count: total ? filter.count(hits ? hits.size : total, total) : null, text: fresh || (data.mode === "flow" ? "" : "Open tickets"), urgency: null, title };
  }, [board, data, hits, filter, snap, now]);
}

function Legend({ adv, onToggle }: { adv: Advisory; onToggle: (k: keyof Advisory) => void }) {
  const key = (cls: string, w: string, text: string) => (
    <span className="gkey">
      <svg viewBox="0 0 22 8" aria-hidden="true">
        <path className={cls} d="M1 4h20" strokeWidth={w} />
      </svg>
      {text}
    </span>
  );
  const toggle = (k: keyof Advisory, cls: string, text: string, tip: string) => (
    <button type="button" className="gkey gtoggle" aria-pressed={adv[k]} title={tip} onClick={() => onToggle(k)}>
      <svg viewBox="0 0 22 8" aria-hidden="true">
        <path className={cls} d="M1 4h20" strokeWidth="1.75" />
      </svg>
      {text}
    </button>
  );
  return (
    <>
      {key("k-up", "2.5", "blocks it")}
      {key("k-down", "2.5", "it unlocks")}
      {key("k-par", "1.5", "parent")}
      {key("k-body", "1.5", "from body")}
      {key("k-stack", "2", "PR stack")}
      {toggle("fileConflict", "k-conflict", "file conflict", "Show every file conflict, not only the traced issue's")}
      {toggle("codeDep", "k-codedep", "code dep", "Show every code dep, not only the traced issue's")}
    </>
  );
}

function syncSummary(res: SyncReply): { text: string; bad: boolean } {
  const bad = !res.ok || !!res.refreshError;
  const synced = res.synced ?? 0;
  const already = res.alreadyLinked ?? 0;
  const failed = res.failed ?? 0;
  const total = res.total ?? 0;
  const links = (n: number) => `${n} parsed ${n === 1 ? "link" : "links"}`;
  if (!bad) {
    if (synced && already) return { text: `Synced ${links(synced)} to GitHub (${already} already linked).`, bad };
    if (synced) return { text: `Synced ${links(synced)} to GitHub.`, bad };
    if (already) return { text: `All ${already} parsed ${already === 1 ? "link was" : "links were"} already linked on GitHub.`, bad };
    return { text: "No parsed links needed syncing.", bad };
  }
  if (res.refreshError && !failed) return { text: `Synced ${links(synced)}, but refreshing the graph failed.`, bad };
  const parts = [synced ? `synced ${synced}` : "", already ? `${already} already linked` : "", failed ? `${failed} failed` : ""].filter(Boolean);
  return { text: total ? `Sync finished (${parts.join(", ")} of ${total}).` : "Sync finished with errors.", bad };
}

type SyncShown = { res: SyncReply } | { err: string };

function SyncResult({ shown, label, onClose }: { shown: SyncShown; label: (id: string) => string; onClose: () => void }) {
  if ("err" in shown) {
    return (
      <div className="gsync-res" data-tone="err" role="status">
        <div className="gsync-head">
          <span className="gsync-msg">{`Could not sync parsed links: ${shown.err}`}</span>
          <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    );
  }
  const { res } = shown;
  const s = syncSummary(res);
  const errs = res.errors ?? [];
  return (
    <div className="gsync-res" data-tone={s.bad ? "err" : "ok"} role="status">
      <div className="gsync-head">
        <span className="gsync-msg">{s.text}</span>
        <button type="button" className="ni-btn" data-quiet="" onClick={onClose}>
          Close
        </button>
      </div>
      {errs.length || res.refreshError ? (
        <ul>
          {errs.map((e, i) => {
            const tags = [e.permission ? "permission" : "", e.conflict ? (e.existingParent ? `parent conflict, existing parent ${label(e.existingParent)}` : "parent conflict") : ""].filter(Boolean);
            const rel = e.kind === "parent" ? `parent ${label(e.to)}` : `blocked by ${label(e.to)}`;
            return <li key={i} data-kind={e.kind ?? ""}>{`${label(e.from)} -> ${rel}${tags.length ? ` (${tags.join("; ")})` : ""}: ${e.message}`}</li>;
          })}
          {res.refreshError ? <li data-kind="refresh">{`Graph refresh failed: ${res.refreshError}`}</li> : null}
        </ul>
      ) : null}
    </div>
  );
}

interface Frame {
  sig: string;
  lay: Layout;
  wide: number;
  edges: GraphEdge[];
  mode: GraphData["mode"];
  edits: number;
}

export function GraphPane() {
  const store = useBoardStore();
  const { board, snap, data, ctx, hits } = useGraphModel();
  const { current, inspect } = useInspector();
  const openRun = useOpenRun();
  const launchRef = useOptionalComposer()?.launchRef;
  const edits = useEdits();
  const keysOn = useShortcutsOn();
  const raw = useId();
  const uid = `g${raw.replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const noteId = `${uid}-note`;
  const [adv, setAdv] = useState<Advisory>(readAdvisory);
  const [pin, setPin] = usePaneMemory<string | null>("graph:pin", null);
  const [active, setActive] = usePaneMemory<string | null>("graph:active", null);
  const [traceAsk, setTraceAsk] = useTraceAsk();
  const [, setField] = usePaneMemory<FieldAsk | null>(FIELD_KEY, null);
  const [, setConfirm] = usePaneMemory<PendingConfirm | null>(CONFIRM_KEY, null);
  const [hover, setHover] = useState<string | null>(null);
  const [focus, setFocus] = useState<string | null>(null);
  const [lead, setLead] = useState<"hover" | "focus" | null>(null);
  const [pointer, setPointer] = useState(false);
  const [said, setSaid] = useState("");
  const [syncing, setSyncing] = useState<number | null>(null);
  const [syncShown, setSyncShown] = usePaneMemory<SyncShown | null>("graph:sync", null);
  const [starting, setStarting] = useState(false);
  const [startErr, setStartErr] = useState<string | null>(null);
  const syncBtn = useRef<HTMLButtonElement>(null);
  const triageBtn = useRef<HTMLButtonElement>(null);
  const [width, setWidth] = useState(0);
  const triageRaw = useBoard(activeTriage);
  const flowEdits = useBoard((s) => s.flowEdits);
  const triage = useMemo(() => triageOf(triageRaw), [triageRaw]);
  const box = useRef<HTMLDivElement>(null);
  const btns = useRef(new Map<string, HTMLButtonElement>());
  const frame = useRef<Frame | null>(null);
  const paneEl = useRef<HTMLDivElement>(null);
  const zwant = useRef<string | null>(null);
  const cardGo = useContext(CardGo);
  const [zpref, setZpref] = useState<ZoomPref>(readZoomPref);
  const [zs, setZs] = usePaneMemory<Omit<ZoomState, "pref">>("graph:zoom", ZOOM0);

  const nodes = useMemo(() => new Map(data.nodes.map((n) => [n.id, n])), [data]);
  const v = snap.data;
  const runOn = !!v?.enabled && data.mode === "flow";
  const label = useCallback((id: string) => nodes.get(id)?.label || edgeLabel(v, id), [nodes, v]);

  const lay = useMemo(() => graphLayout(data.nodes, data.edges), [data]);
  const wide = Math.max(lay.width, width);
  const sig = useMemo(() => graphSig(data.mode, runOn, lay, wide, data.edges), [data, runOn, lay, wide]);
  const holding = pointer || (focus !== null && nodes.has(focus));
  if (!frame.current || !holding || frame.current.sig === sig || frame.current.edits !== flowEdits) frame.current = { sig, lay, wide, edges: data.edges, mode: data.mode, edits: flowEdits };
  const shown = frame.current;

  const hot = (lead === "focus" && focus) || hover || focus || (pin && nodes.has(pin) ? pin : null);
  const marks = useMemo(() => markGraph(hot, nodes, shown.edges, adv), [hot, nodes, shown.edges, adv]);
  const order = shown.lay.seq.filter((id) => nodes.has(id));
  const rover = active && order.includes(active) ? active : (order[0] ?? null);

  const zm = useMemo(() => (ctx ? zoomModel(data, ctx) : null), [data, ctx]);
  const zmode = zoomModeOf(zm, { pref: zpref, ...zs });
  const zoomed = !!zm && zmode !== "all";
  const ztop = useMemo(() => (zm && ctx ? zoomTop(zm, ctx) : null), [zm, ctx]);
  const zopen = zm && zmode === "expanded" ? (zm.groups.find((g) => g.id === zs.open) ?? null) : null;
  const zlead = zopen && ctx ? zoomLead(zopen, ztop, zs.trace, ctx) : null;

  useLayoutEffect(() => {
    const sel = zwant.current;
    if (!sel) return;
    zwant.current = null;
    zoomFocus(paneEl.current, sel);
  });

  const drawn = data.nodes.length > 0;
  useEffect(() => {
    if (!drawn) setPointer(false);
  }, [drawn]);

  useEffect(() => {
    if (focus === null || nodes.has(focus)) return;
    setFocus(null);
    if (document.activeElement === document.body) box.current?.focus({ preventScroll: true });
  }, [focus, nodes]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setWidth(el.clientWidth || 0);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [data.nodes.length > 0 && !zoomed]);

  const focusNode = useCallback(
    (id: string) => {
      const b = btns.current.get(id);
      if (!b?.isConnected) return false;
      setActive(id);
      b.focus();
      b.scrollIntoView?.({ block: "nearest", inline: "nearest" });
      return true;
    },
    [setActive],
  );

  useEffect(() => {
    if (!traceAsk) return;
    const id = [...nodes.keys()].find((k) => k.toLowerCase() === traceAsk.id.toLowerCase());
    if (!id && !snap.data && !snap.error) return;
    setTraceAsk(null);
    if (!id) return setSaid(`${label(traceAsk.id)} is not drawn in the graph.`);
    const home = zoomed ? zm?.owner.get(refKey(id)) : undefined;
    if (home) {
      setZs({ view: zs.view, open: home, trace: id });
      zwant.current = xnodeSel(id);
      return;
    }
    if (zoomed) setZs({ view: "all", open: null, trace: null });
    setPin(id);
    requestAnimationFrame(() => {
      if (!focusNode(id)) setSaid(`${label(id)} is not drawn in the graph.`);
    });
  }, [traceAsk, nodes, snap.data, snap.error, setTraceAsk, setPin, focusNode, label, zoomed, zm, zs.view, setZs]);

  const toggleAdv = (k: keyof Advisory) =>
    setAdv((a) => {
      const next = { ...a, [k]: !a[k] };
      saveAdvisory(next);
      return next;
    });

  const open = useCallback(
    (id: string, el: HTMLElement | null) => {
      const n = nodes.get(id);
      if (!n || !ctx) return setSaid("This issue is no longer in the graph.");
      setActive(id);
      setPin(id);
      inspect(graphTarget(asNode(n), ctx), el);
    },
    [nodes, ctx, inspect, setActive, setPin],
  );

  const editField = useCallback(
    (id: string, el: HTMLElement | null, field: FieldAsk["field"]) => {
      open(id, el);
      setField({ nodeId: id, field });
    },
    [open, setField],
  );

  const go = useCallback((id: string) => focusNode(id) || setSaid(`${label(id)} is not drawn in the graph.`), [focusNode, label]);

  const copy = useCallback((text: string, what: string) => {
    const fail = () => setSaid(`Could not copy ${what}. It is ${text}.`);
    try {
      navigator.clipboard.writeText(text).then(() => setSaid(`Copied ${what}.`), fail);
    } catch {
      fail();
    }
  }, []);

  const edgeMenu = useCallback(
    (e: GraphEdge, from: HTMLElement | null): MenuSpec => {
      const key = edgeRowKey(e);
      const live = (id: string) => !!nodes.get(id)?.ticket;
      const acts = key ? edgeActs(edgeTuple(e.from, key, e.to, live), e.source || "github", label(e.to), label) : [];
      return {
        label: `${edgeTooltip(e)}, ${label(e.from)} to ${label(e.to)}`,
        items: [
          ...acts.map(
            (a): MenuItem => ({
              id: `act:${a.act}`,
              label: a.title,
              name: a.aria,
              disabled: edits.busy,
              run: () => {
                if (a.review) {
                  open(e.from, btns.current.get(e.from) ?? from);
                  setConfirm({ nodeId: e.from, from: a.tup.from, to: a.tup.to });
                  return;
                }
                void edits.edge(e.from, { action: a.act, from: a.tup.from, to: a.tup.to, kind: a.tup.kind }).then((r) => r.said && setSaid(r.said));
              },
            }),
          ),
          "sep",
          ...[...new Set([e.from, e.to])].map((id): MenuItem => ({ id: `go:${id}`, label: `Go to ${label(id)}`, run: () => go(id) })),
        ],
      };
    },
    [nodes, label, edits, open, setConfirm, go],
  );

  const laneMenu = useCallback(
    (i: number, from: HTMLElement | null): MenuSpec | null => {
      const l = shown.lay.lanes[i];
      if (!l) return null;
      const first = shown.lay.seq.find((id) => shown.lay.pos.get(id)?.lane === i && nodes.has(id));
      return {
        label: `Lane ${l.name}`,
        items: [
          laneRunnable(shown.lay, i, nodes, runOn) ? { id: "run", label: "Launch lane…", name: `Launch lane ${l.name} as a flow run`, run: () => openRun({ kind: "lane", lane: l.name }, from) } : null,
          "sep",
          first ? { id: "first", label: "Go to first issue", run: () => go(first) } : null,
          { id: "copy", label: "Copy lane name", run: () => copy(l.name, `lane name ${l.name}`) },
        ],
      };
    },
    [shown.lay, nodes, runOn, openRun, go, copy],
  );

  const nodeMenu = useCallback(
    (id: string, el: HTMLElement): MenuSpec | null => {
      const n = nodes.get(id);
      if (!n) return null;
      const name = n.label || n.id;
      const ref = refOf(n);
      const edit = data.mode === "flow" && !!ref;
      const u = safeUrl(n.url);
      const th = safeUrl(n.ticket?.link);
      const lane = shown.lay.pos.get(id)?.lane ?? -1;
      const links = shown.edges.filter((e, ei) => (e.from === id || e.to === id) && !!shown.lay.routes[ei]);
      const ep = epicRef(n, nodes, runOn);
      const l = shown.lay.lanes[lane];
      return {
        label: `Actions for ${name}`,
        items: [
          { id: "inspect", label: "Inspect", run: () => open(id, el) },
          u ? { id: "github", label: "Open on GitHub", href: u, name: `Open issue ${name} on GitHub` } : null,
          th ? { id: "thread", label: "Open T3 thread", href: th, thread: true, name: `Open the T3 thread for ${name}` } : null,
          launchRef && ref && !n.ticket && n.state !== "closed" ? { id: "launch", label: "Launch…", name: `Launch a ticket for ${name}`, run: () => launchRef(ref, el) } : null,
          ep ? { id: "epic", label: "Launch epic…", name: `Launch epic ${name} as a flow run`, run: () => openRun({ kind: "epic", epic: ep }, el) } : null,
          "sep",
          edit ? { id: "blocker", label: "Add blocker…", run: () => editField(id, el, "blocker") } : null,
          edit ? { id: "parent", label: "Set parent…", run: () => editField(id, el, "parent") } : null,
          edit ? { id: "track", label: "Set track…", run: () => editField(id, el, "track") } : null,
          edit ? { id: "priority", label: "Set priority…", run: () => editField(id, el, "priority") } : null,
          "sep",
          ref ? { id: "copy", label: "Copy reference", run: () => copy(ref, ref) } : null,
          "sep",
          ...links.map((e, k): MenuItem => ({ id: `link:${k}:${e.kind}:${e.from}:${e.to}`, label: `${linkWord(e, id, label)}…`, menu: () => edgeMenu(e, el) })),
          l ? { id: "lane", label: `Lane ${l.name}…`, menu: () => laneMenu(lane, el) } : null,
        ],
      };
    },
    [nodes, data.mode, shown, runOn, open, openRun, launchRef, editField, copy, label, edgeMenu, laneMenu],
  );

  const build = useCallback(
    (row: HTMLElement): MenuSpec | null => {
      if (row.classList.contains("gnode") || row.classList.contains("xnode")) return row.dataset.id ? nodeMenu(row.dataset.id, row) : null;
      if (row.classList.contains("geh")) {
        const e = shown.edges[Number(row.getAttribute("data-ei"))];
        return e ? edgeMenu(e, row) : null;
      }
      if (row.classList.contains("glt")) return laneMenu(Number(row.getAttribute("data-lane")), row);
      return null;
    },
    [nodeMenu, edgeMenu, laneMenu, shown.edges],
  );
  const [menuOn, menu] = useRowMenu(".gnode, .xnode, .geh, .glt", build);

  if (!board || !ctx) return <p className="pane-note">Loading the board.</p>;

  const nodeOfEvent = (t: EventTarget | null) => (t instanceof Element ? t.closest<HTMLElement>(".gnode") : null);

  const onClick = (e: MouseEvent<HTMLDivElement>) => {
    const t = e.target instanceof Element ? e.target : null;
    const run = t?.closest<HTMLElement>(".glrun");
    const l = run ? shown.lay.lanes[Number(run.dataset.lane)] : undefined;
    if (run && l) return openRun({ kind: "lane", lane: l.name }, run);
    const b = nodeOfEvent(t);
    if (b?.dataset.id) open(b.dataset.id, b);
  };
  const onOver = (e: PointerEvent<HTMLDivElement>) => {
    const id = nodeOfEvent(e.target)?.dataset.id ?? null;
    if (id !== hover) {
      setHover(id);
      if (id) setLead("hover");
    }
  };
  const onFocus = (e: FocusEvent<HTMLDivElement>) => {
    const id = nodeOfEvent(e.target)?.dataset.id;
    if (!id) return setFocus(null);
    setActive(id);
    setFocus(id);
    setLead("focus");
  };
  const onBlur = (e: FocusEvent<HTMLDivElement>) => {
    if (e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)) return;
    setFocus(null);
  };
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    menuOn.onKeyDown(e);
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    const b = nodeOfEvent(e.target);
    if (!b) return;
    const step = STEP[e.key] ?? (keysOn ? { j: 1, k: -1 }[e.key] : undefined);
    if (step === undefined || !order.length) return;
    e.preventDefault();
    const i = order.indexOf(b.dataset.id ?? "");
    const next = order[i < 0 ? 0 : Math.max(0, Math.min(order.length - 1, i + step))];
    if (next) focusNode(next);
  };

  const flowGraph = data.mode === "flow";
  const parsed = flowGraph ? bodyEdges(data.edges).length : 0;
  const running = starting || triageRunning(triage);
  const canTriage = flowGraph && (data.nodes.length > 0 || !!triage);
  const pinned = pin ? nodes.get(pin) : undefined;

  const sync = () => {
    if (syncing !== null || edits.busy) return;
    setSyncing(parsed);
    setSyncShown(null);
    store.syncLinks().then(
      (res) => {
        setSyncShown({ res });
        setSaid(syncSummary(res).text);
      },
      (e: unknown) => {
        setSyncShown({ err: errText(e) });
        setSaid(`Could not sync parsed links: ${errText(e)}`);
      },
    ).finally(() => setSyncing(null));
  };
  const startTriage = () => {
    if (running) return;
    setStarting(true);
    setStartErr(null);
    store.startTriage().then(
      () => setSaid("Started read-only DAG triage."),
      (e: unknown) => {
        setStartErr(errText(e));
        setSaid(`Could not start DAG triage: ${errText(e)}`);
      },
    ).finally(() => setStarting(false));
  };
  const clearTrace = () => {
    setFocus(null);
    setHover(null);
    setPin(null);
    box.current?.focus({ preventScroll: true });
  };

  const zoomSet = (mode: "grouped" | "all") => {
    setZs({ view: mode, open: null, trace: null });
    setZpref(mode);
    saveZoomPref(mode);
    setSaid(mode === "all" ? "Showing every issue." : "Grouped by initiative.");
  };
  const zoomExpand = (id: string, trace: string | null = null) => {
    const g = zm?.groups.find((x) => x.id === id);
    if (!g) return;
    setZs({ view: zs.view, open: id, trace });
    setSaid(`${zoomName(g)} expanded.`);
  };
  const zoomCollapse = () => {
    const id = zs.open;
    setZs({ view: "grouped", open: null, trace: null });
    if (id) zwant.current = tileSel(id);
    setSaid("Back to every initiative.");
  };
  const zoomCritical = () => {
    const home = ztop ? zm?.owner.get(refKey(ztop.id)) : undefined;
    if (!ztop || !home) return;
    zoomExpand(home, ztop.id);
    zwant.current = xnodeSel(ztop.id);
  };
  const zoomInspected = (id: string) => {
    const n = nodes.get(id);
    return !!n && !!ctx && !!current && isInspected(current, graphTarget(asNode(n), ctx));
  };

  const L = shown.lay;
  const wideNow = shown.wide;

  return (
    <div ref={paneEl} className="g-pane" data-gz={zoomed ? zmode : undefined}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <div className="gsub">
        {flowGraph && !zoomed ? <Legend adv={adv} onToggle={toggleAdv} /> : null}
        {zm ? (
          <ZoomBar
            m={zm}
            top={ztop}
            held={ztop && ctx ? ctx.fx.reachOf(ztop.id).trans.length : 0}
            mode={zmode}
            open={zs.open}
            lead={zlead}
            onSet={zoomSet}
            onExpand={(id) => zoomExpand(id)}
            onCritical={zoomCritical}
          />
        ) : null}
        <span className="gacts">
          {pinned ? (
            <button type="button" className="ni-btn" data-quiet="" onClick={clearTrace}>
              {`Clear trace of ${pinned.label || pinned.id}`}
            </button>
          ) : null}
          {syncing !== null || parsed ? (
            <button ref={syncBtn} type="button" className="ni-btn" data-quiet="" aria-disabled={syncing !== null || edits.busy || undefined} onClick={sync}>
              {syncing !== null ? `Syncing ${syncing || parsed} parsed ${(syncing || parsed) === 1 ? "link" : "links"}...` : `Sync ${parsed} parsed ${parsed === 1 ? "link" : "links"} to GitHub`}
            </button>
          ) : null}
          {canTriage ? (
            <button ref={triageBtn} type="button" className="ni-btn" data-quiet="" aria-disabled={running || undefined} onClick={startTriage}>
              {running ? "Triaging DAG..." : "Triage DAG"}
            </button>
          ) : null}
        </span>
        {data.nodes.length && !zoomed ? (
          <span className="gnote" id={noteId}>
            {graphNote(data.mode, L.lanes.length, !!snap.error)}
          </span>
        ) : null}
      </div>
      {flowGraph && data.warnings.length ? (
        <div className="gwarn" role="status">
          <p className="gwarn-h">{warnHead(data.warnings)}</p>
          <ul>
            {data.warnings.map((w, i) => (
              <li key={i} data-kind={w.kind}>
                {w.message}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {syncShown && !zoomed ? (
        <SyncResult
          shown={syncShown}
          label={label}
          onClose={() => {
            focusFirst(syncBtn.current, box.current);
            setSyncShown(null);
          }}
        />
      ) : null}
      {zoomed ? null : (
        <TriageBox
          triage={triage}
          startErr={startErr}
          onCloseStartErr={() => {
            focusFirst(triageBtn.current, box.current);
            setStartErr(null);
          }}
          onSaid={setSaid}
        />
      )}
      {zoomed && zm && ctx ? (
        <GraphZoom
          m={zm}
          ctx={ctx}
          top={ztop}
          mode={zmode}
          open={zs.open}
          trace={zs.trace}
          hits={hits}
          keysOn={keysOn}
          menuOn={menuOn}
          inspected={zoomInspected}
          onInspect={(id, el) => open(id, el)}
          onTile={(id) => (zmode === "expanded" && zs.open === id ? zoomCollapse() : zoomExpand(id))}
          onCollapse={zoomCollapse}
          onCard={cardGo ? (id) => cardGo(id) : null}
        />
      ) : data.nodes.length ? (
        <div
          ref={box}
          className="gscroll"
          tabIndex={-1}
          role="group"
          aria-label="Dependency graph"
          aria-describedby={noteId}
          onClick={onClick}
          onPointerOver={onOver}
          onPointerEnter={() => setPointer(true)}
          onPointerLeave={() => {
            setPointer(false);
            setHover(null);
          }}
          onFocus={onFocus}
          onBlur={onBlur}
          onKeyDown={onKey}
          onContextMenu={menuOn.onContextMenu}
          onPointerDown={menuOn.onPointerDown}
          onPointerMove={menuOn.onPointerMove}
          onPointerUp={menuOn.onPointerUp}
          onPointerCancel={menuOn.onPointerCancel}
          onClickCapture={menuOn.onClickCapture}
          onTouchEnd={menuOn.onTouchEnd}
        >
          <svg width={wideNow} height={L.height} viewBox={`0 0 ${wideNow} ${L.height}`}>
            <defs>
              {MARKERS.map((m) => (
                <marker key={m} id={`${uid}-${m}`} viewBox="0 0 8 8" refX="7" refY="4" markerWidth="8" markerHeight="8" orient="auto-start-reverse" markerUnits="userSpaceOnUse">
                  <path className={`gmk${m === "base" ? "" : ` ${m}`}`} d="M0 0L8 4L0 8z" />
                </marker>
              ))}
            </defs>
            {L.lanes.map((l, i) => {
              const words = LANE_WORDS[l.by] ?? "";
              const run = laneRunnable(L, i, nodes, runOn && shown.mode === "flow");
              const max = Math.max(8, Math.floor((Math.min(wideNow - (run ? RUN_BTN_W + GEO.PAD : 0), 640) - 2 * GEO.PAD - 120) / 7));
              const name = l.name.length > max ? `${l.name.slice(0, max - 1)}…` : l.name;
              return (
                <g key={`${i}:${l.name}`} className="glg">
                  <rect className={`glane${i % 2 ? " alt" : ""}`} x={0.5} y={l.top + 0.5} width={wideNow - 1} height={l.h - 1} rx={6} />
                  <text
                    className="glt"
                    x={GEO.PAD}
                    y={l.top + 18}
                    tabIndex={-1}
                    data-lane={i}
                    aria-haspopup="menu"
                    aria-label={`Lane ${l.name}${words ? `, by ${words}` : ""}, ${l.count} ${l.count === 1 ? "issue" : "issues"}`}
                  >
                    <title>{words ? `${l.name}, lane by ${words}` : l.name}</title>
                    {name}
                    <tspan className="glb" dx={8}>{`${words ? `${words} · ` : ""}${l.count}`}</tspan>
                  </text>
                  {run ? (
                    <foreignObject x={wideNow - GEO.PAD - RUN_BTN_W} y={l.top + 4} width={RUN_BTN_W} height={22}>
                      <button type="button" className="glrun" data-lane={i} aria-label={`Launch lane ${l.name} as a flow run`} title={`Preview a flow run over lane ${l.name}`}>
                        <svg className="glrun-ico" viewBox="0 0 12 12" aria-hidden="true" focusable="false">
                          <path d="M3.5 2.2v7.6L9.8 6z" />
                        </svg>
                        Launch lane
                      </button>
                    </foreignObject>
                  ) : null}
                </g>
              );
            })}
            <g className="gedges">
              {shown.edges.map((e, ei) => {
                const d = L.routes[ei];
                if (!d) return null;
                const cls = marks.edge[ei] ?? "ge";
                const tip = edgeTooltip(e);
                return (
                  <Fragment key={`${ei}:${e.kind}:${e.from}:${e.to}`}>
                    <path className={cls} data-kind={e.kind} data-source={e.source || "github"} data-from={e.from} data-to={e.to} d={d} markerEnd={edgeMarker(e, cls, uid)}>
                      <title>{tip}</title>
                    </path>
                    <path className={/ off$/.test(cls) ? "geh off" : "geh"} data-ei={ei} d={d} tabIndex={-1}>
                      <title>{tip}</title>
                    </path>
                  </Fragment>
                );
              })}
            </g>
            <g className="gnodes">
              {L.seq.map((id) => {
                const n = nodes.get(id);
                const p = L.pos.get(id);
                if (!n || !p) return null;
                return (
                  <foreignObject key={id} x={p.x} y={p.y} width={GEO.W} height={GEO.H}>
                    <GraphNodeBtn
                      n={n}
                      ctx={ctx}
                      nodes={nodes}
                      mark={marks.node.get(id) ?? null}
                      out={!!hits && !hits.has(id)}
                      tab={id === rover}
                      inspected={!!current && isInspected(current, graphTarget(asNode(n), ctx))}
                      bind={(el) => {
                        if (el) btns.current.set(id, el);
                        else btns.current.delete(id);
                      }}
                    />
                  </foreignObject>
                );
              })}
            </g>
          </svg>
        </div>
      ) : (
        <p className="pane-note">No open tickets or issues to draw.</p>
      )}
      {menu}
    </div>
  );
}

function GraphNodeBtn({
  n,
  ctx,
  nodes,
  mark,
  out,
  tab,
  inspected,
  bind,
}: {
  n: GNode;
  ctx: Ctx;
  nodes: ReadonlyMap<string, GNode>;
  mark: "hot" | "up" | "down" | "dim" | null;
  out: boolean;
  tab: boolean;
  inspected: boolean;
  bind: (el: HTMLButtonElement | null) => void;
}) {
  const [mk, word] = graphState(asNode(n), ctx);
  const t = graphTicket(asNode(n), ctx);
  const pending = isPendingNode(asNode(n));
  const title = n.title || (t ? titleOf(t) : "");
  const warns = n.warnings ?? [];
  const warnText = warns.map((w) => w.message).join("; ");
  const tag = warns.some((w) => w.kind === "cycle") ? "cycle" : warns.some((w) => w.kind === "unresolved") ? "unresolved" : "warning";
  const off = optedOut(n);
  const blockers = openBlockers(n, nodes).length;
  const said = [
    n.label || n.id,
    title,
    word,
    pending ? "not joined yet" : "",
    n.track ? `lane ${n.track}` : "",
    blockers ? `blocked by ${blockers}` : "",
    n.unlocks.length ? `unlocks ${n.unlocks.length}` : "",
    warnText,
    off ? "not in the flow" : "",
    out ? "outside the filter" : "",
  ]
    .filter(Boolean)
    .join(", ");
  const cls = ["gnode", warns.length ? "warn" : "", out ? "out" : "", off ? "optout" : "", mark ?? ""].filter(Boolean).join(" ");
  return (
    <button
      ref={bind}
      type="button"
      className={cls}
      data-id={n.id}
      data-issue={n.id}
      data-inspected={inspected ? "true" : undefined}
      tabIndex={tab ? 0 : -1}
      aria-label={said}
      title={[n.label || n.id, title, warnText].filter(Boolean).join(": ")}
    >
      <span className="gl">{n.label || n.id}</span>
      <span className="g2">{title || (pending ? "Not joined yet" : n.tracked ? "" : "Not opted into the flow")}</span>
      <span className="g3">
        <Mark state={mk} word={word} pill />
        {warns.length ? (
          <span className="gw" title={warnText}>
            {tag}
          </span>
        ) : null}
        {off ? (
          <span className="go" title="Not opted into the flow">
            not in flow
          </span>
        ) : null}
      </span>
    </button>
  );
}
