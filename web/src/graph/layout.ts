export const GEO = { W: 168, H: 62, GAP: 32, ROW: 10, PAD: 10, HEAD: 28, LANE_GAP: 8 } as const;
export const RUN_BTN_W = 104;
const ROUTE = { HEAD_TEXT: 22, H_PAD: 7, H_STEP: 8, V_PAD: 12, V_STEP: 8, R: 6, K: 0.5523 } as const;
const TRACK_RANK: Readonly<Record<string, number>> = { label: 0, epic: 1, milestone: 2, repo: 2, component: 3, independent: 4, none: 5 };

export interface LayoutNode {
  id: string;
  repo: string;
  number: number | null;
  label: string;
  track: string;
  trackBy: string;
  ticket: unknown;
}

export interface LayoutEdge {
  from: string;
  to: string;
  kind: string;
}

export interface Pos {
  col: number;
  row: number;
  lane: number;
  x: number;
  y: number;
}

export interface Lane {
  name: string;
  by: string;
  rows: number;
  count: number;
  top: number;
  h: number;
}

export interface Layout {
  pos: Map<string, Pos>;
  lanes: Lane[];
  width: number;
  height: number;
  routes: (string | null)[];
  seq: string[];
}

const rank = (by: string) => TRACK_RANK[by] ?? 3;

export function edgeDirected(e: Pick<LayoutEdge, "kind">): boolean {
  return e.kind === "blockedBy" || e.kind === "prStack" || e.kind === "codeDep";
}

function nodeKey(n: LayoutNode): (string | number)[] {
  return [n.repo.toLowerCase(), typeof n.number === "number" ? n.number : 0, n.label.toLowerCase(), n.id];
}

export function graphCmp(a: LayoutNode, b: LayoutNode): number {
  return cmpTuple(nodeKey(a), nodeKey(b));
}

function cmpTuple(a: readonly (string | number)[], b: readonly (string | number)[]): number {
  for (let i = 0; i < a.length; i++) {
    const x = a[i] as string | number;
    const y = b[i] as string | number;
    if (x !== y) return x < y ? -1 : 1;
  }
  return 0;
}

const at = <T>(list: readonly T[], i: number): T => list[i] as T;
const bucket = <K, V>(m: Map<K, V[]>, k: K): V[] => {
  let v = m.get(k);
  if (!v) m.set(k, (v = []));
  return v;
};

