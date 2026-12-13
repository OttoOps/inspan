import { expect, test, type Page } from "@playwright/test";
import { fromMenu, holdStream, liveStream, pane, watchCsp } from "./board";
import {
  ASKS,
  ATTENTION_AMBER,
  colorOnlyAlarms,
  faintIcons,
  hierarchyBoard,
  hierarchyTree,
  NAV_AMBER,
  serveHierarchy,
  strayAmber,
  strayBorders,
  unequalAnswers,
} from "./hierarchy";
import { contrastMisses, overflow, setPrefs } from "./parity";
import { FakeThemes, resolved } from "./themes";
import type { ThemeFile } from "../src/theme/schema";

let violations: (() => Promise<string[]>) | null = null;

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const DESKTOP = [
  { width: 1280, height: 800 },
  { width: 1440, height: 900 },
  { width: 1920, height: 1080 },
] as const;
const PHONE = { width: 390, height: 844 } as const;
const THEMES = ["dark", "light", "custom"] as const;
type Theme = (typeof THEMES)[number];

const TABS = { needs: /^Needs you/, initiatives: /^Initiatives/, issues: /^Issues/, prs: /^PRs/ } as const;

interface Open {
  width: number;
  height: number;
  theme?: Theme;
  skin?: "dispatch" | "workspace";
  state?: object;
  live?: boolean;
  themes?: FakeThemes;
}

async function open(page: Page, { width, height, theme = "dark", skin = "dispatch", state = hierarchyBoard(), live = false, themes }: Open) {
  violations = await watchCsp(page);
  await page.setViewportSize({ width, height });
  await setPrefs(page, theme === "light" ? "light" : "dark", skin);
  await serveHierarchy(page, state);
  if (themes) await themes.serve(page);
  else if (theme === "custom") await new FakeThemes({ light: "quay-night", dark: "quay-night" }).serve(page);
  const emit = live ? await liveStream(page, state) : (await holdStream(page, state), null);
  await page.goto("./");
  await expect(page.locator("html")).toHaveAttribute("data-layout", skin);
  await expect(pane(page, "needs")).toBeVisible();
  if (theme === "custom") await expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--theme-canvas").trim())).toBe("#101820");
  return emit;
}

async function settle(page: Page) {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await page.waitForTimeout(120);
}

async function audit(page: Page, label: string, amber = `${NAV_AMBER}, ${ATTENTION_AMBER}`) {
  await settle(page);
  expect.soft(await strayBorders(page), `${label}: borders outside rows, controls and attention frames`).toEqual([]);
  expect.soft(await strayAmber(page, amber), `${label}: amber outside attention and active navigation`).toEqual([]);
  expect.soft(await colorOnlyAlarms(page), `${label}: stalls and failures need a shape and a word`).toEqual([]);
  expect.soft(await unequalAnswers(page), `${label}: answers of one ask share one weight`).toEqual([]);
  expect.soft(await contrastMisses(page, ".app"), `${label}: AA contrast`).toEqual([]);
  expect.soft(await overflow(page), `${label}: nothing scrolls sideways`).toEqual([]);
}

async function eachPane(page: Page, phone: boolean, label: string, check: (where: string) => Promise<void>) {
  if (!phone) return check(label);
  const bar = page.getByRole("tablist", { name: "Board sections" });
  for (const [id, name] of Object.entries(TABS)) {
    await bar.getByRole("tab", { name }).click();
    await expect(pane(page, id)).toBeVisible();
    await check(`${label} ${id}`);
  }
}

async function expectedWaitIsNotFailure(page: Page) {
  const row = pane(page, "issues").locator('.ix-row[data-key="th-gizmo-31"]');
  await row.scrollIntoViewIfNeeded();
  await expect(row.locator(".ix-mk [data-mark]")).toHaveAttribute("data-mark", "wait");
  await expect(row.locator(".mark:is(.s-fail, .s-alert, .s-pause)")).toHaveCount(0);
  await expect(pane(page, "initiatives").locator('[data-inv*="gizmo"]')).toHaveCount(0);
}

