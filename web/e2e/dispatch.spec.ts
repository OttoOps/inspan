import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, holdStream, serveBoard, watchCsp } from "./board";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page }) => {
  violations = await watchCsp(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();
const pr = (repo: string, number: number, verdict: string, state = "open") => ({
  url: `https://github.com/acme/${repo}/pull/${number}`,
  number,
  state,
  verdict,
});

function ticket(repo: string, n: number, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${repo}-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title: `${repo} ticket ${n} with a title long enough to wrap in a narrow slot`,
    status: "idle",
    done: false,
    workers: [],
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
    ...extra,
  };
}

function dispatch() {
  const merged = Array.from({ length: 6 }, (_, i) => ({
    thread: `w-m${i}`,
    label: `widgets#12 PR ${i + 1}/9`,
    status: "idle",
    done: true,
    pr: pr("widgets", 60 + i, "merged", "merged"),
    upAt: ago(30 + i),
  }));
  const tree = [
    ticket("widgets", 12, {
      status: "running",
      workers: [
        ...merged,
        { thread: "w-12", label: "widgets#12 PR 7/9", status: "running", step: { n: 7, of: 9 }, pr: pr("widgets", 81, "ready"), humanTitle: "Port the panes", upAt: ago(4) },
      ],
    }),
    ticket("widgets", 13, { parentIssue: "acme/widgets#12", pr: pr("widgets", 82, "checksFailing") }),
    ticket("gizmo", 30, { pr: pr("gizmo", 90, "draft") }),
    ticket("ledger", 40, { lastProgressAt: ago(300), upAt: ago(300) }),
  ];
  const cards = [
    {
      repo: "acme/widgets",
      project: null,
      id: "c1",
      kind: "gate",
      label: "widgets#13",
      ticket: "th-widgets-13",
      link: null,
      text: "Merge https://github.com/acme/widgets/pull/82 at d4db97c?",
      handle: "m1",
      options: ["merge", "hold"],
      at: ago(5),
      atLocal: "03:25",
      token: "tok-1",
    },
  ];
  return { ...boardState(cards), tree, counts: { cards: 1, tickets: tree.length, running: 1, settled: 0, newIssues: 0 } };
}

async function open(page: Page) {
  const state = dispatch();
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.goto("./");
}

const pane = (page: Page, id: string) => page.locator(`[data-pane="${id}"]`);

async function slot(page: Page, id: string, width: number) {
  await pane(page, id).evaluate((el, w) => {
    (el as HTMLElement).style.width = `${w}px`;
  }, width);
}

async function contrast(l: Locator): Promise<number> {
  return l.evaluate((el) => {
    const parse = (c: string): number[] => {
      const srgb = /color\(srgb ([\d.e-]+) ([\d.e-]+) ([\d.e-]+)(?: \/ ([\d.]+))?\)/.exec(c);
      if (srgb) return [Number(srgb[1]) * 255, Number(srgb[2]) * 255, Number(srgb[3]) * 255, srgb[4] === undefined ? 1 : Number(srgb[4])];
      const rgb = /rgba?\(([\d.]+),? ([\d.]+),? ([\d.]+)(?:,? \/? ?([\d.]+))?\)/.exec(c);
      if (!rgb) throw new Error(`unparsed color ${c}`);
      return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3]), rgb[4] === undefined ? 1 : Number(rgb[4])];
    };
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
    const lum = (c: number[]) =>
      c.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i]!, 0);
    const [hi, lo] = [lum(fore), lum(under)].sort((a, b) => b - a);
    return (hi! + 0.05) / (lo! + 0.05);
  });
}

async function shown(l: Locator): Promise<boolean> {
  return l.evaluate((el) => getComputedStyle(el).display !== "none");
}

async function fits(page: Page, id: string) {
  const p = await pane(page, id).boundingBox();
  const inner = await pane(page, id).locator(".pane-body").evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
  expect(p).not.toBeNull();
  expect(inner).toBe(true);
}

