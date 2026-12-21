import { useEffect, useRef, useState } from "react";
import { safeStorage, type PrefStorage } from "../theme/prefs";
import { glanceState, STATES, type GlanceState } from "./glance";
import type { GlanceRow, Kept } from "./initiatives";
import { listsAll, type Movement } from "./movement";

export const VISIT_KEY = "inspan.glance.visit.v1";
const WEEK = 7 * 24 * 60 * 60_000;
const MAX_GROUPS = 256;

interface Observation {
  state: GlanceState;
  activity: GlanceRow["motionSource"];
}

export interface Visit {
  at: number;
  through: number | null;
  session: string;
  groups: Record<string, Observation>;
}

export interface Transition {
  id: string;
  before: Observation;
  now: Observation;
}

const code = (s: unknown) => typeof s === "string" && /^[a-f0-9]{32}$/.test(s);
const time = (n: unknown) => typeof n === "number" && n > 0 && Number.isSafeInteger(n);

export function readVisit(store: PrefStorage | null, now: number): Visit | null {
  try {
    const raw = store?.getItem(VISIT_KEY);
    if (!raw || raw.length > 32_768) return null;
    const v: Visit = JSON.parse(raw);
    if (!time(v.at) || v.at > now || now - v.at > WEEK || !code(v.session) || (v.through !== null && !time(v.through))) return null;
    if (!v.groups || typeof v.groups !== "object") return null;
    const groups = Object.entries(v.groups);
    if (Array.isArray(v.groups) || groups.length > MAX_GROUPS || groups.some(([key, o]) => !code(key) || !STATES.includes(o.state) || !(o.activity === null || o.activity === "worker" || o.activity === "ticket"))) return null;
    return v;
  } catch {
    return null;
  }
}

export function saveVisit(store: PrefStorage | null, visit: Visit) {
  try {
    const previous = readVisit(store, Date.now());
    if (previous && (previous.at > visit.at || (previous.session === visit.session && previous.through && visit.through && previous.through > visit.through))) return;
    store?.setItem(VISIT_KEY, JSON.stringify(visit));
  } catch {
    return;
  }
}

async function fingerprint(value: string) {
  const bytes = new TextEncoder().encode(value);
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest, 0, 16), b => b.toString(16).padStart(2, "0")).join("");
}

export async function visitKeys(session: string, ids: string[]) {
  const [board, groups] = await Promise.all([
    fingerprint(session),
    Promise.all(ids.map(id => fingerprint(JSON.stringify([session, id])))),
  ]);
  return { board, groups };
}

export function changedGroups(previous: Visit, current: Visit, ids: string[], keys: string[]): Transition[] {
  if (current.session !== previous.session || previous.at > current.at) return [];
  const changes: Transition[] = [];
  for (const [i, id] of ids.entries()) {
    const key = keys[i]!;
    const before = previous.groups[key];
    const now = current.groups[key];
    if (!before || !now || (before.state === now.state && before.activity === now.activity)) continue;
    changes.push({ id, before, now });
  }
  return changes;
}

export function recentActivity(previous: Visit, m: Movement | null) {
  const start = previous.through;
  if (!m || !start || m.filtered || m.state === "unknown" || !listsAll(m) || start < m.from || !m.asOf || m.asOf < start) return null;
  const events = m.events.filter(e => Date.parse(e.observedAt) > start && Date.parse(e.observedAt) <= m.asOf!);
  if (!events.length) return null;
  const merges = events.filter(e => e.kind === "merge").length;
  return { merges, starts: events.length - merges };
}

export function arrivedSince(at: string, since: { from: number | null; to: number | null } | null) {
  if (!since?.from || !since.to) return false;
  const arrived = Date.parse(at);
  return arrived > since.from && arrived <= since.to;
}

export function useGlanceVisit(session: string, items: Kept<GlanceRow>[], movement: Movement | null, enabled: boolean, held: boolean) {
  const heading = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [previous, setPrevious] = useState(() => readVisit(safeStorage(), Date.now()));
  const [identity, setIdentity] = useState<{ input: string; keys: Awaited<ReturnType<typeof visitKeys>> }>();
  const groups = items.filter(s => !s.gone && !s.x.foot).slice(0, MAX_GROUPS).sort((a, b) => a.key < b.key ? -1 : a.key > b.key ? 1 : 0);
  const ids = groups.map(s => s.key);
  const input = JSON.stringify([session, ids]);

  useEffect(() => {
    const el = heading.current;
    if (!el || !("IntersectionObserver" in window)) return;
    let here = false;
    const show = () => setVisible(here && document.visibilityState === "visible");
    const resume = () => {
      if (document.visibilityState === "visible") setPrevious(readVisit(safeStorage(), Date.now()));
      show();
    };
    const observer = new IntersectionObserver(([entry]) => {
      here = !!entry?.isIntersecting && entry.intersectionRatio >= .5;
      show();
    }, { threshold: .5 });
    observer.observe(el);
    document.addEventListener("visibilitychange", resume);
    return () => {
      observer.disconnect();
      document.removeEventListener("visibilitychange", resume);
    };
  }, []);

  useEffect(() => {
    if (!session || !globalThis.crypto?.subtle) return;
    let active = true;
    void visitKeys(session, ids).then(keys => {
      if (active) setIdentity({ input, keys });
    }, () => {});
    return () => { active = false; };
  }, [input]);

  const keys = identity?.input === input ? identity.keys : null;
  const current: Visit | null = enabled && keys ? {
    at: Date.now(),
    through: movement && movement.state !== "unknown" && listsAll(movement) ? movement.asOf : null,
    session: keys.board,
    groups: Object.fromEntries(groups.map(({ x }, i) => [keys.groups[i]!, { state: glanceState(x), activity: x.motionSource }])),
  } : null;
  const frame = current && visible && !held ? JSON.stringify([current.session, current.groups, movement?.events[0]?.id]) : null;
  const sample = useRef<Visit | null>(null);
  const seen = useRef<string | null>(null);
  useEffect(() => {
    sample.current = current;
    if (frame && seen.current === frame && current && document.visibilityState === "visible") saveVisit(safeStorage(), current);
  }, [frame, current?.through]);
  useEffect(() => {
    if (!frame) return;
    seen.current = null;
    const save = () => {
      seen.current = frame;
      if (sample.current && document.visibilityState === "visible") saveVisit(safeStorage(), { ...sample.current, at: Date.now() });
    };
    const timer = window.setTimeout(save, 1500);
    return () => {
      seen.current = null;
      window.clearTimeout(timer);
    };
  }, [frame]);

  if (!previous || !current || !keys || previous.session !== current.session) return { heading, since: null };
  const changes = changedGroups(previous, current, ids, keys.groups);
  return { heading, since: {
    at: previous.at, from: previous.through, to: current.through,
    changes, activity: recentActivity(previous, movement),
  } };
}