for (const size of [...DESKTOP, PHONE]) {
  const phone = size === PHONE;
  for (const theme of THEMES) {
    const name = `${size.width}x${size.height} ${theme}`;
    test(`holds the Dispatch hierarchy at ${name}`, async ({ page, isMobile }) => {
      test.skip(isMobile !== phone, phone ? "the phone size runs on the phone project" : "desktop sizes run on the desktop project");
      await open(page, { ...size, theme });
      await expect(pane(page, "needs").locator("article.nc")).toHaveCount(ASKS.length);
      await eachPane(page, phone, name, (where) => audit(page, where));
      if (phone) await page.getByRole("tablist", { name: "Board sections" }).getByRole("tab", { name: TABS.issues }).click();
      await expectedWaitIsNotFailure(page);
    });
  }
}

test("marks a stall and a failure with a shape and a word, apart from an expected wait", async ({ page, isMobile }) => {
  test.skip(isMobile, "the desktop dock shows every pane at once");
  await open(page, { width: 1440, height: 900 });
  const init = pane(page, "initiatives");
  await expect(init.locator('[data-inv="silent:repo:acme/ledger"] .ini-inv-why [data-mark]')).toHaveAttribute("data-mark", "pause");
  await expect(init.locator('[data-inv="silent:repo:acme/ledger"] .ini-inv-why')).toHaveText("Silent 5h");
  await expect(init.locator('[data-inv^="failed:"] .ini-inv-why [data-mark]')).toHaveAttribute("data-mark", "fail");
  await expect(init.locator('[data-inv^="failed:"] .ini-inv-why')).toHaveText(/^Worker failed/);
  const failed = pane(page, "issues").locator('.ix-row[data-key="th-relay-50"]');
  await expect(failed.locator(".ix-side .mark.s-fail .mark-w")).toHaveText(/^failed$/i);
  const pill = await failed.locator(".ix-side .mark.s-fail").evaluate((el) => getComputedStyle(el).borderTopStyle);
  expect(pill).toBe("solid");
  const healthy = pane(page, "issues").locator('.ix-row[data-key="th-relay-51"] .ix-side .mark.spill').first();
  expect(await healthy.evaluate((el) => [getComputedStyle(el).borderTopColor, getComputedStyle(el).backgroundColor])).toEqual(["rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"]);
  await expectedWaitIsNotFailure(page);
});

test("keeps amber off counts that do not count decisions", async ({ page, isMobile }) => {
  await open(page, isMobile ? { ...PHONE } : { width: 1440, height: 900 });
  const counts = isMobile ? page.getByRole("tablist", { name: "Board sections" }).locator(".side-count") : page.locator("[data-pane] .pane-count");
  await expect(counts.first()).toBeVisible();
  const urgency = await counts.evaluateAll((els) => els.map((el) => [el.closest("[data-pane], [role=tab]")?.getAttribute("data-pane") ?? el.closest("[role=tab]")?.id ?? "", el.getAttribute("data-urgency")]));
  const needs = urgency.filter(([id]) => /needs/.test(id ?? ""));
  const rest = urgency.filter(([id]) => !/needs/.test(id ?? ""));
  expect(needs.map(([, u]) => u)).toEqual(["gate"]);
  expect(rest.length).toBeGreaterThan(0);
  for (const [id, u] of rest) expect(u, `${id} count`).not.toBe("gate");
});

for (const phone of [false, true]) {
  test(`spends no amber on attention when no decision waits${phone ? " on a phone" : ""}`, async ({ page, isMobile }) => {
    test.skip(isMobile !== phone, phone ? "runs on the phone project" : "runs on the desktop project");
    const clear = hierarchyBoard([]);
    await open(page, { ...(phone ? PHONE : { width: 1440, height: 900 }), state: clear });
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(0);
    await eachPane(page, phone, "no decisions", async (where) => {
      await settle(page);
      expect.soft(await strayAmber(page, NAV_AMBER), `${where}: amber`).toEqual([]);
      expect.soft(await strayBorders(page), `${where}: borders`).toEqual([]);
      expect.soft(await colorOnlyAlarms(page), `${where}: stalls and failures`).toEqual([]);
      expect.soft(await contrastMisses(page, ".app"), `${where}: contrast`).toEqual([]);
    });
  });
}

for (const [width, height] of [
  [640, 400],
  [720, 450],
  [960, 540],
] as const) {
  test(`reflows at browser zoom, ${width}x${height} CSS px`, async ({ page, isMobile }) => {
    test.skip(isMobile, "zoom shrinks a desktop viewport");
    await open(page, { width, height });
    await eachPane(page, width <= 720, `zoom ${width}`, (where) => audit(page, where));
  });
}

