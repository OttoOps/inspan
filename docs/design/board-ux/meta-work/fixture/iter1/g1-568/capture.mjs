import { createRequire } from "node:module";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const [webDir, base, statePath, layout, out] = process.argv.slice(2);
const require = createRequire(resolve(webDir, "package.json"));
const { chromium } = require("playwright");

const CLOCK = "2026-11-19T00:26:30Z";
const BUILTINS = [
  ["stacked-dispatch", "Stacked Dispatch"],
  ["classic-3-column", "Classic 3-Column"],
  ["split-triage", "Split Triage"],
];

function filled(raw) {
  const tree = raw.tree ?? [];
  for (const t of tree) {
    for (const w of t.workers ?? []) {
      const m = /\/pull\/(\d+)/.exec(w.pr?.url ?? "");
      if (m) w.pr.number = Number(m[1]);
    }
  }
  const open = tree.filter((t) => !t.done).length;
  return {
    rev: 1,
    contexts: [],
    newIssues: [],
    dismissedIssues: [],
    flow: false,
    flowTriage: null,
    flowMaxTickets: null,
    maxTicketsTotal: 8,
    maxActiveWork: 8,
    openTickets: open,
    capacity: {
      slotsUsed: open,
      slotsCap: 8,
      slotsFree: Math.max(0, 8 - open),
      activeWorkUsed: 0,
      activeWorkCap: 8,
      activeWorkFree: 8,
      activeRunningWorkers: 0,
      waitingPersonOpenTickets: raw.cards.filter((c) => c.ticket).length,
      waitingPersonLaunchOffers: 0,
    },
    stallThresholdMins: 240,
    routing: null,
    ...raw,
    tree,
    service: { undoSecs: 5, ...raw.service },
  };
}

const state = filled(JSON.parse(readFileSync(statePath, "utf8")));
const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 2000, height: 1250 }, colorScheme: "dark", deviceScaleFactor: 1 });
const page = await context.newPage();
await page.clock.setFixedTime(new Date(CLOCK));
await page.addInitScript(
  ([skin, data]) => {
    localStorage.setItem("t3board.theme", "system");
    localStorage.setItem("t3board.density", "comfortable");
    localStorage.setItem("t3board.layout", skin);
    class HeldEventSource extends EventTarget {
      onerror = null;
      readyState = 1;
      constructor(url) {
        super();
        this.url = url;
        setTimeout(() => this.dispatchEvent(new MessageEvent("state", { data })), 0);
      }
      close() {
        this.readyState = 2;
      }
    }
    Object.assign(window, { EventSource: HeldEventSource });
  },
  [layout, JSON.stringify(state)],
);
await page.route(/\/api\/state/, (r) => r.fulfill({ status: 200, json: state }));
await page.route(/\/api\/(flow|usage-stats)/, (r) => r.fulfill({ status: 200, json: {} }));
await page.route(/\/api\/board\/layouts/, (r) =>
  r.fulfill({
    status: 200,
    json: {
      version: 1,
      defaultPreset: "stacked-dispatch",
      maxBytes: 262144,
      buckets: [],
      presets: BUILTINS.map(([id, name]) => ({ id, name, builtin: true, bucket: null, layout: null, updatedAt: null })),
      discarded: [],
    },
  }),
);
await page.goto(base);
const tiles = page.locator('[data-pane="needs"] article.nc');
await tiles.first().waitFor();
await page.getByText("Live", { exact: true }).first().waitFor();

const floor = await tiles.evaluateAll((els, cards) => {
  const vw = innerWidth;
  const vh = innerHeight;
  return els.map((el) => {
    const id = el.getAttribute("data-card");
    const card = cards.find((c) => c.id === id);
    const r = el.getBoundingClientRect();
    const port = el.closest(".pane-body")?.getBoundingClientRect() ?? { top: 0, left: 0, bottom: vh, right: vw };
    const answers = [...el.querySelectorAll(".nc-answer")];
    const num = el.querySelector(".nc-num")?.textContent ?? "";
    return {
      id,
      label: card?.label ?? null,
      inView: r.top >= Math.max(0, port.top) && r.left >= Math.max(0, port.left) && r.bottom <= Math.min(vh, port.bottom) && r.right <= Math.min(vw, port.right),
      number: num,
      numberMatches: !!card?.label && card.label.endsWith(num),
      answers: answers.map((a) => a.textContent),
      answersMatch: JSON.stringify(answers.map((a) => a.textContent)) === JSON.stringify(card?.options ?? []),
      enabled: answers.every((a) => a.getAttribute("aria-disabled") !== "true" && !a.disabled),
    };
  });
}, state.cards);
const pass = floor.length === state.cards.length && floor.every((f) => f.inView && f.numberMatches && f.answersMatch && f.enabled);
await page.screenshot({ path: out });
writeFileSync(out.replace(/\.png$/, "-floor.json"), JSON.stringify({ layout, clock: CLOCK, pass, tiles: floor }, null, 2) + "\n");
await browser.close();
console.log(`${layout}: floor ${pass ? "pass" : "FAIL"}, ${floor.length} tiles, wrote ${out}`);
if (!pass) process.exit(1);
