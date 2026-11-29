async (page) => {
  const base = "__BOARD_URL__";
  const out = "__CAPTURE_DIR__";
  const now = "2026-11-25T18:00:00Z";
  const report = { base, now, stills: {}, probes: {} };

  await page.route("**/*", (route) => (route.request().method() === "GET" ? route.continue() : route.abort()));
  await page.clock.setFixedTime(new Date(now));

  const measure = () => page.evaluate(() => {
    const vh = innerHeight, vw = innerWidth;
    const shown = (el) => {
      if (!el || el.closest("[hidden]")) return false;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden") return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };
    const inView = (el) => {
      if (!shown(el)) return false;
      const r = el.getBoundingClientRect();
      let top = Math.max(r.top, 0), bottom = Math.min(r.bottom, vh);
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a);
        if (cs.overflowY === "visible" && cs.overflowX === "visible") continue;
        const c = a.getBoundingClientRect();
        top = Math.max(top, c.top);
        bottom = Math.min(bottom, c.bottom);
      }
      return bottom - top >= Math.min(r.height, 24) - 1;
    };
    const rect = (el) => {
      if (!shown(el)) return null;
      const r = el.getBoundingClientRect();
      return { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
    };
    const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
    const list = (sel, rowSel, labelSel) => {
      const box = document.querySelector(sel);
      if (!box || !shown(box)) return null;
      const rows = [...box.querySelectorAll(rowSel)].filter((r) => !r.hidden && getComputedStyle(r).display !== "none");
      const labels = rows.map((r) => txt(labelSel ? r.querySelector(labelSel) : r).slice(0, 60));
      return {
        rows: rows.length,
        inView: rows.filter(inView).length,
        order: labels,
        box: rect(box),
        scroll: [box.scrollHeight, box.clientHeight],
      };
    };
    const panes = {};
    for (const id of ["p-dec", "p-tix", "p-prs", "p-merged", "p-new", "p-runs", "p-flow", "p-route", "p-graph", "wnav", "views"]) {
      panes[id] = rect(document.getElementById(id));
    }
    const tickets = list("#open", ":scope > .tk", ".tr [data-part=label]");
    const groups = [...document.querySelectorAll("#open .tgroup")].filter(shown).map(txt);
    const tg = [...document.querySelectorAll("#open .tgroup")].map((g) => g.textContent.trim());
    const idsAll = [...document.querySelectorAll("#open .tk > .tr .t1 .ids")];
    const ofChips = idsAll.filter(shown).map(txt).filter(Boolean);
    const ofInDom = idsAll.map(txt).filter((t) => /of #/.test(t)).length;
    const workers = [...document.querySelectorAll("#open .wi")].filter(shown).length;
    const routes = [...document.querySelectorAll("#open .route-wrap")].filter(shown).length;
    const nodes = [...document.querySelectorAll("#gscroll .gnode")];
    const lanes = [...document.querySelectorAll("#gscroll .glt")].map((l) => l.getAttribute("aria-label"));
    const gs = document.getElementById("gscroll");
    const clipped = [...document.querySelectorAll("body *")].filter((el) => {
      if (!shown(el) || !el.textContent.trim() || el.children.length > 3) return false;
      const cs = getComputedStyle(el);
      return cs.textOverflow === "ellipsis" && el.scrollWidth > el.clientWidth + 1 && inView(el);
    }).length;
    return {
      viewport: [vw, vh],
      layout: document.documentElement.dataset.layout,
      theme: document.documentElement.dataset.theme,
      view: document.getElementById("app").dataset.view,
      wsnav: document.getElementById("app").dataset.wsnav || null,
      pageScroll: document.scrollingElement.scrollHeight > vh + 1,
      sideways: document.scrollingElement.scrollWidth > vw + 1,
      main: (() => { const m = document.getElementById("main"); return m ? [m.scrollHeight, m.clientHeight] : null; })(),
      panes,
      telemetry: txt(document.getElementById("t-slots")),
      cards: list("#cards", ":scope > .card", "[data-part=id]"),
      tickets,
      ticketGroups: { shown: groups, inDom: tg },
      parentChips: ofChips,
      parentChipsInDom: ofInDom,
      workerChips: workers,
      routeTracks: routes,
      prs: list("#prs", ":scope > [role=listitem]", "[data-part=pb]"),
      prParents: [...document.querySelectorAll("#prs [data-part=pp]")].filter(shown).map(txt),
      merged: list("#merged", ":scope > [role=listitem]", "[data-part=pb]"),
      newIssues: list("#nis", ":scope > [role=listitem]", "[data-part=label]"),
      runs: list("#runs-l", ":scope > li", ".run-t"),
      runText: [...document.querySelectorAll("#runs-l > li")].filter(shown).map((li) => txt(li).slice(0, 200)),
      ready: list("#flow-q", ":scope > li", ".tl, a"),
      blocked: list("#flow-b", ":scope > li", ".tl, a"),
      graph: gs && shown(gs) ? {
        nodes: nodes.length,
        nodesInView: nodes.filter(inView).length,
        lanes,
        canvas: (() => { const svg = gs.querySelector("svg"); return svg ? [Math.round(svg.getBoundingClientRect().width), Math.round(svg.getBoundingClientRect().height)] : null; })(),
        scroll: [gs.scrollWidth, gs.scrollHeight, gs.clientWidth, gs.clientHeight],
      } : null,
      clippedInView: clipped,
    };
  });

  const open = async (v) => {
    await page.emulateMedia({ colorScheme: v.theme, reducedMotion: "reduce" });
    await page.setViewportSize({ width: v.w, height: v.h });
    await page.goto(base + "#dispatch");
    await page.evaluate(([layout, theme]) => {
      localStorage.clear();
      localStorage.setItem("t3board.layout", layout);
      localStorage.setItem("t3board.theme", theme);
    }, [v.layout, v.theme]);
    await page.goto("about:blank");
    await page.goto(base + "#" + v.view);
    await page.waitForSelector("#open .tr", { state: "attached" });
    if (v.view === "queue") await page.waitForSelector("#gscroll .gnode", { timeout: 15000 });
    if (v.view === "issues") await page.waitForSelector("#nis [data-part=label]", { timeout: 15000 });
    await page.waitForTimeout(900);
    await page.mouse.move(0, 0);
  };

  const sizes = [["1440", 1440, 900], ["1280", 1280, 800], ["390", 390, 844]];
  for (const layout of ["dispatch", "workspace"]) {
    for (const view of ["dispatch", "issues", "queue"]) {
      for (const [sz, w, h] of sizes) {
        for (const theme of ["dark", "light"]) {
          const name = `${layout}-${view}-${sz}-${theme}`;
          await open({ layout, view, w, h, theme });
          await page.screenshot({ path: `${out}/${name}.png` });
          report.stills[name] = await measure();
          if (sz === "390" && view === "dispatch" && theme === "light") {
            for (let i = 0; i < 4; i++) {
              const extra = await page.evaluate(() => { const m = document.getElementById("main"); return m.scrollHeight - m.clientHeight; });
              if (extra <= 0) break;
              await page.setViewportSize({ width: w, height: page.viewportSize().height + extra });
              await page.waitForTimeout(300);
            }
            await page.screenshot({ path: `${out}/${name}-full.png` });
          }
        }
      }
    }
  }

  const probe = async (name, v, steps) => {
    await open(v);
    const log = [];
    for (const s of steps) {
      const r = await s(page);
      log.push(r);
    }
    await page.screenshot({ path: `${out}/probe-${name}.png` });
    report.probes[name] = log;
  };
  const desk = { layout: "dispatch", view: "dispatch", w: 1440, h: 900, theme: "light" };

  await probe("ticket-drawer-widgets-103", desk, [
    async (p) => {
      const row = p.locator("#open > .tk").filter({ has: p.locator(".tr [data-part=label]", { hasText: /^widgets#103$/ }) }).first();
      await row.locator(".tr [data-part=title]").click();
      await p.waitForTimeout(500);
      return p.evaluate(() => {
        const d = document.getElementById("drawer");
        const secs = d ? [...d.querySelectorAll("section.dr-sec")].filter((s) => !s.hidden).map((s) => s.textContent.replace(/\s+/g, " ").trim().slice(0, 200)) : [];
        return { step: "click the widgets#103 row", open: !!d && d.classList.contains("open") || !!d && getComputedStyle(d).visibility !== "hidden", title: d ? d.querySelector("#dr-title").textContent : "", sections: secs, mentionsRun: !!d && /run-\d|flow run/i.test(d.textContent) };
      });
    },
  ]);

  const scrolls = (p) => p.evaluate(() => {
    const b = document.querySelector('.gnode[data-id="acme/widgets#103"]').getBoundingClientRect();
    return { main: document.getElementById("main").scrollTop, graph: document.getElementById("gscroll").scrollTop, node103: [Math.round(b.left), Math.round(b.top)] };
  });
  const graphTrace = [
    async (p) => p.evaluate(() => ({
      step: "open Queue & Graph",
      runs: [...document.querySelectorAll("#runs-l > li")].map((li) => li.textContent.replace(/\s+/g, " ").trim().slice(0, 240)),
      runsTop: Math.round(document.getElementById("p-runs").getBoundingClientRect().top),
      graphTop: Math.round(document.getElementById("p-graph").getBoundingClientRect().top),
      node103: (() => { const b = document.querySelector('.gnode[data-id="acme/widgets#103"]'); if (!b) return null; const r = b.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top)]; })(),
    })),
    async (p) => {
      const b = p.locator('.gnode[data-id="acme/widgets#103"]');
      const before = await scrolls(p);
      await b.scrollIntoViewIfNeeded();
      const after = await scrolls(p);
      await b.click();
      await p.waitForTimeout(500);
      const trace = await p.evaluate(() => {
        const nodes = [...document.querySelectorAll("#gscroll .gnode")];
        const cls = (re) => nodes.filter((n) => re.test(n.className)).map((n) => n.dataset.id);
        return {
          step: "click the widgets#103 graph node",
          classes: [...new Set(nodes.flatMap((n) => n.className.split(/\s+/)))],
          dimmed: cls(/\bdim\b/).length,
          hot: cls(/\bhot\b/),
          upstream: cls(/\bup\b/),
          downstream: cls(/\bdown\b/),
        };
      });
      return { ...trace, scrolledMain: after.main - before.main, scrolledGraph: after.graph - before.graph, nodeAfterScroll: after.node103 };
    },
  ];
  await probe("queue-runs-and-graph", { ...desk, view: "queue" }, graphTrace);
  await probe("workspace-runs-and-graph", { ...desk, layout: "workspace", view: "queue" }, graphTrace);

  await probe("run-1-members", { ...desk, view: "queue" }, [
    async (p) => {
      await p.locator("#runs-l > li[data-run=run-1]").getByRole("button", { name: /Show the issues/ }).click();
      await p.waitForTimeout(400);
      return p.evaluate(() => {
        const li = document.querySelector("#runs-l > li[data-run=run-1]");
        const rows = [...li.querySelectorAll(".run-mem > li")].map((x) => x.textContent.replace(/\s+/g, " ").trim().slice(0, 120));
        return { step: "Show issues on run-1", members: rows.length, rows };
      });
    },
  ]);

  await probe("workspace-overview", { ...desk, layout: "workspace" }, [
    async (p) => p.evaluate(() => ({
      step: "workspace overview",
      nav: [...document.querySelectorAll("#wnav .wni")].map((b) => b.textContent.replace(/\s+/g, " ").trim()),
      groupsInDom: document.querySelectorAll("#open .tgroup").length,
      groupsShown: [...document.querySelectorAll("#open .tgroup")].filter((g) => getComputedStyle(g).display !== "none").length,
    })),
  ]);

  return JSON.stringify(report, null, 1);
}
