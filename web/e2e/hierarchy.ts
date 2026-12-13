import type { Page } from "@playwright/test";
import { boardState, serveBoard } from "./board";

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();

const pr = (repo: string, number: number, verdict: string, state = "open") => ({
  url: `https://github.com/acme/${repo}/pull/${number}`,
  number,
  state,
  verdict,
});

function ticket(repo: string, n: number, title: string, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${repo}-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
    ...extra,
  };
}

function card(id: string, kind: string, repo: string, n: number, text: string, options: string[]) {
  return {
    repo: `acme/${repo}`,
    project: null,
    id,
    kind,
    label: `${repo}#${n}`,
    ticket: `th-${repo}-${n}`,
    link: null,
    text,
    handle: `m-${id}`,
    options,
    at: ago(6),
    atLocal: "10:00",
    token: `tok-${id}`,
  };
}

export const ASKS = [
  card("c1", "gate", "widgets", 13, "Merge https://github.com/acme/widgets/pull/82 at d4db97c?", ["merge", "hold"]),
  card("c2", "question", "gizmo", 30, "Does gizmo#29 already cover this CI timeout?", ["close as duplicate of gizmo#29", "launch anyway", "hold"]),
];

export function hierarchyTree() {
  return [
    ticket("widgets", 12, "Port the panes to the workbench", {
      status: "running",
      workers: [
        { thread: "w-m1", label: "widgets#12 PR 1/3", status: "idle", done: true, pr: pr("widgets", 60, "merged", "merged"), upAt: ago(40) },
        { thread: "w-12", label: "widgets#12 PR 2/3", status: "running", step: { n: 2, of: 3 }, pr: pr("widgets", 81, "ready"), humanTitle: "Port the panes", upAt: ago(4) },
      ],
    }),
    ticket("widgets", 13, "Merge the pane registry", { parentIssue: "acme/widgets#12", pr: pr("widgets", 82, "ready") }),
    ticket("gizmo", 30, "Save-all tests time out on CI", { pr: pr("gizmo", 90, "draft") }),
    ticket("gizmo", 31, "Wait for the parser release", { status: "waiting", lastProgressAt: ago(400), upAt: ago(400) }),
    ticket("ledger", 40, "Reconcile outstanding orders", { lastProgressAt: ago(300), upAt: ago(300) }),
    ticket("relay", 50, "Rebuild the inventory snapshot", {
      status: "running",
      workers: [{ thread: "w-50", label: "relay#50 PR 1/1", status: "failed", pr: pr("relay", 70, "checksFailing"), upAt: ago(20) }],
    }),
    ticket("relay", 51, "Read saved theme settings", { status: "running", pr: pr("relay", 71, "open") }),
  ];
}

export function hierarchyBoard(asks: readonly object[] = ASKS) {
  const tree = hierarchyTree();
  return {
    ...boardState([...asks]),
    tree,
    counts: { cards: asks.length, tickets: tree.length, running: 3, settled: 0, newIssues: 0 },
    openTickets: tree.length,
  };
}

export async function serveHierarchy(page: Page, state: object = hierarchyBoard()): Promise<void> {
  await serveBoard(page, state);
}

export const STRUCTURAL: readonly (readonly [string, string])[] = [
  [".ix-row, .ix-group, .ix-quiet, .ix-sub, .ix-gone, .pr-row, .pr-group, .ini-tab th, .ini-tab td, .ini-tab tr", "bottom"],
  [".ini-inv-row", "top"],
  [".mark.spill:is(.s-need, .s-fail, .s-alert, .s-pause), .ix-holds, .ix-err", "top,right,bottom,left"],
  ["article.nc, .nc-answer, .nc-pr, .nc-custom, .nc-input, .all-clear", "top,right,bottom,left"],
  ["button, input, select, textarea", "top,right,bottom,left"],
];

