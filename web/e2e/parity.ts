import type { Page } from "@playwright/test";
import { boardState, serveBoard } from "./board";

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();
const gid = (n: number) => `acme/widgets#${n}`;
const pr = (n: number, state = "open", verdict = "review") => ({ url: `https://github.com/acme/widgets/pull/${n}`, number: n, state, verdict });

function ticket(n: number, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${n}`,
    label: `widgets#${n}`,
    issue: `acme/widgets#${n}`,
    repo: "acme/widgets",
    title: `Ticket ${n} with a title long enough to wrap on a phone`,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(10),
    lastProgressAt: ago(10),
    activeSlots: 1,
    link: `https://app.t3.codes/threads/p/th-${n}`,
    ...extra,
  };
}

function card(id: string, kind: string, n: number, text: string, options: string[] = []) {
  return {
    repo: "acme/widgets",
    project: null,
    id,
    kind,
    label: `widgets#${n}`,
    ticket: `th-${n}`,
    link: `https://app.t3.codes/threads/p/th-${n}`,
    text,
    handle: `m-${id}`,
    options,
    at: ago(4),
    atLocal: "10:00",
    token: `tok-${id}`,
  };
}

function newIssue(id: string, number: number, title: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    url: `https://github.com/acme/widgets/issues/${number}`,
    repo: "acme/widgets",
    number,
    label: `widgets#${number}`,
    title,
    note: null,
    thread: "th-a",
    threadLink: "https://app.t3.codes/threads/p/th-a",
    threadTitle: "Fix flaky sync",
    at: ago(5),
    atLocal: "10:00 MST",
    dismissed: false,
    dismissedAt: null,
    dismissedAtLocal: null,
    restoredAt: null,
    coveredBy: [],
    disposition: "triage",
    reason: "open",
    why: "Open on GitHub, and nothing on the board covers it.",
    route: null,
    ...extra,
  };
}