test("shows a visible focus ring on every Dispatch control reached by Tab", async ({ page, isMobile }) => {
  test.skip(isMobile, "keyboard traversal is a desktop check");
  await open(page, { width: 1440, height: 900 });
  await page.locator("body").evaluate((b) => b.focus());
  const missing: string[] = [];
  const reached = new Set<string>();
  for (let i = 0; i < 120; i++) {
    await page.keyboard.press("Tab");
    const seen = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      const p = el?.closest<HTMLElement>("[data-pane]");
      if (!el || !p) return null;
      const s = getComputedStyle(el);
      const ring = (s.outlineStyle !== "none" && parseFloat(s.outlineWidth) >= 2) || /\d+px/.test(s.boxShadow);
      return { pane: p.dataset.pane ?? "", name: `${el.tagName.toLowerCase()}.${[...el.classList].join(".")} ${el.getAttribute("aria-label") ?? el.textContent?.trim().slice(0, 20)}`, ring };
    });
    if (!seen) continue;
    reached.add(seen.pane);
    if (!seen.ring) missing.push(`${seen.pane}: ${seen.name}`);
  }
  expect([...reached].sort()).toEqual(["initiatives", "issues", "needs", "prs"]);
  expect(missing).toEqual([]);
});

test("stops motion in the Dispatch panes when reduced motion is asked for", async ({ page, isMobile }) => {
  test.skip(isMobile, "the desktop dock shows every pane at once");
  await page.emulateMedia({ reducedMotion: "reduce" });
  const emit = await open(page, { width: 1440, height: 900, live: true });
  const tree = hierarchyTree();
  await emit!({ ...hierarchyBoard(), rev: 2, tree: [...tree, { ...tree[4]!, thread: "th-ledger-42", label: "ledger#42", issue: "acme/ledger#42", title: "Arrives during the check" }] });
  await expect(page.locator('[data-pane="issues"] .ix-row[data-key="th-ledger-42"]')).toBeAttached();
  await settle(page);
  const moving = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>("[data-pane] *")].flatMap((el) => {
      const s = getComputedStyle(el);
      const anim = s.animationName !== "none" && parseFloat(s.animationDuration) > 0;
      const trans = s.transitionDuration.split(",").some((d) => parseFloat(d) > 0);
      return anim || trans ? [`${el.tagName.toLowerCase()}.${[...el.classList].join(".")}`] : [];
    }),
  );
  expect(moving).toEqual([]);
});

test("keeps the hierarchy with text labels on", async ({ page, isMobile }) => {
  const size = isMobile ? PHONE : { width: 1280, height: 800 };
  await open(page, size);
  await fromMenu(page, "Show text labels");
  await expect(page.locator("html")).toHaveAttribute("data-labels", "on");
  await eachPane(page, isMobile, "text labels", (where) => audit(page, where));
  if (!isMobile) {
    const pause = pane(page, "issues").locator('.ix-row[data-key="th-relay-51"] .ix-act.icon-btn').first();
    await expect(pause).toContainText(/\w+/);
  }
});

for (const preset of ["Classic 3-Column", "Split Triage"] as const) {
  test(`keeps the hierarchy in the ${preset} layout`, async ({ page, isMobile }) => {
    test.skip(isMobile, "presets arrange the desktop dock");
    await open(page, { width: 1440, height: 900 });
    await fromMenu(page, "Edit layout");
    await page.getByLabel("Presets").selectOption({ label: preset });
    await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Done" }).click();
    await audit(page, preset);
  });
}

test("keeps the hierarchy in the Workspace skin and a custom theme", async ({ page, isMobile }) => {
  test.skip(isMobile, "the skin changes desktop chrome");
  await open(page, { width: 1440, height: 900, skin: "workspace", theme: "custom" });
  await audit(page, "workspace custom");
});