export function graphLayout(nodes: readonly LayoutNode[], edges: readonly LayoutEdge[]): Layout {
  const list = [...nodes].sort(graphCmp);
  const index = new Map(list.map((n, i) => [n.id, i]));
  const preds: number[][] = list.map(() => []);
  const succs: number[][] = list.map(() => []);
  const link = new Set<string>();
  for (const e of edges) {
    if (e.kind === "fileConflict" || e.kind === "codeDep") continue;
    const a = index.get(e.to);
    const b = index.get(e.from);
    if (a === undefined || b === undefined || a === b) continue;
    const k = `${a}>${b}`;
    if (link.has(k)) continue;
    link.add(k);
    at(succs, a).push(b);
    at(preds, b).push(a);
  }
  const depth = list.map(() => -1);
  const left = preds.map((p) => p.length);
  const ready = list.map((_, i) => i).filter((i) => !left[i]);
  while (ready.length) {
    ready.sort((a, b) => a - b);
    const i = ready.shift() as number;
    depth[i] = Math.max(0, ...at(preds, i).map((p) => at(depth, p) + 1));
    for (const s of at(succs, i)) {
      const rest = at(left, s) - 1;
      left[s] = rest;
      if (rest === 0) ready.push(s);
    }
  }
  for (let i = 0; i < list.length; i++) {
    if (at(depth, i) < 0) depth[i] = Math.max(0, ...at(preds, i).filter((p) => at(depth, p) >= 0).map((p) => at(depth, p) + 1));
  }
  const groups = new Map<string, { name: string; by: string; idx: number[]; tickets: number; linked: boolean }>();
  list.forEach((n, i) => {
    const by = n.trackBy || "component";
    const name = n.track.trim() || n.label || n.id;
    let l = groups.get(name);
    if (!l) groups.set(name, (l = { name, by, idx: [], tickets: 0, linked: false }));
    if (at(preds, i).length || at(succs, i).length) l.linked = true;
    if (rank(by) < rank(l.by)) l.by = by;
    l.idx.push(i);
    if (n.ticket) l.tickets++;
  });
  const order = [...groups.values()].sort((a, b) => {
    const an = a.name.toLowerCase();
    const bn = b.name.toLowerCase();
    return (
      Number(a.by === "none") - Number(b.by === "none") ||
      Number(b.tickets > 0) - Number(a.tickets > 0) ||
      rank(a.by) - rank(b.by) ||
      (an < bn ? -1 : an > bn ? 1 : 0)
    );
  });
  const cols = Math.max(2, 1 + Math.max(0, ...depth));
  const pos = new Map<string, Pos>();
  const rowOf: (number | null)[] = list.map(() => null);
  let y = 0;
  const lanes: Lane[] = [];
  order.forEach((l, li) => {
    const linked = l.idx.filter((i) => at(preds, i).length || at(succs, i).length);
    const alone = l.idx.filter((i) => !at(preds, i).length && !at(succs, i).length);
    const rows: number[][] = [];
    const byCol = new Map<number, number[]>();
    for (const i of linked) bucket(byCol, at(depth, i)).push(i);
    for (const d of [...byCol.keys()].sort((a, b) => a - b)) {
      const col = byCol.get(d) as number[];
      const bary = (i: number) => {
        const r = at(preds, i)
          .map((p) => at(rowOf, p))
          .filter((v): v is number => v !== null);
        return r.length ? r.reduce((a, b) => a + b, 0) / r.length : Infinity;
      };
      col.sort((a, b) => bary(a) - bary(b) || a - b);
      let r = 0;
      for (const i of col) {
        const want = bary(i);
        if (Number.isFinite(want) && want >= y) r = Math.max(r, Math.round(want - y));
        while ((rows[r] ?? []).includes(d)) r++;
        (rows[r] ??= []).push(d);
        rowOf[i] = y + r;
        pos.set(at(list, i).id, { col: d, row: r, lane: li, x: 0, y: 0 });
        r++;
      }
    }
    let r = rows.length;
    alone.forEach((i, k) => {
      const c = k % cols;
      if (k && !c) r++;
      pos.set(at(list, i).id, { col: c, row: r, lane: li, x: 0, y: 0 });
      rowOf[i] = y + r;
    });
    const height = Math.max(rows.length, alone.length ? r + 1 : 0, 1);
    lanes.push({ name: l.name, by: l.by === "component" && !l.linked ? "none" : l.by, rows: height, count: l.idx.length, top: 0, h: 0 });
    y += height;
  });
  const maxCol = Math.max(0, ...[...pos.values()].map((p) => p.col));
  const routed = graphRoute(pos, lanes, maxCol, edges);
  const seq = [...pos.entries()].sort((a, b) => a[1].lane - b[1].lane || a[1].col - b[1].col || a[1].row - b[1].row).map((x) => x[0]);
  return { pos, lanes, width: routed.width, height: routed.height, routes: routed.routes, seq };
}

export function fmtNum(n: number): string {
  return String(Math.round(n * 100) / 100 || 0);
}

function routedOrthoPath(pts: readonly (readonly [number, number])[]): string {
  const first = at(pts, 0);
  let d = `M${fmtNum(first[0])} ${fmtNum(first[1])}`;
  const n = pts.length;
  for (let i = 1; i < n - 1; i++) {
    const [ax, ay] = at(pts, i - 1);
    const [cx, cy] = at(pts, i);
    const [bx, by] = at(pts, i + 1);
    const d1x = cx - ax;
    const d1y = cy - ay;
    const len1 = Math.hypot(d1x, d1y);
    const d2x = bx - cx;
    const d2y = by - cy;
    const len2 = Math.hypot(d2x, d2y);
    if (len1 < 1e-6 || len2 < 1e-6) continue;
    const r = Math.min(ROUTE.R, len1 / 2, len2 / 2);
    const u1x = d1x / len1;
    const u1y = d1y / len1;
    const u2x = d2x / len2;
    const u2y = d2y / len2;
    const h = r * (1 - ROUTE.K);
    d +=
      `L${fmtNum(cx - u1x * r)} ${fmtNum(cy - u1y * r)}` +
      `C${fmtNum(cx - u1x * h)} ${fmtNum(cy - u1y * h)} ${fmtNum(cx + u2x * h)} ${fmtNum(cy + u2y * h)} ${fmtNum(cx + u2x * r)} ${fmtNum(cy + u2y * r)}`;
  }
  const last = at(pts, n - 1);
  return `${d}L${fmtNum(last[0])} ${fmtNum(last[1])}`;
}

