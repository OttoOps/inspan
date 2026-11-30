async (page) => {
  const base = "__BOARD_URL__";
  const out = "__CAPTURE_DIR__";
  const now = "2026-11-25T18:00:00Z";
  const report = { base, now, consoleErrors: [], externalRequests: [], stills: {}, probes: {} };

  page.on("console", (msg) => { if (msg.type() === "error" && page.url().startsWith(base)) report.consoleErrors.push(msg.text()); });
  page.on("pageerror", (err) => report.consoleErrors.push(String(err)));
  await page.route("**/*", (route) => {
    const req = route.request();
    if (!req.url().startsWith(base) && req.url() !== "about:blank") {
      report.externalRequests.push(req.url());
      return route.abort();
    }
    return req.method() === "GET" ? route.continue() : route.abort();
  });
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
    const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
    const parseRgb = (s) => {
      const m = s.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)/);
      return m ? [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]] : null;
    };
    const lum = ([r, g, b]) => {
      const f = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
      return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const effBg = (el) => {
      for (let cur = el; cur; cur = cur.parentElement) {
        const bg = parseRgb(getComputedStyle(cur).backgroundColor);
        if (bg && bg[3] > 0.9) return bg;
      }
      return parseRgb(getComputedStyle(document.body).backgroundColor);
    };
    const contrastIn = (root) => {
      let min = 99, worst = null;
      for (const el of root.querySelectorAll("*")) {
        if (!shown(el)) continue;
        if (![...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
        const cs = getComputedStyle(el);
        if (parseFloat(cs.opacity) < 0.95) continue;
        const fg = parseRgb(cs.color), bg = effBg(el);
        if (!fg || !bg) continue;
        const l1 = lum(fg), l2 = lum(bg);
        const cr = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
        if (cr < min) { min = cr; worst = { text: txt(el).slice(0, 40), ratio: +cr.toFixed(2), fg: cs.color, bg: `rgb(${bg[0]},${bg[1]},${bg[2]})` }; }
      }
      return { min: +min.toFixed(2), worst };
    };
    const pressed = (id, attr) => [...document.querySelectorAll("#" + id + " [" + attr + "]")].map((b) => [b.getAttribute(attr), txt(b), b.getAttribute("aria-pressed")]);
    const slop = () => {
      let gradients = 0, shadows = 0;
      for (const el of document.querySelectorAll(".pane, .card, .drawer, .tgroup, .mfoot, .ngroup")) {
        if (!shown(el)) continue;
        const cs = getComputedStyle(el);
        if (cs.backgroundImage && cs.backgroundImage !== "none") gradients++;
        if (cs.boxShadow && cs.boxShadow !== "none") shadows++;
      }
      return { gradients, shadows };
    };
    const prList = document.getElementById("prs");
    const prs = {
      shown: shown(document.getElementById("p-prs")),
      seg: pressed("pr-filter", "data-prf"),
      segRole: document.getElementById("pr-filter").getAttribute("role"),
      count: txt(document.getElementById("n-prs")),
      groups: [...prList.querySelectorAll(":scope > .tgroup")].map((g) => ({
        id: g.dataset.group, name: txt(g.querySelector('[data-part="gname"]')), expanded: g.querySelector(".grp-hd").getAttribute("aria-expanded"),
        keys: txt(g.querySelector('[data-part="gkeys"]')), tally: txt(g.querySelector('[data-part="gtally"]')), shown: shown(g),
      })),
      rows: [...prList.querySelectorAll(":scope > .prow")].map((r) => ({
        pr: txt(r.querySelector('[data-part="pb"]')), init: r.dataset.init || null, shown: shown(r),
        parent: txt(r.querySelector('[data-part="pp"]')), verdict: txt(r.querySelector('[data-part="pv"]')),
      })),
      merged: {
        shown: shown(document.getElementById("p-merged")),
        inPane: !!document.getElementById("p-prs").querySelector("#p-merged"),
        atBottom: (() => {
          const f = document.getElementById("p-merged"), p = document.getElementById("p-prs");
          if (!shown(f)) return false;
          return Math.abs(p.getBoundingClientRect().bottom - f.getBoundingClientRect().bottom) <= 2;
        })(),
        expanded: document.getElementById("merged-hd").getAttribute("aria-expanded"),
        keys: txt(document.getElementById("merged-keys")),
        count: txt(document.getElementById("n-merged")),
        rows: [...document.querySelectorAll("#merged > .mrow")].filter(shown).map((r) => [txt(r.querySelector('[data-part="pb"]')), txt(r.querySelector('[data-part="pp"]'))]),
      },
      contrast: shown(document.getElementById("p-prs")) ? contrastIn(document.getElementById("p-prs")) : null,
    };
    const nisList = document.getElementById("nis");
    const newIssues = {
      shown: shown(document.getElementById("p-new")),
      seg: pressed("new-by", "data-nby"),
      segRole: document.getElementById("new-by").getAttribute("role"),
      groups: [...nisList.querySelectorAll(":scope > .ngroup")].filter(shown).map(txt),
      rows: [...nisList.querySelectorAll(":scope > .nrow")].filter(shown).map((r) => ({
        label: txt(r.querySelector('[data-part="label"]')), repo: (r.querySelector('[data-part="label"]').getAttribute("title") || "").split("#")[0],
        thread: txt(r.querySelector('[data-part="th"]')),
      })),
      contrast: shown(document.getElementById("p-new")) ? contrastIn(document.getElementById("p-new")) : null,
    };
    const cardWords = [...document.querySelectorAll("#cards .card")].map((c) => [txt(c.querySelector('[data-part="id"]')), (() => {
      const k = c.querySelector('[data-part="kw"]');
      return k && !k.hidden ? txt(k) : null;
    })()]);
    const open = document.getElementById("open");
    const rows = [...open.querySelectorAll(":scope > .tk")];
    const heads = [...open.querySelectorAll(":scope > .tgroup")];
    const chips = [...open.querySelectorAll('.tk [data-part="parent"]')].filter((c) => !c.hidden);
    const row = (label) => rows.find((r) => txt(r.querySelector('[data-part="label"]')) === label) || null;
    const watcher = row("widgets#100");
    const nested = row("widgets#111");
    return {
      viewport: [vw, vh],
      layout: document.documentElement.dataset.layout,
      theme: document.documentElement.dataset.theme,
      pageScroll: document.scrollingElement.scrollHeight > vh + 1,
      sideways: document.scrollingElement.scrollWidth > vw + 1,
      groupBy: [...document.querySelectorAll("#tix-by [data-by]")].map((b) => [b.dataset.by, b.getAttribute("aria-pressed")]),
      segRole: document.getElementById("tix-by").getAttribute("role"),
      fold: txt(document.getElementById("tix-fold")),
      groups: heads.map((g) => ({
        id: g.dataset.group, kind: g.dataset.kind, name: txt(g.querySelector('[data-part="gname"]')),
        expanded: g.querySelector(".grp-hd").getAttribute("aria-expanded"), text: txt(g), shown: shown(g),
      })),
      rows: rows.map((r) => ({
        label: txt(r.querySelector('[data-part="label"]')), init: r.dataset.init || null, cls: r.className, shown: shown(r),
        chip: r.querySelector('[data-part="parent"]') && !r.querySelector('[data-part="parent"]').hidden ? txt(r.querySelector('[data-part="parent"]')) : null,
        watch: r.querySelector('[data-part="wchip"]') && !r.querySelector('[data-part="wchip"]').hidden ? txt(r.querySelector('[data-part="wchip"]')) : null,
        pill: txt(r.querySelector('[data-part="stp"]')),
        jump: r.querySelector('[data-part="needs"]') && !r.querySelector('[data-part="needs"]').hidden ? txt(r.querySelector('[data-part="needs"]')) : null,
        note: r.querySelector('[data-part="note"]') && !r.querySelector('[data-part="note"]').hidden ? txt(r.querySelector('[data-part="note"]')) : null,
        holds: r.querySelector('[data-part="holds"]') && !r.querySelector('[data-part="holds"]').hidden ? txt(r.querySelector('[data-part="holds"]')) : null,
        step: r.querySelector('[data-part="wstep"]') && shown(r.querySelector('[data-part="wstep"]')) ? txt(r.querySelector('[data-part="wstep"]')) : null,
        dots: [...r.querySelectorAll(".st-dot")].filter(shown).length,
      })),
      subs: [...open.querySelectorAll(":scope > .tsub")].filter(shown).map(txt),
      quiet: [...open.querySelectorAll(":scope > .tquiet")].filter(shown).map(txt),
      parentChipsInDom: [...open.querySelectorAll('.tk [data-part="parent"]')].filter((c) => c.textContent).length,
      parentChipsShown: chips.filter(shown).length,
      watcherLeads: !!watcher && watcher.previousElementSibling && watcher.previousElementSibling.classList.contains("tgroup"),
      nestedUnderSub: !!nested && nested.previousElementSibling && nested.previousElementSibling.classList.contains("tsub"),
      contrastTix: shown(document.getElementById("p-tix")) ? contrastIn(document.getElementById("p-tix")) : null,
      contrastPage: contrastIn(document.body),
      prs, newIssues, cardWords, n1: slop(),
      contextBars: [...document.querySelectorAll(".fbar")].filter(shown).length,
      slotCounters: [...document.querySelectorAll("#t-slots")].filter(shown).length,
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
    await page.goto(base + "#dispatch");
    await page.waitForSelector("#open .tgroup", { state: "attached" });
    await page.waitForFunction(() => !!document.querySelector('#open .tgroup[data-group="run:run-1"]'), null, { timeout: 20000 });
    await page.waitForTimeout(300);
    await page.mouse.move(0, 0);
  };
  const click = async (sel) => {
    await page.click(sel);
    await page.waitForTimeout(150);
    await page.mouse.move(0, 0);
  };

  for (const layout of ["dispatch", "workspace"]) {
    for (const theme of ["light", "dark"]) {
      const name = `${layout}-1440-${theme}`;
      await open({ layout, theme, w: 1440, h: 900 });
      await page.screenshot({ path: `${out}/${name}.png` });
      report.stills[name] = await measure();
    }
    await open({ layout, theme: "light", w: 1280, h: 800 });
    report.stills[`${layout}-1280-light`] = await measure();
    await open({ layout, theme: "light", w: 1440, h: 900 });
    const steps = {};
    await click("#tix-fold");
    steps.expanded = await measure();
    await page.screenshot({ path: `${out}/${layout}-expanded.png`, fullPage: false });
    await click("#tix-fold");
    steps.folded = await measure();
    for (const by of ["state", "repo", "initiative"]) {
      await click(`#tix-by [data-by="${by}"]`);
      steps[by] = await measure();
    }
    await click('#open .tk [data-part="needs"]:not([hidden])');
    steps.jump = await page.evaluate(() => {
      const a = document.activeElement;
      return { focusedCard: !!(a && a.closest && a.closest("#cards")), key: a && a.closest && a.closest("#cards [data-key]") ? a.closest("#cards [data-key]").dataset.key : null };
    });
    await open({ layout, theme: "light", w: 1440, h: 900 });
    await click("#merged-hd");
    steps.mergedOpen = await measure();
    await page.screenshot({ path: `${out}/${layout}-prs-merged.png`, fullPage: false });
    await click("#merged-hd");
    for (const f of ["merged", "all", "active"]) {
      await click(`#pr-filter [data-prf="${f}"]`);
      steps["prs-" + f] = await measure();
    }
    await click(layout === "workspace" ? "#wn-issues" : "#vt-issues");
    await page.waitForSelector("#nis .nrow", { state: "visible" });
    for (const by of ["repo", "thread", "newest"]) {
      await click(`#new-by [data-nby="${by}"]`);
      steps["new-" + by] = await measure();
      if (by === "repo") await page.screenshot({ path: `${out}/${layout}-new-repo.png`, fullPage: false });
    }
    await click('#new-by [data-nby="repo"]');
    await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
    await page.evaluate(() => { try { localStorage.setItem("t3board.theme", "dark"); } catch (_) {} });
    await page.reload();
    await page.waitForSelector("#nis .nrow", { state: "visible" });
    await page.waitForTimeout(300);
    steps["new-dark"] = await measure();
    report.probes[layout] = steps;
  }
  return report;
}