function node(n: number, extra: Record<string, unknown> = {}) {
  return {
    id: gid(n),
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Widget issue ${n}`,
    state: "open",
    tracked: true,
    labels: [],
    priority: null,
    milestone: null,
    track: "core",
    trackBy: "label",
    parent: null,
    subIssues: [],
    moreSubIssues: false,
    blockedBy: [],
    moreBlockers: false,
    unlocks: [],
    flowList: null,
    ready: false,
    external: false,
    ticket: null,
    warnings: [],
    ...extra,
  };
}

function queued(n: number, title: string) {
  return { repo: "acme/widgets", number: n, label: `widgets#${n}`, url: `https://github.com/acme/widgets/issues/${n}`, title, priority: null, milestone: null, createdAt: ago(60), parent: null, unblockedBy: [] };
}

export function parityFlow() {
  const nodes = [
    node(31, { unlocks: [gid(32)], ready: true, flowList: "queue" }),
    node(32, { blockedBy: [gid(31)], flowList: "blocked" }),
    node(33, { track: "epic-a", trackBy: "epic", subIssues: [gid(34)] }),
    node(34, { track: "epic-a", trackBy: "epic", parent: gid(33) }),
  ];
  const edges = [
    { from: gid(32), to: gid(31), kind: "blockedBy", source: "github" },
    { from: gid(34), to: gid(33), kind: "parent", source: "github" },
  ];
  return {
    enabled: true,
    launch: "ask",
    maxTickets: 2,
    maxTicketsTotal: 4,
    active: 1,
    free: 1,
    running: [],
    queue: [queued(31, "Ready to launch")],
    blocked: [{ ...queued(32, "Waits on the parser"), blockers: [{ repo: "acme/widgets", number: 31, label: "widgets#31", url: "https://github.com/acme/widgets/issues/31", title: "Ready to launch" }], moreBlockers: false, external: false }],
    skipped: [],
    runs: [],
    graph: { nodes, edges, warnings: [] },
  };
}

export function parityBoard() {
  const cards = [
    card("c1", "gate", 12, "Merge #81 at d4db97c?\nChecks are green.", ["merge", "hold"]),
    card("c2", "blocker", 14, "Sign in to GitHub again. The token expired."),
    card("c3", "question", 15, "Should the export include archived rows?", ["yes", "no"]),
  ];
  const tree = [
    ticket(12, { status: "running", workers: [{ thread: "w-12", label: "widgets#12 PR 1/2", status: "running", pr: pr(81), upAt: ago(4) }] }),
    ticket(14, { status: "waiting" }),
    ticket(15, { pr: pr(84, "open", "draft") }),
    ticket(16, { done: true, title: "Add retry", pr: pr(80, "merged") }),
  ];
  return {
    ...boardState(cards),
    flow: true,
    tree,
    feed: [
      { handle: "f2", label: "widgets#12 PR 1/2", ticket: "th-12", ticketLabel: "widgets#12", head: "Checks green on [[pr:widgets#81]]", kind: "note", iso: ago(2), at: "10:02", repo: "acme/widgets" },
      { handle: "f1", label: "widgets#15", ticket: "th-15", ticketLabel: "widgets#15", head: "Opened a draft", kind: "note", iso: ago(8), at: "09:56", repo: "acme/widgets" },
    ],
    asks: [{ id: "a1", question: "Is CI green?", status: "answered", answer: "Yes, **all** checks passed." }],
    settled: {
      tickets: [{ ...ticket(5, { title: "Old work", done: true }), settledIso: ago(90), settledAt: "08:30" }],
      asks: [{ id: "a2", question: "How do I deploy?", answer: "Use the **tag** workflow.", link: "https://app.t3.codes/threads/p/th-a2" }],
    },
    newIssues: [newIssue("n1", 21, "Add retry to the sync loop"), newIssue("n2", 22, "Document the export API", { note: "Filed from **review**." })],
    dismissedIssues: [],
    counts: { cards: cards.length, tickets: 4, running: 1, settled: 2, newIssues: 2 },
    openTickets: 3,
  };
}

export function crossRepoBoard(epic: string | null = null) {
  const base = parityBoard();
  const gate = { ...card("c9", "gate", 48, `Checks are green.\n**ACTION NEEDED:** merge #807 at head abc1234: reply "merge", or review it first, here: https://github.com/acme/storefront/pull/807`, ["merge", "hold"]), repo: "acme/catalog", label: "catalog#48" };
  const away = { ...pr(807, "open", "ready"), url: "https://github.com/acme/storefront/pull/807" };
  const t48 = ticket(48, {
    label: "catalog#48",
    issue: "acme/catalog#48",
    repo: "acme/catalog",
    title: "Move pricing rules into the storefront",
    status: "running",
    parentIssue: epic,
    progress: { step: 7, of: 8, merged: 6 },
    workers: [{ thread: "w-48", label: "catalog#48 PR 7/8", status: "idle", gate: true, pr: away, upAt: ago(3), step: { n: 7, of: 8 } }],
  });
  const cards = [gate, ...base.cards];
  return { ...base, cards, tree: [t48, ...base.tree], counts: { ...base.counts, cards: cards.length, tickets: base.counts.tickets + 1 }, openTickets: base.openTickets + 1 };
}

export async function serveCrossRepo(page: Page, epic: string | null = null): Promise<void> {
  await serveParity(page);
  await serveBoard(page, crossRepoBoard(epic));
}

export async function serveParity(page: Page): Promise<void> {
  await serveBoard(page, parityBoard());
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: parityFlow() }));
  await page.route(/\/api\/usage-stats/, (route) => route.fulfill({ status: 200, json: { mode: "off", members: [], warnings: [], window: "24h" } }));
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {} } }));
  await page.route(/\/api\/(message|cards)\//, (route) => route.fulfill({ status: 200, json: { body: "Checks are **green**.", message: "" } }));
}

export async function setPrefs(page: Page, theme: string, skin: string): Promise<void> {
  await page.addInitScript(
    ([t, s]) => {
      try {
        localStorage.setItem("t3board.theme", t);
        localStorage.setItem("t3board.layout", s);
      } catch {
        return;
      }
    },
    [theme, skin] as const,
  );
}

export interface ContrastMiss {
  text: string;
  ratio: number;
  need: number;
  where: string;
}