export const NAV_AMBER = '.vtab[aria-selected="true"], .side-item[aria-current="page"], .hbtn.is-go';
export const ATTENTION_AMBER = '.vtab-n[data-hot], [data-pane="needs"] .pane-count, .side-count[data-urgency="gate"], .side-gate, .pane-signal.is-gate, .mark.s-need, .ask-link, .ini-bar .g-need';

export interface Paint {
  where: string;
  text: string;
  what: string;
}

export async function strayBorders(page: Page, allowed = STRUCTURAL): Promise<Paint[]> {
  return page.evaluate(
    (ok) => {
      const label = (el: Element) => `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}`;
      const out: { where: string; text: string; what: string }[] = [];
      const sides = ["top", "right", "bottom", "left"];
      for (const el of document.querySelectorAll<HTMLElement>("[data-pane] .pane-body *")) {
        const r = el.getBoundingClientRect();
        if (r.width < 1 || r.height < 1 || el.closest("[hidden], .sr")) continue;
        const s = getComputedStyle(el);
        if (s.visibility === "hidden" || s.display === "none") continue;
        const drawn = sides.filter((d) => {
          const w = parseFloat(s.getPropertyValue(`border-${d}-width`));
          const style = s.getPropertyValue(`border-${d}-style`);
          const color = s.getPropertyValue(`border-${d}-color`);
          return w > 0 && style !== "none" && style !== "hidden" && !/rgba\([^)]*,\s*0\)|transparent/.test(color);
        });
        const inset = /inset/.test(s.boxShadow) && !el.matches(":focus-visible");
        if (!drawn.length && !inset) continue;
        if (!inset && ok.some(([sel, room]) => el.matches(sel) && drawn.every((d) => room.split(",").includes(d)))) continue;
        out.push({ where: label(el), text: (el.textContent ?? "").trim().slice(0, 30), what: inset ? "inset shadow" : drawn.join(",") });
      }
      return out;
    },
    allowed,
  );
}

export async function strayAmber(page: Page, allowed: string): Promise<Paint[]> {
  return page.evaluate(
    (ok) => {
      const label = (el: Element) => `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}`;
      const probe = document.createElement("span");
      document.body.append(probe);
      const resolve = (v: string) => {
        probe.style.color = `var(${v})`;
        return getComputedStyle(probe).color;
      };
      const exact = new Set(["--ochre", "--need", "--ochre-bg", "--ochre-bd", "--go", "--go-hover", "--need-fill"].map(resolve));
      probe.remove();
      const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
      const inBand = (c: string) => {
        ctx.clearRect(0, 0, 1, 1);
        ctx.fillStyle = "#000";
        ctx.fillStyle = c;
        ctx.fillRect(0, 0, 1, 1);
        const [r8 = 0, g8 = 0, b8 = 0, a8 = 0] = ctx.getImageData(0, 0, 1, 1).data;
        if (a8 < 77) return false;
        const [r, g, b] = [r8, g8, b8].map((v) => {
          const x = v / 255;
          return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
        }) as [number, number, number];
        const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
        const mm = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
        const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
        const A = 1.9779984951 * l - 2.428592205 * mm + 0.4505937099 * s;
        const B = 0.0259040371 * l + 0.7827717662 * mm - 0.808675766 * s;
        const hue = (Math.atan2(B, A) * 180) / Math.PI;
        return Math.hypot(A, B) >= 0.06 && (hue + 360) % 360 >= 58 && (hue + 360) % 360 <= 95;
      };
      const amber = { has: (c: string) => exact.has(c) || inBand(c) };
      const out: { where: string; text: string; what: string }[] = [];
      for (const el of document.querySelectorAll<Element>(".app *")) {
        if (el instanceof SVGElement && !(el instanceof SVGSVGElement)) continue;
        const r = el.getBoundingClientRect();
        if (r.width < 1 || r.height < 1 || r.bottom < 0 || r.top > innerHeight || r.right < 0 || r.left > innerWidth) continue;
        if (el.closest("[hidden], .sr, .brand-mark")) continue;
        const s = getComputedStyle(el);
        if (s.visibility === "hidden" || Number(s.opacity) < 0.1) continue;
        const own = el instanceof SVGSVGElement || [...el.childNodes].some((n) => (n.nodeType === Node.TEXT_NODE && (n.textContent ?? "").trim() !== "") || n instanceof SVGSVGElement);
        const hits: string[] = [];
        if (own && amber.has(s.color)) hits.push("color");
        if (amber.has(s.backgroundColor)) hits.push("background");
        const painted = (v: string) => v.match(/(?:rgba?|hsla?|hwb|oklab|oklch|lab|lch|color)\([^)]*\)/g) ?? [];
        if (painted(s.backgroundImage).some((c) => amber.has(c))) hits.push("background-image");
        for (const d of ["top", "right", "bottom", "left"]) {
          if (parseFloat(s.getPropertyValue(`border-${d}-width`)) > 0 && s.getPropertyValue(`border-${d}-style`) !== "none" && amber.has(s.getPropertyValue(`border-${d}-color`))) hits.push(`border-${d}`);
        }
        if (painted(s.boxShadow).some((c) => amber.has(c))) hits.push("shadow");
        if (!hits.length || el.closest(ok)) continue;
        out.push({ where: label(el), text: (el.textContent ?? "").trim().slice(0, 30), what: hits.join(",") });
      }
      return out;
    },
    allowed,
  );
}

