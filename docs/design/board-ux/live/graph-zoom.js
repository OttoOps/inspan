async (page) => {
  const base = "__BOARD_URL__";
  const healths = ["blocked_on_operator", "needs_you", "stalled", "advancing", "idle"];
  const names = ["epic-run-alpha", "feature-billing", "Metrics overhaul", "Stability pass", "Docs refresh", "Onboarding"];
  const prog = (x) => ({ done: 0, running: 0, blocked: 0, needsYou: 0, idle: 0, paused: 0, waiting: 0, ready: 0, ...x });
  const node = (id, x) => ({ id, repo: id.split("#")[0], number: +id.split("#")[1], label: id.split("/")[1], title: `Issue ${id}`,
    state: "open", tracked: true, labels: [], parent: null, subIssues: [], blockedBy: [], unlocks: [], warnings: [], ...x });
  const initiatives = Array.from({ length: 24 }, (_, i) => ({ id: `track:t${i}`, name: `${names[i % 6]} ${i}`, kind: "track", repo: "acme/z",
    progress: prog({ done: i % 4, total: 4 + i, ready: 1 }), slots: { used: 0, activeWorkers: 0, includesWatcher: false },
    health: { state: healths[i % 5], reason: healths[i % 5] } }));
  const nodes = initiatives.flatMap((t, i) => [200, 201, 202].map((n) => node(`acme/z#${n + 3 * i}`, { initiativeId: t.id })));
  const warnings = [
    { kind: "cycle", message: "acme/z#205 and acme/z#208 block each other" },
    { kind: "unresolved", message: "acme/z#203 names acme/q#9, which is not in the graph" },
    { kind: "blockedLabel", message: "acme/z#210 carries the blocked label with no blocking link" },
  ];
  const flow = { enabled: true, launch: "ask", maxTickets: 8, maxTicketsTotal: 8, free: 1, running: [], skipped: [],
    queue: nodes.slice(0, 6).map((n) => ({ ...n, ready: true })), blocked: nodes.slice(6, 14), initiatives,
    syncedAt: new Date().toISOString(), stale: false, graph: { nodes, edges: [], warnings } };
  const state = { ...(await (await page.request.get(`${base}api/state`)).json()), flow: true, cards: [], tree: [] };
  await page.route("**/*", (route) => (route.request().method() === "GET" ? route.fallback() : route.abort()));
  await page.route("**/api/state", (route) => route.fulfill({ json: state }));
  await page.route("**/api/events", (route) => route.fulfill({ contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(state)}\n\n` }));
  await page.route("**/api/flow*", (route) => route.fulfill({ json: flow }));

  const read = () => page.evaluate(() => {
    const el = (id) => document.getElementById(id);
    const box = (e) => e.getBoundingClientRect();
    const body = el("p-graph").querySelector(".body");
    const sum = el("gz-sum"), warn = box(el("graph-warn")), tp = box(el("tp-graph")), bb = box(body);
    const chips = [...sum.children];
    const over = (e) => e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1;
    const on = chips.find((c) => c.getAttribute("aria-expanded") === "true");
    const level = (a, o) => a.height > 0 && a.top >= o.top - 1 && a.bottom <= o.bottom + 1;
    const inside = (e, o) => { const a = box(e); return level(a, o) && a.left >= o.left - 1 && a.right <= o.right + 1; };
    return {
      mode: el("view-queue").getAttribute("data-gz"),
      chips: chips.length,
      under: chips.filter((c) => { const b = box(c); return b.bottom > warn.top + 1 && b.top < warn.bottom - 1; }).length,
      dead: Math.round(tp.height - warn.height),
      gzBottom: Math.round(box(el("gz")).bottom), warnTop: Math.round(warn.top),
      clipped: chips.filter((c) => [...c.querySelectorAll(".gz3, .mark")].some(over)).length,
      sideways: document.scrollingElement.scrollWidth > document.scrollingElement.clientWidth,
      meta: getComputedStyle(el("gz-meta")).display,
      warnRows: el("graph-warn").hidden || !warn.height ? 0 : el("graph-warn").querySelectorAll("li").length,
      open: on ? on.dataset.gnodeGroup : null,
      openShown: on ? inside(on, box(sum)) : false,
      head: level(box(el("gz-exp-h")), bb),
    };
  });

  const sizes = [[1440, 900], [1024, 600], [390, 844], [320, 640]];
  const report = { base, pass: true, runs: [] };
  for (const [w, h] of sizes) {
    await page.setViewportSize({ width: w, height: h });
    await page.goto("about:blank");
    await page.goto(`${base}#queue`);
    await page.waitForFunction(() => document.querySelectorAll("#gz-seg [data-gz]").length === 3);
    await page.click('#gz-seg [data-gz="grouped"]');
    await page.waitForTimeout(300);
    const grouped = await read();
    const want = await page.locator("#gz-sum > .gzn").nth(23).getAttribute("data-gnode-group");
    await page.locator("#gz-sum > .gzn").nth(23).focus();
    await page.keyboard.press("Enter");
    await page.waitForTimeout(400);
    const expanded = await read();
    const run = { size: `${w}x${h}`, grouped, expanded, fails: [] };
    const fail = (m) => run.fails.push(m);
    if (grouped.mode !== "grouped") fail(`Grouped did not open: ${grouped.mode}`);
    for (const [name, r] of [["Grouped", grouped], ["Expanded", expanded]]) if (r.chips !== 24) fail(`${name} shows ${r.chips} initiatives`);
    if (grouped.under) fail(`Grouped: ${grouped.under} initiatives under the diagnostics`);
    if (grouped.gzBottom > grouped.warnTop + 1) fail(`Grouped: #gz ends ${grouped.gzBottom - grouped.warnTop}px below the diagnostics' top`);
    if (expanded.mode !== "expanded") fail(`Expanded did not open: ${expanded.mode}`);
    if (expanded.under) fail(`Expanded: ${expanded.under} initiatives under the diagnostics`);
    if (expanded.dead > 1) fail(`Expanded: ${expanded.dead}px empty below the diagnostics`);
    if (expanded.clipped) fail(`Expanded: ${expanded.clipped} chips clip their status or progress`);
    if (expanded.open !== want) fail(`Expanded opened ${expanded.open}, not ${want}`);
    else if (!expanded.openShown) fail("Expanded: the expanded initiative's chip is outside the strip");
    if (!expanded.head) fail("Expanded: the expanded heading is hidden or scrolled above or below the pane");
    for (const [name, r] of [["Grouped", grouped], ["Expanded", expanded]]) {
      if (r.warnRows !== 3) fail(`${name}: ${r.warnRows} of 3 diagnostics shown`);
      if (r.sideways) fail(`${name}: the page scrolls sideways`);
      if (r.meta === "grid") fail(`${name}: #gz-meta is display: grid`);
    }
    if (run.fails.length) report.pass = false;
    report.runs.push(run);
  }
  report.summary = report.runs.map((r) => `${r.size}: ${r.fails.length ? r.fails.join("; ") : "ok"}`).join(" | ");
  return report;
}