test("reports each hierarchy regression the audits guard against", async ({ page, isMobile }) => {
  test.skip(isMobile, "one desktop pass covers the audit code");
  await open(page, { width: 1440, height: 900 });
  await settle(page);
  const amber = `${NAV_AMBER}, ${ATTENTION_AMBER}`;
  const run = async () => ({ borders: await strayBorders(page), amber: await strayAmber(page, amber), alarms: await colorOnlyAlarms(page), answers: await unequalAnswers(page) });
  expect(await run()).toEqual({ borders: [], amber: [], alarms: [], answers: [] });
  const hid = await page.evaluate(() => {
    const sheet = document.styleSheets[0]!;
    sheet.insertRule(".ix-row { border: 1px solid #888 !important }", sheet.cssRules.length);
    sheet.insertRule(".pr-row { background-image: linear-gradient(90deg, color-mix(in oklab, var(--need) 75%, transparent), transparent) !important }", sheet.cssRules.length);
    sheet.insertRule("article.nc .nc-answer:first-child .nc-opt-text { font-weight: 800 !important }", sheet.cssRules.length);
    const ico = document.querySelector<HTMLElement>('[data-pane="issues"] .ix-row .mark.spill.s-fail .mark-ico');
    if (ico) ico.style.display = "none";
    return !!ico;
  });
  expect(hid).toBe(true);
  await settle(page);
  const after = await run();
  expect(after.borders.map((x) => x.where)).toContain("div.ix-row");
  expect(after.amber.map((x) => `${x.where} ${x.what}`)).toContain("div.pr-row background-image");
  expect(after.alarms.map((x) => x.what)).toContain("a pill without its shape and word");
  expect(after.answers.length).toBeGreaterThan(0);
  await page.evaluate(() => {
    const ico = document.querySelector<HTMLElement>('[data-pane="issues"] .ix-row .mark.spill.s-fail .mark-ico')!;
    ico.style.display = "";
    ico.style.opacity = "0";
  });
  expect((await colorOnlyAlarms(page)).map((x) => x.what)).toContain("a pill without its shape and word");
  await page.evaluate(() => {
    const ico = document.querySelector<HTMLElement>('[data-pane="issues"] .ix-row .mark.spill.s-fail .mark-ico')!;
    ico.style.opacity = "";
    for (const g of ico.querySelectorAll<SVGElement>("path, circle, rect, line, polyline, polygon, ellipse")) g.style.opacity = "0";
  });
  expect((await colorOnlyAlarms(page)).map((x) => x.what)).toContain("a pill without its shape and word");
  await page.evaluate(() => {
    const ico = document.querySelector<HTMLElement>('[data-pane="issues"] .ix-row .mark.spill.s-fail .mark-ico')!;
    for (const g of ico.querySelectorAll<SVGElement>("path, circle, rect, line, polyline, polygon, ellipse")) {
      g.style.opacity = "";
      g.removeAttribute("d");
    }
  });
  expect((await colorOnlyAlarms(page)).map((x) => x.what)).toContain("a pill without its shape and word");
});

const NAV_THEMES = {
  "dim-brass": { text: "#ffffff", "text-2": "#f2f2f2", "text-3": "#e6e6e6", "border-strong": "#c8c8c8", "interrupt-text": "#b08020", "surface-receded": "#515151", "surface-raised": "#515151" },
  "pale-glaze": { text: "#ffffff", "text-2": "#ffffff", "text-3": "#ffffff", "border-strong": "#ffffff", "interrupt-ink": "#ffffff", "interrupt-fill": "#ffd7646e", "surface-receded": "#767676" },
} as const;

for (const [id, colors] of Object.entries(NAV_THEMES)) {
  test(`shows the navigation gate diamond on its own validated fill in ${id}`, async ({ page, isMobile }) => {
    const file = { version: 1, name: id, appearance: "dark", canvas: "#101820", accent: "#4ea1e8", colors } as const;
    resolved(id, file);
    const themes = new FakeThemes({ light: id, dark: id });
    themes.library.set(id, file as unknown as ThemeFile);
    await open(page, isMobile ? { ...PHONE, themes } : { width: 1440, height: 900, skin: "workspace", themes });
    await expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--theme-surface-receded").trim())).toBe(colors["surface-receded"]);
    await expect(page.locator(".side-gate").first()).toBeVisible();
    expect(await faintIcons(page, ".side-gate")).toEqual([]);
    if (isMobile) return;
    await page.getByRole("button", { name: "Collapse sidebar" }).click();
    await expect(page.locator(".sidebar[data-rail] .side-gate").first()).toBeVisible();
    expect(await faintIcons(page, ".side-gate")).toEqual([]);
  });
}