export async function colorOnlyAlarms(page: Page): Promise<Paint[]> {
  return page.evaluate(() => {
    const label = (el: Element) => `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}`;
    const probe = document.createElement("span");
    document.body.append(probe);
    const resolve = (v: string) => {
      probe.style.color = `var(${v})`;
      return getComputedStyle(probe).color;
    };
    const alarm = new Set(["--fail", "--pause", "--red", "--violet"].map(resolve));
    probe.remove();
    const seen = (el: Element) => {
      const r = el.getBoundingClientRect();
      if (r.width < 4 || r.height < 4 || el.closest("[hidden], .sr")) return false;
      for (let n: Element | null = el; n; n = n.parentElement) {
        const s = getComputedStyle(n);
        if (s.visibility === "hidden" || s.display === "none" || Number(s.opacity) < 0.1 || (n.matches(".mark-w") && s.clipPath !== "none")) return false;
      }
      return true;
    };
    const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    const alpha = (c: string) => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = "#000";
      ctx.fillStyle = c;
      ctx.fillRect(0, 0, 1, 1);
      return ctx.getImageData(0, 0, 1, 1).data[3]! / 255;
    };
    const drawn = (ico: Element | null) =>
      !!ico &&
      seen(ico) &&
      [...ico.querySelectorAll("path, circle, rect, line, polyline, polygon, ellipse")].some((g) => {
        for (let n: Element | null = g; n && n !== ico; n = n.parentElement) {
          const s = getComputedStyle(n);
          if (s.visibility === "hidden" || s.display === "none" || Number(s.opacity) < 0.1) return false;
        }
        if (g instanceof SVGGeometryElement && !(g.getTotalLength() > 0)) return false;
        const s = getComputedStyle(g);
        const stroke = s.stroke !== "none" && parseFloat(s.strokeWidth) > 0 && Number(s.strokeOpacity) * alpha(s.stroke) >= 0.1;
        const fill = s.fill !== "none" && Number(s.fillOpacity) * alpha(s.fill) >= 0.1;
        return stroke || fill;
      });
    const out: { where: string; text: string; what: string }[] = [];
    for (const row of document.querySelectorAll(":is([data-pane] .pane-body) :is(.ix-row, .ix-hd, .pr-row, .pr-hd, .ini-inv-row, tr[data-init])")) {
      if (!seen(row)) continue;
      const tinted = [...row.querySelectorAll("*")].filter((el) => seen(el) && alarm.has(getComputedStyle(el).color));
      if (!tinted.length) continue;
      const marks = [...row.querySelectorAll(".mark:is(.s-fail, .s-alert, .s-pause)")];
      const shape = marks.some((m) => drawn(m.querySelector(".mark-ico")));
      const word = marks.some((m) => { const w = m.querySelector(".mark-w"); return !!w && seen(w) && (w.textContent ?? "").trim().length > 1; });
      const half = marks.filter((m) => {
        if (!m.matches(".spill") || !seen(m)) return false;
        const ico = m.querySelector(".mark-ico");
        const w = m.querySelector(".mark-w");
        return !(drawn(ico) && w && seen(w) && /\p{L}{2}/u.test(w.textContent ?? ""));
      });
      if (shape && word && !half.length) continue;
      const what = [shape ? "" : "no shape", word ? "" : "no word", half.length ? "a pill without its shape and word" : ""];
      out.push({ where: label(row), text: (row.textContent ?? "").trim().slice(0, 40), what: what.filter(Boolean).join(", ") });
    }
    return out;
  });
}

