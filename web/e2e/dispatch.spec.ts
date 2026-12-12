import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, fits, fromMenu, holdStream, pane, serveBoard, shown, slot, watchCsp } from "./board";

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

  test("lists silent work under Needs investigation and inspects it from the keyboard", async ({ page }) => {
    await open(page);
    const init = pane(page, "initiatives");
    const group = init.getByRole("region", { name: /^Needs investigation/ });
    await expect(group.locator(".ini-inv-row")).toHaveCount(1);
    const item = group.locator('[data-inv="silent:repo:acme/ledger"]');
    await expect(item.locator(".ini-inv-why")).toHaveText("Silent 5h");
    await expect(item).toContainText("ledger#40");
    await expect(init.locator('tr[data-init="repo:acme/ledger"]')).toContainText("Stalled 5h");
    for (const theme of ["dark", "light"]) {
      await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
      expect(await contrast(item.locator(".ini-inv-why")), `${theme} reason`).toBeGreaterThanOrEqual(4.5);
    }
    const go = item.getByRole("button", { name: "Inspect ledger#40 in acme/ledger" });
    await go.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByRole("dialog")).toBeVisible();
    await expect(item).toHaveAttribute("data-inspected", "true");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toBeHidden();
    await expect(go).toBeFocused();
    for (const width of [1100, 620, 380]) {
      await slot(page, "initiatives", width);
      await fits(page, "initiatives");
      await expect(group.locator(".ini-inv-n")).toHaveText("1");
      await expect(init.locator(".pane-bar")).not.toContainText("to investigate");
    }
    await page.getByRole("button", { name: "Collapse Initiatives" }).click();
    await expect(init).toHaveAttribute("data-folded", "height");
    await expect(init.locator(".pane-summary").getByText(/1 to investigate$/)).toBeVisible();
    await page.getByRole("button", { name: "Expand Initiatives" }).click();
    const why = await item.locator(".ini-inv-why").boundingBox();
    const name = await item.locator(".ini-inv-name").boundingBox();
    expect(why && name && Math.abs(why.y - name.y) < 6 && why.x > name.x).toBe(true);
  });

  test("filters pull requests by Active, Merged and All", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await expect(prs.locator(".pane-bar")).toContainText("1 merge gate");
    await expect(prs.locator('[data-key="pr:https://github.com/acme/widgets/pull/82"]').locator(".ask-link")).toHaveText("View decision");
    await expect(prs.getByText("Recently merged")).toHaveCount(0);
    await prs.getByRole("button", { name: "Merged, 6 pull requests" }).click();
    await expect(prs.locator(".pr-list .pr-row")).toHaveCount(6);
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
    await fromMenu(page, /^Theme: Dark/);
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
    await expect
      .poll(async () => {
        const seg = await prs.locator(".pr-seg").boundingBox();
        const body = await prs.locator(".pane-body").boundingBox();
        return !!(seg && body && seg.width > body.width - 40);
      })
      .toBe(true);
    const t = await row.locator(".pr-t").boundingBox();
    const badge = await row.locator(".pr-b").boundingBox();
    expect(t && badge && t.y >= badge.y + badge.height - 1).toBe(true);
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

  test("keeps the PR list reachable in a short dock", async ({ page }) => {
    await open(page);
    const prs = pane(page, "prs");
    await prs.evaluate((el) => {
      (el as HTMLElement).style.height = "120px";
    });
    const body = prs.locator(".pane-body");
    await expect(prs.locator(".pr-pane")).toHaveAttribute("data-short", "");
    await expect.poll(() => body.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    expect(await prs.locator(".pr-list").evaluate((el) => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
    const hd = prs.locator(".pr-list > .pr-group").last().locator(".pr-hd");
    let at = -1;
    await expect
      .poll(async () => {
        const y = (await prs.locator(".pr-list").boundingBox())?.y ?? -1;
        const still = y === at;
        at = y;
        return still;
      })
      .toBe(true);
    const list = await prs.locator(".pr-list").boundingBox();
    await page.mouse.move(list!.x + 20, list!.y + 10);
    for (let i = 0; i < 6; i++) await page.mouse.wheel(0, 200);
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    await expect(hd).toBeInViewport();
    const was = await hd.getAttribute("aria-expanded");
    await hd.click();
    await expect(hd).toHaveAttribute("aria-expanded", was === "true" ? "false" : "true");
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

    const item = page.locator('[data-inv="silent:repo:acme/ledger"]');
    await expect(item).toBeVisible();
    const box = await item.boundingBox();
    const first = await row.boundingBox();
    expect(box && first && box.y < first.y).toBe(true);
    const go = item.getByRole("button", { name: /^Inspect / });
    expect(await go.evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThanOrEqual(32);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);

    await page.getByRole("tab", { name: /PRs in progress/ }).click();
    const pr = page.locator('[data-key="pr:https://github.com/acme/widgets/pull/82"]');
    await expect(pr.locator(".ask-link")).toHaveText("View decision");
    await expect.poll(() => pr.locator(".pr-1").evaluate((el) => getComputedStyle(el).display)).toBe("grid");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });
});