test.describe("desktop", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 1000 });
  });

  test("rolls initiatives up and inspects one", async ({ page }) => {
    await open(page);
    const init = pane(page, "initiatives");
    const widgets = init.locator('tr[data-init="epic:acme/widgets#12"]');
    await expect(widgets).toContainText("Needs you");
    await expect(widgets).toContainText("widgets#12#13");
    await expect(init.locator('tr[data-init="repo:acme/ledger"]')).toContainText("Stalled 5h");
    await expect(page.locator('[data-pane="initiatives"] .pane-bar')).toContainText("1 needs you");
    await widgets.getByRole("button", { name: /^Inspect / }).click();
    await expect(widgets).toHaveAttribute("data-inspected", "true");
  });

  test("filters pull requests and opens Recently merged", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await expect(prs.locator(".pane-bar")).toContainText("1 merge gate");
    await expect(prs.locator('[data-key="pr:https://github.com/acme/widgets/pull/82"]')).toContainText("Merge gate");
    const foot = prs.locator(".pr-mfoot");
    await expect(foot.getByRole("button", { name: /^Recently merged/ })).toContainText("5 of 6");
    await foot.getByRole("button", { name: /^Recently merged/ }).click();
    await expect(foot.locator(".pr-row")).toHaveCount(5);
    await prs.getByRole("button", { name: "Merged, 6 pull requests" }).click();
    await expect(prs.locator(".pr-list .pr-row")).toHaveCount(6);
    await expect(foot).toHaveCount(0);
    await prs.getByRole("button", { name: "All, 9 pull requests" }).click();
    await expect(prs.locator(".pr-list .pr-row")).toHaveCount(9);
  });

  test("reflows Initiatives in wide and narrow dock slots, dark and light", async ({ page }) => {
    await open(page);
    const init = pane(page, "initiatives");
    const row = init.locator('tr[data-init="epic:acme/widgets#12"]');
    await expect(row).toBeVisible();
    const nameWidth = () => row.locator(".ini-c-name").evaluate((el) => el.getBoundingClientRect().width);
    await slot(page, "initiatives", 1100);
    expect(await shown(row.locator(".ini-c-open"))).toBe(true);
    expect(await shown(row.locator(".ini-c-slots"))).toBe(true);
    expect(await nameWidth()).toBeGreaterThan(120);
    for (const width of [960, 800, 680]) {
      await slot(page, "initiatives", width);
      await expect.poll(() => shown(row.locator(".ini-c-open"))).toBe(false);
      expect(await shown(row.locator(".ini-c-slots"))).toBe(false);
      expect(await nameWidth()).toBeGreaterThan(90);
      await fits(page, "initiatives");
    }
    await slot(page, "initiatives", 620);
    await expect.poll(() => row.evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    expect(await nameWidth()).toBeGreaterThan(200);
    await slot(page, "initiatives", 380);
    await expect.poll(() => row.evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    expect(await shown(row.locator(".ini-c-open"))).toBe(false);
    expect(await shown(row.locator(".ini-c-slots"))).toBe(false);
    const name = await row.locator(".ini-c-name").boundingBox();
    const health = await row.locator(".ini-c-health").boundingBox();
    const prog = await row.locator(".ini-c-prog").boundingBox();
    expect(name && health && Math.abs(name.y - health.y) < 6 && health.x > name.x).toBe(true);
    expect(name && prog && prog.y >= name.y + name.height - 1).toBe(true);
    await fits(page, "initiatives");

    const dark = await init.evaluate((el) => getComputedStyle(el).backgroundColor);
    await page.getByRole("button", { name: "Theme: dark" }).click();
    await expect.poll(() => init.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(dark);
    await expect(row.locator(".ini-c-health")).toBeVisible();
  });

  test("reflows PRs in progress in wide and narrow dock slots", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    const row = prs.locator('[data-key="pr:https://github.com/acme/widgets/pull/81"]');
    await expect(row).toBeVisible();
    await slot(page, "prs", 760);
    await expect.poll(() => row.locator(".pr-t").evaluate((el) => getComputedStyle(el).whiteSpace)).toBe("nowrap");
    const b = await row.locator(".pr-b").boundingBox();
    const v = await row.locator(".pr-v").boundingBox();
    expect(b && v && Math.abs(b.y - v.y) < 6).toBe(true);
    await slot(page, "prs", 360);
    await expect.poll(() => row.locator(".pr-1").evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    const t = await row.locator(".pr-t").boundingBox();
    const badge = await row.locator(".pr-b").boundingBox();
    expect(t && badge && t.y >= badge.y + badge.height - 1).toBe(true);
    const seg = await prs.locator(".pr-seg").boundingBox();
    const body = await prs.locator(".pane-body").boundingBox();
    expect(seg && body && seg.width > body.width - 40).toBe(true);
    await fits(page, "prs");
    await slot(page, "prs", 240);
    await expect.poll(() => shown(row.locator(".pr-age"))).toBe(false);
    await fits(page, "prs");
  });

  test("fits both panes at their dock minimum width", async ({ page }) => {
    await open(page);
    await slot(page, "prs", 160);
    await slot(page, "initiatives", 240);
    const gate = pane(page, "prs").locator('[data-key="pr:https://github.com/acme/widgets/pull/82"] .mark-w');
    await expect.poll(() => pane(page, "prs").locator(".pr-seg").evaluate((el) => getComputedStyle(el).flexDirection)).toBe("column");
    expect(await gate.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    for (const b of await pane(page, "prs").locator(".pr-seg-btn").all()) expect(await b.evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThanOrEqual(24);
    await fits(page, "prs");
    await fits(page, "initiatives");
    await expect(pane(page, "initiatives").locator('tr[data-init="epic:acme/widgets#12"] .ini-c-name')).toBeVisible();
  });

  test("keeps merge-gate text at AA contrast in every theme and layout", async ({ page }) => {
    await open(page);
    const pill = pane(page, "prs").locator('[data-key="pr:https://github.com/acme/widgets/pull/82"] .mark-w');
    const count = pane(page, "prs").locator(".pane-count");
    const signal = pane(page, "prs").locator(".pane-signal-word");
    const answer = pane(page, "needs").getByRole("button", { name: /^merge, reply to/ });
    for (const skin of ["dispatch", "workspace"]) {
      for (const theme of ["dark", "light"]) {
        await page.evaluate(([l, t]) => {
          document.documentElement.dataset.layout = l;
          document.documentElement.dataset.theme = t;
        }, [skin, theme]);
        expect(await contrast(pill), `${skin} ${theme} pill`).toBeGreaterThanOrEqual(4.5);
        expect(await contrast(count), `${skin} ${theme} count`).toBeGreaterThanOrEqual(4.5);
        expect(await contrast(signal), `${skin} ${theme} signal`).toBeGreaterThanOrEqual(4.5);
        await page.mouse.move(0, 0);
        expect(await contrast(answer), `${skin} ${theme} answer`).toBeGreaterThanOrEqual(4.5);
        await answer.hover();
        await expect.poll(() => contrast(answer), `${skin} ${theme} hovered answer`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  test("keeps the PR list and footer reachable in a short dock", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await prs.evaluate((el) => {
      (el as HTMLElement).style.height = "120px";
    });
    const body = prs.locator(".pane-body");
    await expect(prs.locator(".pr-pane")).toHaveAttribute("data-short", "");
    await expect.poll(() => body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    expect(await prs.locator(".pr-list").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
    const hd = prs.locator(".pr-mfoot .pr-hd");
    expect(await hd.evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThanOrEqual(28);
    const list = await prs.locator(".pr-list").boundingBox();
    await page.mouse.move(list!.x + 20, list!.y + 10);
    for (let i = 0; i < 6; i++) await page.mouse.wheel(0, 200);
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    await expect(hd).toBeInViewport();
    await hd.click();
    await expect(hd).toHaveAttribute("aria-expanded", "true");
  });

  test("keeps the gate summary clear of the pane controls in a narrow slot", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await slot(page, "prs", 380);
    await expect(prs.locator(".pane-signal-word")).toContainText("merge gate");
    const summary = await prs.locator(".pane-summary").boundingBox();
    const actions = await prs.locator(".pane-actions").boundingBox();
    expect(summary && actions && summary.x + summary.width <= actions.x + 1).toBe(true);
  });

  test("pins Recently merged to the pane foot and wraps its titles", async ({ page }) => {
    const state = dispatch();
    const many = Array.from({ length: 30 }, (_, i) => ticket("bulk", i + 1, { pr: pr("bulk", 300 + i, "review") }));
    const tree = [...state.tree, ...many];
    const big = { ...state, tree };
    await serveBoard(page, big);
    await holdStream(page, big);
    await page.goto("./");
    const prs = pane(page, "prs");
    const foot = prs.locator(".pr-mfoot");
    await expect(foot).toBeVisible();
    const body = await prs.locator(".pane-body").boundingBox();
    const bar = await foot.boundingBox();
    expect(body && bar && bar.y + bar.height <= body.y + body.height + 1).toBe(true);
    await foot.getByRole("button", { name: /^Recently merged/ }).click();
    const list = await prs.locator(".pr-list").boundingBox();
    const opened = await foot.boundingBox();
    expect(list && opened && list.y + list.height <= opened.y + 1).toBe(true);
    expect(body && opened && opened.y + opened.height <= body.y + body.height + 1).toBe(true);
    await prs.getByRole("button", { name: /^Merged,/ }).click();
    await prs.getByRole("button", { name: /^Active,/ }).click();
    await slot(page, "prs", 760);
    const title = foot.locator(".pr-t").first();
    await expect.poll(() => title.evaluate((el) => getComputedStyle(el).whiteSpace)).not.toBe("nowrap");
  });
});

test.describe("phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  test("shows both panes from the tab bar without sideways scroll", async ({ page }) => {
    await open(page);
    await page.getByRole("tab", { name: /Initiatives/ }).click();
    const row = page.locator('tr[data-init="epic:acme/widgets#12"]');
    await expect(row).toBeVisible();
    await expect.poll(() => row.evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    await expect(row.locator(".ini-c-open")).toBeHidden();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);

    await page.getByRole("tab", { name: /PRs in progress/ }).click();
    const pr = page.locator('[data-key="pr:https://github.com/acme/widgets/pull/82"]');
    await expect(pr).toContainText("Merge gate");
    await expect.poll(() => pr.locator(".pr-1").evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });
});