export async function unequalAnswers(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const out: string[] = [];
    for (const tile of document.querySelectorAll("article.nc")) {
      const looks = [...tile.querySelectorAll<HTMLElement>(".nc-answer")]
        .filter((b) => b.getBoundingClientRect().width > 0)
        .map((b) => {
          const s = getComputedStyle(b);
          const text = [b, ...b.querySelectorAll<HTMLElement>("*")]
            .filter((el) => [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && (n.textContent ?? "").trim() !== ""))
            .map((el) => {
              const t = getComputedStyle(el);
              return `${el.className}:${t.fontSize}/${t.fontWeight}/${t.fontStyle}/${t.color}/${t.textDecorationLine}`;
            });
          return [s.fontSize, s.fontWeight, s.color, s.backgroundColor, s.backgroundImage, s.borderTopColor, s.borderTopWidth, Math.round(b.getBoundingClientRect().height), ...text].join(" ");
        });
      if (new Set(looks).size > 1) out.push(`${tile.getAttribute("data-card")}: ${[...new Set(looks)].join(" | ")}`);
    }
    return out;
  });
}

export async function faintIcons(page: Page, selector: string): Promise<string[]> {
  return page.evaluate((sel) => {
    const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    const rgba = (c: string) => {
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = "#000";
      ctx.fillStyle = c;
      ctx.fillRect(0, 0, 1, 1);
      return [...ctx.getImageData(0, 0, 1, 1).data];
    };
    const lum = (c: number[]) =>
      c
        .slice(0, 3)
        .map((v) => v / 255)
        .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
        .reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i]!, 0);
    const out: string[] = [];
    for (const el of document.querySelectorAll<HTMLElement>(sel)) {
      const r = el.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) continue;
      const layers: number[][] = [];
      for (let n: Element | null = el; n; n = n.parentElement) {
        const s = getComputedStyle(n);
        const stop = /(?:rgba?|hsla?|hwb|oklab|oklch|lab|lch|color)\([^)]*\)/.exec(s.backgroundImage)?.[0];
        const paint = [...(stop ? [stop] : []), s.backgroundColor].map(rgba).filter((c) => c[3]! > 0);
        layers.push(...paint);
        if (paint.some((c) => c[3] === 255)) break;
      }
      let back = [255, 255, 255];
      for (const [r = 0, g = 0, b = 0, a8 = 255] of layers.reverse()) {
        const a = a8 / 255;
        back = [r * a + back[0]! * (1 - a), g * a + back[1]! * (1 - a), b * a + back[2]! * (1 - a)];
      }
      const [fr = 0, fg = 0, fb = 0, fa8 = 255] = rgba(getComputedStyle(el).color);
      const fa = fa8 / 255;
      const fore = [fr * fa + back[0]! * (1 - fa), fg * fa + back[1]! * (1 - fa), fb * fa + back[2]! * (1 - fa)];
      const [hi, lo] = [lum(fore), lum(back)].sort((a, b) => b - a);
      const ratio = (hi! + 0.05) / (lo! + 0.05);
      if (ratio < 3) out.push(`${el.className} ${ratio.toFixed(2)}`);
    }
    return out;
  }, selector);
}
