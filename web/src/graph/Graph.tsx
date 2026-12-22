import { Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import type { SyncReply } from "../api/board";
import type { GraphEdge } from "../api/generated/GraphEdge";
import { FLOW_FORGE, onForge } from "../forge";
import { graphState, graphTarget, graphTicket, isPendingNode, type Ctx } from "../inspector/model";
import { isInspected, useInspector } from "../panes/inspect";
import { Mark } from "../panes/Mark";
import { CardGo } from "../panes/RefChip";
import { usePaneMemory } from "../panes/memory";
import { refKey, safeUrl } from "../panes/needs";
import { edgeLabel, triageOf, triageRunning } from "../panes/queue";
import { focusFirst } from "../panes/focusBack";
import { TriageBox } from "../panes/Triage";
import { titleOf } from "../panes/tickets";
import { useShortcutsOn } from "../shell/shortcuts";
import { useRowMenu, type MenuItem, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { activeTriage, flowRead } from "../store/store";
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
import { useGraphModel } from "./summary";
import { addSel, BULK_KEY, bulkArgs, bulkPending, bulkSummary, laneIds, LAUNCH_SEEN_KEY, launchable, livePick, liveSel, rangeSel, SEL_ANCHOR_KEY, SEL_KEY, SEL_MODE_KEY, selectable, toggleSel, type BulkAsk, type BulkShown, type GraphPick, type LaunchSeen } from "./select";
import { BulkResult, SelBar, type SelField } from "./Selection";
import "./graph.css";
import { CalmPlate } from "../panes/Calm";
import { useOptionalComposer } from "../launch/ComposerProvider";

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const MARKERS = ["base", "body", "git", "code", "up", "down"] as const;
const STEP: Readonly<Record<string, number>> = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, Home: -1e9, End: 1e9 };
const ZOOM0: Omit<ZoomState, "pref"> = { view: null, open: null, trace: null };
const NO_SEL: GraphPick[] = [];
const typing = (t: EventTarget | null) => t instanceof Element && !!t.closest("input, textarea, select, [contenteditable]");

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
    if (synced && already) return { text: `Synced ${links(synced)} to ${FLOW_FORGE.name} (${already} already linked).`, bad };
    if (synced) return { text: `Synced ${links(synced)} to ${FLOW_FORGE.name}.`, bad };
    if (already) return { text: `All ${already} parsed ${already === 1 ? "link was" : "links were"} already linked on ${FLOW_FORGE.name}.`, bad };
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
  const { board, snap, data, ctx, hits } = useGraphModel(true);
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
  const [sel, setSel] = usePaneMemory(SEL_KEY, NO_SEL);
  const [anchor, setAnchor] = usePaneMemory<GraphPick | null>(SEL_ANCHOR_KEY, null);
  const [selecting, setSelecting] = usePaneMemory<boolean>(SEL_MODE_KEY, false);
  const [bulkShown, setBulkShown] = usePaneMemory<BulkShown | null>(BULK_KEY, null);
  const [seen, setSeen] = usePaneMemory<LaunchSeen | null>(LAUNCH_SEEN_KEY, null);
  const [selField, setSelField] = useState<{ field: SelField; n: number } | null>(null);
  const backToGraph = useRef(false);
  const selBtn = useRef<HTMLButtonElement>(null);

  const nodes = useMemo(() => new Map(data.nodes.map((n) => [n.id, n])), [data]);
  const v = snap.data;
  const live = !!v && !snap.error && v.stale !== true;
  const runOn = live && v.enabled && data.mode === "flow";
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
  const selected = useMemo(() => liveSel(sel, nodes), [sel, nodes]);
  const picked = useMemo(() => selected.map((p) => p.id), [selected]);
  const capture = useCallback((id: string) => ({ id, node: nodes.get(id)?.node }), [nodes]);
  const anchorId = anchor && livePick(anchor, nodes) ? anchor.id : null;
  const pruned = useRef<GraphPick[] | null>(null);
  const pickedSet = useMemo(() => new Set(picked), [picked]);
  const bulk = useMemo(() => {
    const ns = picked.flatMap((id) => nodes.get(id) ?? []);
    const go = live ? ns.filter(launchable) : [];
    return { canOptIn: ns.some((n) => !!n.optIn && !n.optIn.locked), canEdit: data.mode === "flow", launch: go.length, launchKey: go.map((n) => n.id).join(" "), launchNames: go.map((n) => n.label || n.id) };
  }, [picked, nodes, data.mode, live]);
  useEffect(() => {
    if (!live) return;
    if (selected.length !== sel.length) {
      pruned.current = selected;
      setSel(selected);
    }
    if (anchor && !anchorId) setAnchor(null);
  }, [live, selected, sel, anchor, anchorId, setSel, setAnchor]);
  const tracks = useMemo(() => [...new Set(data.nodes.flatMap((n) => (n.trackBy === "label" && n.track ? [n.track] : [])))].sort(), [data.nodes]);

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

  useLayoutEffect(() => {
    if (!backToGraph.current) return;
    backToGraph.current = false;
    if (!(rover && focusNode(rover))) box.current?.focus({ preventScroll: true });
  });

  const selSaid = useCallback((next: readonly string[], lead = "") => setSaid(`${lead}${next.length ? `${next.length} selected.` : "Nothing selected."}`), []);

  const pick = useCallback(
    (id: string, how: "toggle" | "range") => {
      if (!selectable(nodes.get(id))) return setSaid(`${label(id)} cannot be selected: it is not a ${FLOW_FORGE.name} issue.`);
      const next = how === "toggle" ? toggleSel(picked, id) : rangeSel(picked, shown.lay, nodes, anchorId, id);
      setSel(next.map(capture));
      if (how === "toggle") setAnchor(capture(id));
      selSaid(next);
    },
    [nodes, label, picked, shown.lay, anchorId, capture, setSel, setAnchor, selSaid],
  );

  const selectLane = useCallback(
    (i: number) => {
      const ids = laneIds(shown.lay, i, nodes);
      const next = addSel(picked, ids);
      setSel(next.map(capture));
      if (ids[0]) setAnchor(capture(ids[0]));
      selSaid(next, `Selected lane ${shown.lay.lanes[i]?.name ?? ""}. `);
    },
    [shown.lay, nodes, picked, capture, setSel, setAnchor, selSaid],
  );

  const clearSel = useCallback(() => {
    const at = document.activeElement;
    backToGraph.current = !at || at === document.body || !!at.closest(".gsel");
    setSel(NO_SEL);
    setAnchor(null);
    setSelecting(false);
    setSelField(null);
    setSaid("Selection cleared.");
  }, [setSel, setAnchor, setSelecting]);

  const askField = useCallback((field: SelField | null) => setSelField((c) => (field ? { field, n: (c?.n ?? 0) + 1 } : null)), []);

  const notice = useCallback((text: string) => setBulkShown({ text, ok: false, failed: [], refreshError: null }), [setBulkShown]);
  useEffect(() => {
    if (seen?.sel === sel) return;
    setSeen({ sel, key: seen && sel === pruned.current ? seen.key : bulk.launchKey });
  }, [sel, bulk.launchKey, seen, setSeen]);

  const runBulk = useCallback(
    (ask: BulkAsk) => {
      if (store.getState().flowBusy) return;
      if (ask.action === "launch" && !flowRead(store.getState()).live) return notice("The graph is not a fresh read, so nothing was launched. Retry, then launch again.");
      if (ask.action === "launch" && seen?.sel === sel && seen.key !== bulk.launchKey) {
        setSeen({ sel, key: bulk.launchKey });
        return notice(bulk.launch ? `A refresh changed the issues to launch: ${bulk.launchNames.join(", ")}. Press Launch again to start them.` : "None of the selected issues can be launched now.");
      }
      const sent = new Map<string, GraphPick & { name: string; ref: string }>();
      for (const id of picked) {
        const n = nodes.get(id);
        const ref = n ? refOf(n) : null;
        if (n && ref && (ask.action !== "launch" || (live && launchable(n)))) sent.set(ref, { id, name: n.label || id, ref, node: n.node });
      }
      if (!sent.size) return;
      setBulkShown(null);
      setSaid(bulkPending(ask, sent.size));
      store.bulkFlow(bulkArgs(ask, [...sent.values()])).then(
        (res) => {
          const shownNow: BulkShown = res ? bulkSummary(ask, res, sent) : { err: "Another graph change is still saving." };
          setBulkShown(shownNow);
          setSaid("err" in shownNow ? `Could not apply the change: ${shownNow.err}` : shownNow.text);
        },
        (e: unknown) => {
          setBulkShown({ err: errText(e) });
          setSaid(`Could not apply the change: ${errText(e)}`);
        },
      );
    },
    [store, picked, nodes, live, setBulkShown, notice, seen, sel, bulk, setSeen],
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
          laneIds(shown.lay, i, nodes).length ? { id: "select", label: "Select lane", name: `Select the issues in lane ${l.name}`, run: () => selectLane(i) } : null,
          { id: "copy", label: "Copy lane name", run: () => copy(l.name, `lane name ${l.name}`) },
        ],
      };
    },
    [shown.lay, nodes, runOn, openRun, go, copy, selectLane],
  );

  const nodeMenu = useCallback(
    (id: string, el: HTMLElement, flat = false): MenuSpec | null => {
      const n = nodes.get(id);
      if (!n) return null;
      const name = n.label || n.id;
      const isSel = flat && pickedSet.has(id);
      if (isSel && picked.length > 1) {
        const k = picked.length;
        const busy = edits.busy;
        return {
          label: `Actions for ${k} selected issues`,
          items: [
            bulk.canOptIn ? { id: "b:add", label: "Add to flow", name: `Add ${k} selected issues to the flow`, disabled: busy, run: () => runBulk({ action: "addToFlow" }) } : null,
            bulk.canOptIn ? { id: "b:remove", label: "Remove from flow", name: `Remove ${k} selected issues from the flow`, disabled: busy, run: () => runBulk({ action: "removeFromFlow" }) } : null,
            bulk.canEdit ? { id: "b:track", label: "Set track…", name: `Set the track on ${k} selected issues`, disabled: busy, run: () => askField("track") } : null,
            bulk.canEdit ? { id: "b:priority", label: "Set priority…", name: `Set the priority on ${k} selected issues`, disabled: busy, run: () => askField("priority") } : null,
            { id: "b:launch", label: bulk.launch === k ? "Launch now" : `Launch ${bulk.launch} now`, name: `Launch ${bulk.launch} of the ${k} selected issues now`, disabled: busy || !bulk.launch, run: () => runBulk({ action: "launch" }) },
            "sep",
            { id: "b:deselect", label: `Deselect ${name}`, run: () => pick(id, "toggle") },
            { id: "b:clear", label: "Clear selection", run: clearSel },
            "sep",
            { id: "b:one", label: `${name}…`, name: `Actions for ${name}`, menu: () => nodeMenu(id, el) },
          ],
        };
      }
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
          flat && selectable(n) ? { id: "select", label: isSel ? "Deselect" : picked.length ? "Add to selection" : "Select", run: () => pick(id, "toggle") } : null,
          u ? { id: "forge", label: `Open ${onForge(u)}`, href: u, name: `Open issue ${name} ${onForge(u)}` } : null,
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
    [nodes, data.mode, shown, runOn, open, openRun, launchRef, editField, copy, label, edgeMenu, laneMenu, pickedSet, picked, edits.busy, bulk, runBulk, askField, pick, clearSel],
  );

  const build = useCallback(
    (row: HTMLElement): MenuSpec | null => {
      if (row.classList.contains("gnode") || row.classList.contains("xnode")) return row.dataset.id ? nodeMenu(row.dataset.id, row, row.classList.contains("gnode")) : null;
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
    const id = b?.dataset.id;
    if (!b || !id) return;
    if (e.shiftKey) return pick(id, "range");
    if (e.ctrlKey || e.metaKey || selecting) return pick(id, "toggle");
    open(id, b);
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
    if (keysOn && (e.key === "x" || e.key === "X") && b.dataset.id) {
      e.preventDefault();
      return pick(b.dataset.id, e.shiftKey ? "range" : "toggle");
    }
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

  const onPaneKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "Escape" || e.defaultPrevented || zoomed || typing(e.target) || (!picked.length && !selecting)) return;
    e.preventDefault();
    e.stopPropagation();
    clearSel();
  };
  const toggleSelecting = () => {
    const on = !selecting;
    setSelecting(on);
    if (!on) setSelField(null);
    setSaid(on ? "Select mode: click or tap issues to select them." : "Left select mode.");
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
    <div ref={paneEl} className="g-pane" data-gz={zoomed ? zmode : undefined} onKeyDown={onPaneKey}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <div className="gsub" hidden={data.mode === "loading" || data.mode === "error"}>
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
          {drawn && !zoomed ? (
            <button ref={selBtn} type="button" className="ni-btn" data-quiet="" aria-pressed={selecting} title="Click or tap issues to select them for a bulk change" onClick={toggleSelecting}>
              Select
            </button>
          ) : null}
          {pinned ? (
            <button type="button" className="ni-btn" data-quiet="" onClick={clearTrace}>
              {`Clear trace of ${pinned.label || pinned.id}`}
            </button>
          ) : null}
          {FLOW_FORGE.subIssues && (syncing !== null || parsed) ? (
            <button ref={syncBtn} type="button" className="ni-btn" data-quiet="" aria-disabled={syncing !== null || edits.busy || undefined} onClick={sync}>
              {syncing !== null ? `Syncing ${syncing || parsed} parsed ${(syncing || parsed) === 1 ? "link" : "links"}...` : `Sync ${parsed} parsed ${parsed === 1 ? "link" : "links"} to ${FLOW_FORGE.name}`}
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
      {drawn && !zoomed && (picked.length || selecting) ? (
        <SelBar
          count={picked.length}
          selecting={selecting}
          busy={edits.busy}
          canOptIn={bulk.canOptIn}
          canEdit={bulk.canEdit}
          launchCount={bulk.launch}
          tracks={tracks}
          field={selField}
          onField={askField}
          onRun={runBulk}
          onDone={() => {
            if (!picked.length) selBtn.current?.focus();
            toggleSelecting();
          }}
          onClear={clearSel}
        />
      ) : null}
      {bulkShown && !zoomed ? (
        <BulkResult
          shown={bulkShown}
          onSelectFailed={() => {
            if ("err" in bulkShown) return;
            const next = liveSel(bulkShown.failed, nodes);
            setSel(next);
            setAnchor(next[0] ?? null);
            selSaid(next.map((p) => p.id));
          }}
          onClose={() => {
            focusFirst(paneEl.current?.querySelector<HTMLElement>(".gsel button"), selBtn.current, box.current);
            setBulkShown(null);
          }}
        />
      ) : null}
      {syncShown ? (
        <SyncResult
          shown={syncShown}
          label={label}
          onClose={() => {
            focusFirst(syncBtn.current, box.current, paneEl.current?.querySelector<HTMLElement>('[aria-label="Graph zoom level"] [aria-pressed="true"]'));
            setSyncShown(null);
          }}
        />
      ) : null}
      <TriageBox
        triage={triage}
        startErr={startErr}
        onCloseStartErr={() => {
          focusFirst(triageBtn.current, box.current);
          setStartErr(null);
        }}
        onSaid={setSaid}
      />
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
                      selected={pickedSet.has(id)}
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
      ) : data.mode === "loading" || data.mode === "error" ? (
        <div className="g-wait" data-read={data.mode} aria-busy={data.mode === "loading" || undefined}>
          <CalmPlate
            kind={data.mode === "loading" ? "loading" : "offline"}
            size="compact"
            title={graphNote(data.mode, 0, true)}
            action={
              data.mode === "error"
                ? { label: "Retry", busy: snap.loading, onClick: () => void store.refreshFlow({ force: true }) }
                : null
            }
          />
        </div>
      ) : (
        <CalmPlate
          kind="empty"
          size="compact"
          icon="graph"
          title="No open tickets or issues to draw."
          detail="Dependencies between epics, issues, and PRs map here once work starts."
        />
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
  selected,
  inspected,
  bind,
}: {
  n: GNode;
  ctx: Ctx;
  nodes: ReadonlyMap<string, GNode>;
  mark: "hot" | "up" | "down" | "dim" | null;
  out: boolean;
  tab: boolean;
  selected: boolean;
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
    selected ? "selected" : "",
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
  const cls = ["gnode", warns.length ? "warn" : "", out ? "out" : "", off ? "optout" : "", selected ? "sel" : "", mark ?? ""].filter(Boolean).join(" ");
  return (
    <button
      ref={bind}
      type="button"
      className={cls}
      data-id={n.id}
      data-issue={n.id}
      data-inspected={inspected ? "true" : undefined}
      data-selected={selected ? "true" : undefined}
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