type Mode = "self" | "sameCol" | "adjFwd" | "adjBack" | "routedFwd" | "routedBack";

interface Item {
  ei: number;
  directed: boolean;
  src: Pos;
  dst: Pos;
  srcId: string;
  dstId: string;
  pk: string;
  mode: Mode;
  pairTotal: number;
  pairIdx: number;
  vExit: number;
  vEnter: number;
  hLo: number;
  hHi: number;
  hKey: string;
  hTrack: number;
  yBus: number;
  sy: number;
  dy: number;
  vExitTrack: number;
  vEnterTrack: number;
  sameLoY: number;
  sameHiY: number;
  sameSlot: number;
}

interface Leg {
  it: Item;
  role: "exit" | "enter";
  side: 0 | 1;
  portY: number;
  loY: number;
  hiY: number;
}

function graphRoute(pos: Map<string, Pos>, out: Lane[], maxCol: number, edges: readonly LayoutEdge[]): { width: number; height: number; routes: (string | null)[] } {
  const pairKey = (a: string, b: string) => (a < b ? `${a}\0${b}` : `${b}\0${a}`);
  const pairTotals = new Map<string, number>();
  const pairSeen = new Map<string, number>();
  const items: (Item | null)[] = [];
  edges.forEach((e, ei) => {
    const rawSrc = pos.get(e.to);
    const rawDst = pos.get(e.from);
    if (!rawSrc || !rawDst) {
      items.push(null);
      return;
    }
    const pk = pairKey(e.from, e.to);
    pairTotals.set(pk, (pairTotals.get(pk) ?? 0) + 1);
    const flip = e.kind === "fileConflict" && rawSrc.col > rawDst.col;
    const src = flip ? rawDst : rawSrc;
    const dst = flip ? rawSrc : rawDst;
    let mode: Mode;
    if (e.from === e.to) mode = "self";
    else if (dst.col === src.col) mode = "sameCol";
    else if (dst.col === src.col + 1) mode = "adjFwd";
    else if (dst.col === src.col - 1) mode = "adjBack";
    else if (dst.col > src.col + 1) mode = "routedFwd";
    else mode = "routedBack";
    items.push({
      ei,
      directed: edgeDirected(e),
      src,
      dst,
      srcId: flip ? e.from : e.to,
      dstId: flip ? e.to : e.from,
      pk,
      mode,
      pairTotal: 1,
      pairIdx: 0,
      vExit: 0,
      vEnter: 0,
      hLo: 0,
      hHi: 0,
      hKey: "",
      hTrack: 0,
      yBus: 0,
      sy: 0,
      dy: 0,
      vExitTrack: 0,
      vEnterTrack: 0,
      sameLoY: 0,
      sameHiY: 0,
      sameSlot: 0,
    });
  });
  for (const it of items) {
    if (!it) continue;
    it.pairTotal = pairTotals.get(it.pk) ?? 1;
    it.pairIdx = pairSeen.get(it.pk) ?? 0;
    pairSeen.set(it.pk, it.pairIdx + 1);
  }

  const routed = items.filter((it): it is Item => !!it && (it.mode === "routedFwd" || it.mode === "routedBack"));
  for (const it of routed) {
    it.vExit = it.mode === "routedFwd" ? it.src.col : it.src.col - 1;
    it.vEnter = it.mode === "routedFwd" ? it.dst.col - 1 : it.dst.col;
    it.hLo = Math.min(it.vExit, it.vEnter);
    it.hHi = Math.max(it.vExit, it.vEnter);
  }
  const hPlaced = new Map<string, { lo: number; hi: number }[]>();
  const hBuckets = new Map<string, Item[]>();
  const hOverlaps = (key: string, lo: number, hi: number) => (hPlaced.get(key) ?? []).filter((iv) => lo <= iv.hi && iv.lo <= hi).length;
  const pickBestH = (cands: [string, number][], lo: number, hi: number, pref: number) => {
    let best = at(cands, 0)[0];
    let bestLoad = Infinity;
    let bestDist = Infinity;
    for (const [key, idx] of cands) {
      const load = hOverlaps(key, lo, hi);
      const dist = Math.abs(idx - pref);
      if (load < bestLoad || (load === bestLoad && dist < bestDist)) {
        best = key;
        bestLoad = load;
        bestDist = dist;
      }
    }
    return best;
  };
  const byPlace = (a: Item, b: Item) => a.src.lane - b.src.lane || a.src.row - b.src.row || a.dst.lane - b.dst.lane || a.dst.row - b.dst.row || a.ei - b.ei;
  const choiceOrder = [...routed].sort((a, b) => a.hHi - a.hLo - (b.hHi - b.hLo) || a.hLo - b.hLo || byPlace(a, b));
  for (const it of choiceOrder) {
    let key: string;
    if (it.src.lane !== it.dst.lane) {
      const loL = Math.min(it.src.lane, it.dst.lane);
      const hiL = Math.max(it.src.lane, it.dst.lane);
      const cands: [string, number][] = [];
      for (let li = loL; li < hiL; li++) cands.push([`b:${li}`, li]);
      key = pickBestH(cands, it.hLo, it.hHi, (loL + hiL - 1) / 2);
    } else if (it.src.row !== it.dst.row) {
      const li = it.src.lane;
      const loR = Math.min(it.src.row, it.dst.row);
      const hiR = Math.max(it.src.row, it.dst.row);
      const cands: [string, number][] = [];
      for (let g = loR + 1; g <= hiR; g++) cands.push([`i:${li}:${g}`, g]);
      key = pickBestH(cands, it.hLo, it.hHi, (loR + hiR + 1) / 2);
    } else {
      const li = it.src.lane;
      const r = it.src.row;
      const rows = at(out, li).rows;
      if (it.mode === "routedBack") key = `i:${li}:${r + 1}`;
      else if (r === 0) key = `i:${li}:0`;
      else if (r === rows - 1) key = `i:${li}:${rows}`;
      else
        key = pickBestH(
          [
            [`i:${li}:${r}`, r],
            [`i:${li}:${r + 1}`, r + 1],
          ],
          it.hLo,
          it.hHi,
          r,
        );
    }
    it.hKey = key;
    bucket(hPlaced, key).push({ lo: it.hLo, hi: it.hHi });
    bucket(hBuckets, key).push(it);
  }
  const hCounts = new Map<string, number>();
  for (const [key, list] of hBuckets) {
    list.sort((a, b) => a.hLo - b.hLo || a.hHi - b.hHi || byPlace(a, b));
    const ends: number[] = [];
    for (const it of list) {
      let t = ends.findIndex((end) => it.hLo > end);
      if (t < 0) {
        t = ends.length;
        ends.push(it.hHi);
      } else ends[t] = it.hHi;
      it.hTrack = t;
    }
    hCounts.set(key, ends.length);
  }

  const hNeed = (k: number) => (k > 0 ? 2 * ROUTE.H_PAD + (k - 1) * ROUTE.H_STEP : 0);
  const hTrackY = new Map<string, number[]>();
  const placeHTracks = (key: string, k: number, bandTop: number, bandH: number) => {
    const span = (k - 1) * ROUTE.H_STEP;
    const y0 = bandTop + (bandH - span) / 2;
    hTrackY.set(
      key,
      Array.from({ length: k }, (_, t) => y0 + t * ROUTE.H_STEP),
    );
  };
  let top = 0;
  const rowY: number[][] = [];
  out.forEach((l, li) => {
    l.top = top;
    const topKey = `i:${li}:0`;
    const topK = hCounts.get(topKey) ?? 0;
    const headH = topK ? Math.max(GEO.HEAD, ROUTE.HEAD_TEXT + hNeed(topK)) : GEO.HEAD;
    if (topK) placeHTracks(topKey, topK, l.top + ROUTE.HEAD_TEXT, headH - ROUTE.HEAD_TEXT);
    let curY = l.top + headH;
    const ys: number[] = [];
    for (let r = 0; r < l.rows; r++) {
      ys.push(curY);
      curY += GEO.H;
      if (r < l.rows - 1) {
        const rk = `i:${li}:${r + 1}`;
        const rkK = hCounts.get(rk) ?? 0;
        const gap = rkK ? Math.max(GEO.ROW, hNeed(rkK)) : GEO.ROW;
        if (rkK) placeHTracks(rk, rkK, curY, gap);
        curY += gap;
      }
    }
    rowY.push(ys);
    const botKey = `i:${li}:${l.rows}`;
    const botK = hCounts.get(botKey) ?? 0;
    const botPad = botK ? Math.max(GEO.PAD, hNeed(botK)) : GEO.PAD;
    if (botK) placeHTracks(botKey, botK, curY, botPad);
    l.h = curY + botPad - l.top;
    top += l.h;
    if (li < out.length - 1) {
      const bk = `b:${li}`;
      const bkK = hCounts.get(bk) ?? 0;
      const lgap = bkK ? Math.max(GEO.LANE_GAP, hNeed(bkK)) : GEO.LANE_GAP;
      if (bkK) placeHTracks(bk, bkK, top, lgap);
      top += lgap;
    }
  });
  for (const p of pos.values()) p.y = at(at(rowY, p.lane), p.row);
  const height = top;

  const rightPorts = new Map<string, { it: Item; field: "sy" | "dy" }[]>();
  const leftPorts = new Map<string, { it: Item; field: "sy" | "dy" }[]>();
  for (const it of routed) {
    it.yBus = at(hTrackY.get(it.hKey) ?? [], it.hTrack);
    if (it.mode === "routedFwd") {
      bucket(rightPorts, it.srcId).push({ it, field: "sy" });
      bucket(leftPorts, it.dstId).push({ it, field: "dy" });
    } else {
      bucket(leftPorts, it.srcId).push({ it, field: "sy" });
      bucket(rightPorts, it.dstId).push({ it, field: "dy" });
    }
  }
  const spreadPorts = (map: Map<string, { it: Item; field: "sy" | "dy" }[]>) => {
    for (const [id, list] of map) {
      const p = pos.get(id) as Pos;
      const mid = p.y + GEO.H / 2;
      if (list.length === 1) {
        const only = at(list, 0);
        only.it[only.field] = mid;
        continue;
      }
      list.sort((a, b) => a.it.yBus - b.it.yBus || a.it.ei - b.it.ei);
      const step = Math.min(8, 36 / (list.length - 1));
      const start = mid - ((list.length - 1) * step) / 2;
      list.forEach((entry, k) => {
        entry.it[entry.field] = start + k * step;
      });
    }
  };
  spreadPorts(rightPorts);
  spreadPorts(leftPorts);

  const vLegs = new Map<number, Leg[]>();
  for (const it of routed) {
    const fwd = it.mode === "routedFwd";
    bucket(vLegs, it.vExit).push({ it, role: "exit", side: fwd ? 0 : 1, portY: it.sy, loY: Math.min(it.sy, it.yBus), hiY: Math.max(it.sy, it.yBus) });
    bucket(vLegs, it.vEnter).push({ it, role: "enter", side: fwd ? 1 : 0, portY: it.dy, loY: Math.min(it.dy, it.yBus), hiY: Math.max(it.dy, it.yBus) });
  }
  const legKey = (leg: Leg): number[] => {
    const it = leg.it;
    const above = it.yBus < leg.portY;
    const sub = leg.side === 0 ? (above ? it.yBus : -it.yBus) : above ? -it.yBus : it.yBus;
    return [leg.side, above ? 0 : 1, sub, it.ei];
  };
  const vCounts = new Map<number, number>();
  for (const [v, list] of vLegs) {
    list.sort((a, b) => cmpTuple(legKey(a), legKey(b)));
    const tracks: { loY: number; hiY: number }[][] = [];
    for (const leg of list) {
      let t = tracks.findIndex((ivs) => !ivs.some((iv) => leg.loY <= iv.hiY + 4 && iv.loY <= leg.hiY + 4));
      if (t < 0) {
        t = tracks.length;
        tracks.push([]);
      }
      at(tracks, t).push({ loY: leg.loY, hiY: leg.hiY });
      if (leg.role === "exit") leg.it.vExitTrack = t;
      else leg.it.vEnterTrack = t;
    }
    vCounts.set(v, tracks.length);
  }

  const sameBuckets = new Map<number, Item[]>();
  for (const it of items) {
    if (!it || (it.mode !== "sameCol" && it.mode !== "self")) continue;
    const sy = it.src.y + GEO.H / 2;
    const dy = it.dst.y + GEO.H / 2;
    it.sameLoY = it.mode === "self" ? sy - 14 : Math.min(sy, dy);
    it.sameHiY = it.mode === "self" ? sy + 14 : Math.max(sy, dy);
    bucket(sameBuckets, it.src.col).push(it);
  }
  const sameMaxSlot = new Map<number, number>();
  for (const [c, list] of sameBuckets) {
    list.sort((a, b) => a.sameLoY - b.sameLoY || a.sameHiY - b.sameHiY || a.ei - b.ei);
    const tracks: { loY: number; hiY: number }[][] = [];
    for (const it of list) {
      let t = tracks.findIndex((ivs) => !ivs.some((iv) => it.sameLoY <= iv.hiY + 4 && iv.loY <= it.sameHiY + 4));
      if (t < 0) {
        t = tracks.length;
        tracks.push([]);
      }
      at(tracks, t).push({ loY: it.sameLoY, hiY: it.sameHiY });
      it.sameSlot = t;
    }
    sameMaxSlot.set(c, tracks.length - 1);
  }

  const sameNeed = (c: number) => {
    const s = sameMaxSlot.get(c);
    return s === undefined ? 0 : Math.ceil(0.75 * (GEO.GAP / 2 + s * 14) + 6);
  };
  const vTrackX = new Map<number, number[]>();
  const colX: number[] = [GEO.PAD];
  for (let c = 0; c < maxCol; c++) {
    const k = vCounts.get(c) ?? 0;
    const needRouted = k ? 2 * ROUTE.V_PAD + (k - 1) * ROUTE.V_STEP : 0;
    const gap = Math.max(GEO.GAP, needRouted, sameNeed(c));
    const gLeft = at(colX, c) + GEO.W;
    if (k) {
      const span = (k - 1) * ROUTE.V_STEP;
      const bandL = gLeft + ROUTE.V_PAD;
      const bandR = gLeft + gap - ROUTE.V_PAD;
      const x0 = bandL + (bandR - bandL - span) / 2;
      vTrackX.set(
        c,
        Array.from({ length: k }, (_, t) => x0 + t * ROUTE.V_STEP),
      );
    }
    colX[c + 1] = gLeft + gap;
  }
  const width = at(colX, maxCol) + GEO.W + Math.max(GEO.GAP / 2, sameNeed(maxCol));
  for (const p of pos.values()) p.x = at(colX, p.col);

  const f = fmtNum;
  const routes = items.map((it): string | null => {
    if (!it) return null;
    const tip = it.directed ? 2 : 0;
    if (it.mode === "adjFwd" || it.mode === "adjBack") {
      const fwd = it.mode === "adjFwd";
      const spread = it.pairTotal > 1 ? it.pairIdx - (it.pairTotal - 1) / 2 : 0;
      const portStep = it.pairTotal > 1 ? Math.min(8, 36 / (it.pairTotal - 1)) : 0;
      const yOff = spread * portStep;
      const sy = it.src.y + GEO.H / 2 + yOff;
      const dy = it.dst.y + GEO.H / 2 + yOff;
      const bow = spread * 14;
      const x1 = fwd ? it.src.x + GEO.W : it.src.x;
      const x2 = fwd ? it.dst.x - tip : it.dst.x + GEO.W + tip;
      const spanX = Math.abs(x2 - x1);
      const dx = Math.min(spanX, Math.max(12, spanX / 2));
      const dir = fwd ? 1 : -1;
      return `M${f(x1)} ${f(sy)}C${f(x1 + dir * dx)} ${f(sy + bow)} ${f(x2 - dir * dx)} ${f(dy + bow)} ${f(x2)} ${f(dy)}`;
    }
    if (it.mode === "sameCol") {
      const sy = it.src.y + GEO.H / 2;
      const dy = it.dst.y + GEO.H / 2;
      const x = it.src.x + GEO.W;
      const bend = x + GEO.GAP / 2 + it.sameSlot * 14;
      return `M${f(x)} ${f(sy)}C${f(bend)} ${f(sy)} ${f(bend)} ${f(dy)} ${f(it.dst.x + GEO.W + tip)} ${f(dy)}`;
    }
    if (it.mode === "self") {
      const sy = it.src.y + GEO.H / 2;
      const x = it.src.x + GEO.W;
      const bend = x + GEO.GAP / 2 + it.sameSlot * 14;
      return `M${f(x)} ${f(sy - 8)}C${f(bend)} ${f(sy - 14)} ${f(bend)} ${f(sy + 14)} ${f(x + tip)} ${f(sy + 8)}`;
    }
    const fwd = it.mode === "routedFwd";
    const x1 = fwd ? it.src.x + GEO.W : it.src.x;
    const x2 = fwd ? it.dst.x - tip : it.dst.x + GEO.W + tip;
    const xExit = at(vTrackX.get(it.vExit) ?? [], it.vExitTrack);
    const xEnter = at(vTrackX.get(it.vEnter) ?? [], it.vEnterTrack);
    return routedOrthoPath([
      [x1, it.sy],
      [xExit, it.sy],
      [xExit, it.yBus],
      [xEnter, it.yBus],
      [xEnter, it.dy],
      [x2, it.dy],
    ]);
  });
  return { width, height, routes };
}