test("holds an answer and a row action in place while live updates arrive", async ({ page, isMobile }) => {
  test.skip(isMobile, "the pointer rests on desktop panes");
  const base = hierarchyTree();
  const sibling = { ...base[6]!, thread: "th-relay-52", label: "relay#52", issue: "acme/relay#52", title: "Sync the price cache", pr: undefined };
  const first = { ...hierarchyBoard(), tree: [...base, sibling] };
  const posts: string[] = [];
  await page.route("**/api/links/**", async (route) => {
    posts.push(new URL(route.request().url()).pathname);
    await route.fulfill({ status: 200, json: { ok: true } });
  });
  const emit = await open(page, { width: 1440, height: 900, live: true, state: first });
  const answer = pane(page, "needs").locator('article[data-card="c1"] .nc-answer').first();
  await expect(answer).toBeVisible();
  await answer.hover();
  const before = await answer.boundingBox();
  const blocker = { ...ASKS[0], id: "c3", kind: "blocker", label: "gizmo#31", ticket: "th-gizmo-31", text: "CI is red", handle: "m-c3", token: "tok-c3", options: ["retry", "drop"] };
  const tree = [...base, sibling];
  const extra = { ...tree[4]!, thread: "th-ledger-42", label: "ledger#42", issue: "acme/ledger#42", title: "Arrives first" };
  await emit!({ ...first, rev: 2, cards: [blocker, ...ASKS], tree: [extra, ...tree], counts: { ...first.counts, cards: 3 } });
  await expect(pane(page, "needs").getByRole("button", { name: /^Show 1 new/ })).toBeVisible();
  expect(await answer.boundingBox()).toEqual(before);
  expect(await under(page, before!)).toBe("c1");

  const issues = pane(page, "issues");
  const act = issues.locator('.ix-row[data-key="th-relay-51"] .ix-act').first();
  await act.scrollIntoViewIfNeeded();
  await act.hover();
  const at = await act.boundingBox();
  const order = () => issues.locator(".ix-group").evaluateAll((els) => els.map((el) => el.getAttribute("data-group")));
  const rows = () => issues.locator('[data-group="repo:acme/relay"] .ix-row').evaluateAll((els) => els.map((el) => el.getAttribute("data-key")));
  const was = await order();
  expect(was).toContain("repo:acme/relay");
  const wasRows = await rows();
  expect(wasRows.indexOf("th-relay-51")).toBeLessThan(wasRows.indexOf("th-relay-52"));
  const healed = tree.map((t) => (t.thread === "th-relay-50" ? { ...t, workers: t.workers.map((w) => ({ ...(w as object), status: "running" })) } : t));
  const late = { ...extra, thread: "th-gizmo-49", label: "gizmo#49", issue: "acme/gizmo#49", repo: "acme/gizmo", title: "Arrives while held" };
  const ask = { ...ASKS[1], id: "c4", label: "relay#52", ticket: "th-relay-52", handle: "m-c4", token: "tok-c4" };
  await emit!({ ...first, rev: 3, cards: [blocker, ...ASKS, ask], tree: [late, extra, ...healed] });
  await expect(issues.getByRole("button", { name: /^Show 1 new in Issues in progress/ })).toBeVisible();
  await expect(issues.locator('.ix-row[data-key="th-relay-52"] .ix-needs')).toBeAttached();
  await settle(page);
  expect(await order()).toEqual(was);
  expect(await rows()).toEqual(wasRows);
  expect(await act.boundingBox()).toEqual(at);
  expect(await under(page, at!)).toBe("th-relay-51");
  await page.mouse.click(at!.x + at!.width / 2, at!.y + at!.height / 2);
  await expect.poll(() => posts).toEqual(["/api/links/th-relay-51/pause"]);

  await page.mouse.move(0, 0);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect(issues.locator('.ix-row[data-key="th-gizmo-49"]')).toHaveCount(1);
  await expect.poll(rows).not.toEqual(wasRows);
});

async function under(page: Page, b: { x: number; y: number; width: number; height: number }) {
  return page.evaluate(({ x, y }) => {
    const el = document.elementFromPoint(x, y);
    return el?.closest("article[data-card]")?.getAttribute("data-card") ?? el?.closest(".ix-row")?.getAttribute("data-key") ?? null;
  }, { x: b.x + b.width / 2, y: b.y + b.height / 2 });
}