export async function contrastMisses(page: Page, scope: string): Promise<ContrastMiss[]> {
  return page.evaluate((sel) => {
    const parse = (c: string): number[] => {
      const srgb = /color\(srgb ([\d.e-]+) ([\d.e-]+) ([\d.e-]+)(?: \/ ([\d.]+))?\)/.exec(c);
      if (srgb) return [Number(srgb[1]) * 255, Number(srgb[2]) * 255, Number(srgb[3]) * 255, srgb[4] === undefined ? 1 : Number(srgb[4])];
      const rgb = /rgba?\(([\d.]+),? ([\d.]+),? ([\d.]+)(?:,? \/? ?([\d.]+))?\)/.exec(c);
      if (!rgb) return [0, 0, 0, 0];
      return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3]), rgb[4] === undefined ? 1 : Number(rgb[4])];
    };
    const lum = (c: number[]) =>
      c
        .slice(0, 3)
        .map((v) => v / 255)
        .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
        .reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i]!, 0);
    const ratio = (el: Element) => {
      const layers: number[][] = [];
      for (let n: Element | null = el; n; n = n.parentElement) {
        const bg = parse(getComputedStyle(n).backgroundColor);
        if ((bg[3] ?? 0) > 0) layers.push(bg);
        if ((bg[3] ?? 0) >= 1) break;
      }
      let under = [255, 255, 255];
      for (const [r = 0, g = 0, b = 0, a = 1] of layers.reverse()) under = [r * a + under[0]! * (1 - a), g * a + under[1]! * (1 - a), b * a + under[2]! * (1 - a)];
      const [fr = 0, fg = 0, fb = 0, fa = 1] = parse(getComputedStyle(el).color);
      const fore = [fr * fa + under[0]! * (1 - fa), fg * fa + under[1]! * (1 - fa), fb * fa + under[2]! * (1 - fa)];
      const [hi, lo] = [lum(fore), lum(under)].sort((a, b) => b - a);
      return (hi! + 0.05) / (lo! + 0.05);
    };
    const visible = (el: Element) => {
      const r = el.getBoundingClientRect();
      if (r.width < 1 || r.height < 1 || r.bottom < 0 || r.right < 0 || r.top > innerHeight || r.left > innerWidth) return false;
      if (el.closest("[hidden], [aria-hidden='true'], [inert], .sr, [disabled], [aria-disabled='true'], [data-gone], .nc-stale")) return false;
      for (let n: Element | null = el; n; n = n.parentElement) {
        const s = getComputedStyle(n);
        if (s.visibility === "hidden" || s.display === "none" || Number(s.opacity) < 0.1) return false;
      }
      return true;
    };
    const out: { text: string; ratio: number; need: number; where: string }[] = [];
    for (const root of document.querySelectorAll(sel)) {
      for (const el of root.querySelectorAll("*")) {
        if (el instanceof SVGElement) continue;
        const own = [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && (n.textContent ?? "").trim() !== "");
        if (!own || !visible(el)) continue;
        const s = getComputedStyle(el);
        const px = parseFloat(s.fontSize);
        const large = px >= 24 || (px >= 18.66 && Number(s.fontWeight) >= 700);
        const need = large ? 3 : 4.5;
        const r = ratio(el);
        if (r + 0.005 < need) out.push({ text: (el.textContent ?? "").trim().slice(0, 40), ratio: Math.round(r * 100) / 100, need, where: el.className.toString().slice(0, 40) || el.tagName });
      }
    }
    return out;
  }, scope);
}

export async function overflow(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out: string[] = [];
    if (document.documentElement.scrollWidth > innerWidth + 1) out.push(`page ${document.documentElement.scrollWidth} > ${innerWidth}`);
    for (const body of document.querySelectorAll<HTMLElement>("[data-pane] .pane-body")) {
      const pane = body.closest<HTMLElement>("[data-pane]")?.dataset.pane ?? "";
      if (pane === "graph" || body.closest("[hidden]") || body.clientWidth === 0) continue;
      if (body.scrollWidth > body.clientWidth + 1) out.push(`${pane} ${body.scrollWidth} > ${body.clientWidth}`);
    }
    return out;
  });
}

export async function overlaps(page: Page, scope: string): Promise<string[]> {
  return page.evaluate((sel) => {
    const boxes = [...document.querySelectorAll<HTMLElement>(`:is(${sel}) :is(button, a[href], input, select)`)]
      .filter((el) => !el.closest("[hidden], .sr, .skips") && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden")
      .map((el) => ({ el, r: el.getBoundingClientRect() }))
      .filter(({ r }) => r.width > 0 && r.height > 0);
    const out: string[] = [];
    for (let i = 0; i < boxes.length; i++) {
      for (let j = i + 1; j < boxes.length; j++) {
        const a = boxes[i]!;
        const b = boxes[j]!;
        if (a.el.contains(b.el) || b.el.contains(a.el)) continue;
        const x = Math.min(a.r.right, b.r.right) - Math.max(a.r.left, b.r.left);
        const y = Math.min(a.r.bottom, b.r.bottom) - Math.max(a.r.top, b.r.top);
        if (x > 2 && y > 2) out.push(`${a.el.getAttribute("aria-label") ?? a.el.textContent?.trim()} / ${b.el.getAttribute("aria-label") ?? b.el.textContent?.trim()}`);
      }
    }
    return out;
  }, scope);
}
