async (page) => {
  const base = "__BOARD_URL__";
  const out = "__CAPTURE_DIR__";
  const now = "2026-11-25T18:00:00Z";
  const ctxLabel = "atlas#9";
  const report = { base, now, consoleErrors: [], externalRequests: [], stills: {}, tixScroll: {}, probes: {}, phone: {}, keys: {}, zoom: {}, graph: {}, context: {} };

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
    const fullyInView = (el) => {
      if (!shown(el)) return false;
      const r = el.getBoundingClientRect();
      let top = 0, bottom = vh, left = 0, right = vw;
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a), c = a.getBoundingClientRect();
        if (cs.overflowY !== "visible") { top = Math.max(top, c.top); bottom = Math.min(bottom, c.bottom); }
        if (cs.overflowX !== "visible") { left = Math.max(left, c.left); right = Math.min(right, c.right); }
      }
      return r.top >= top - 1 && r.bottom <= bottom + 1 && r.left >= left - 1 && r.right <= right + 1;
    };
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
    const part = (el, name) => el.querySelector('[data-part="' + name + '"]');
    const needs = {
      tele: txt(document.getElementById("t-slots-n")),
      teleShown: shown(document.getElementById("t-slots")),
      wait: shown(document.getElementById("t-wait")) ? txt(document.getElementById("t-wait")) : null,
      cards: [...document.querySelectorAll("#cards .card")].filter(shown).map((c) => ({
        id: c.dataset.id, label: txt(part(c, "id")), kind: shown(part(c, "kw")) ? txt(part(c, "kw")) : null, ask: txt(part(c, "ask")),
        full: fullyInView(c),
        opts: [...c.querySelectorAll('[data-part="opts"] .btn')].filter(shown).map((b) => {
          const cs = getComputedStyle(b);
          return { text: txt(b), look: [cs.backgroundColor, cs.borderColor, cs.color, cs.fontWeight, Math.round(b.getBoundingClientRect().height)].join("|") };
        }),
        cta: shown(part(c, "replybtn")) && part(c, "replybtn").classList.contains("cta") ? txt(part(c, "replybtn")) : null,
        reply: shown(part(c, "replybtn")) && !part(c, "replybtn").classList.contains("cta"),
        bn: shown(part(c, "bn")) ? txt(part(c, "bntext")) : null,
        inspect: shown(part(c, "bnbtn")) ? txt(part(c, "bnbtn")) : null,
        rev: shown(part(c, "rev")) ? txt(part(c, "rev")) : null,
        lead: (() => {
          const a = part(c, "ask").getBoundingClientRect();
          const b = [...c.querySelectorAll('[data-part="act"] .btn')].find(shown);
          const lh = parseFloat(getComputedStyle(part(c, "ask")).lineHeight);
          return { first: b ? txt(b) : null, before: !!b && b.getBoundingClientRect().right <= a.left, row: !!b && b.getBoundingClientRect().top < a.bottom && b.getBoundingClientRect().bottom > a.top,
            lines: Math.round(a.height / lh), cut: part(c, "ask").scrollWidth > part(c, "ask").clientWidth + 1 };
        })(),
      })),
    };
    const cardWords = [...document.querySelectorAll("#cards .card")].map((c) => [txt(c.querySelector('[data-part="id"]')), (() => {
      const k = c.querySelector('[data-part="kw"]');
      return k && !k.hidden ? txt(k) : null;
    })()]);
    const ip = document.getElementById("p-init");
    const ifold = document.getElementById("init-fold");
    const box = (id) => document.getElementById(id).getBoundingClientRect();
    const init = {
      shown: shown(ip),
      between: shown(ip) && box("p-dec").bottom <= box("p-init").top + 1 && box("p-init").bottom <= box("p-tix").top + 1,
      heads: [...ip.querySelectorAll("thead th")].filter(shown).map(txt),
      count: txt(document.getElementById("n-init")),
      header: txt(ip.querySelector(".ph")),
      fold: [txt(ifold), ifold.getAttribute("aria-expanded"), ifold.getAttribute("aria-controls")],
      body: shown(document.getElementById("init-body")),
      fresh: shown(document.getElementById("init-fresh")) ? txt(document.getElementById("init-fresh")) : null,
      graphics: [...ip.querySelector(".ph").querySelectorAll('[role="img"], svg, canvas')].filter(shown).length,
      slotsHead: (() => { const th = ip.querySelector("thead .c-slots"); return th && shown(th) ? txt(th) : null; })(),
      rows: [...ip.querySelectorAll("tbody tr, tfoot tr")].map((tr) => {
        const td = [...tr.children];
        const mk = td[1].querySelector(".mark");
        const slotsWhole = () => { const c = tr.querySelector(".islots"); return !!c && shown(c) && fullyInView(c) && c.scrollWidth <= c.clientWidth + 1; };
        const keys = () => [...tr.querySelectorAll(".iopen .ikey")].map(fullyInView);
        const landing = { full: fullyInView(tr), slotsFull: slotsWhole(), keys: keys() };
        const ib = document.getElementById("init-body");
        const below = tr.getBoundingClientRect().bottom - ib.getBoundingClientRect().bottom;
        if (below > 0) ib.scrollTop += below;
        const head = Math.max(...[...ip.querySelectorAll("thead th")].filter(shown).map((th) => th.getBoundingClientRect().bottom), -Infinity);
        const clear = tr.getBoundingClientRect().top >= head - 1;
        const reach = { full: clear && fullyInView(tr), slotsFull: clear && slotsWhole(), keys: keys().map((k) => clear && k) };
        ib.scrollTop = 0;
        return {
          id: tr.dataset.init, foot: !!tr.closest("tfoot"), full: landing.full, reach: reach.full, name: txt(tr.querySelector(".iname")), meta: txt(tr.querySelector(".imeta")),
          slotsFull: landing.slotsFull, slotsReach: reach.slotsFull,
          health: txt(td[1]), glyph: !!mk && getComputedStyle(mk, "::before").content !== "none", progress: txt(td[2]),
          slots: txt(tr.querySelector(".islots")), attention: txt(tr.querySelector(".iatt")),
          open: [...tr.querySelectorAll(".iopen .ikey")].map((k, i) => ({ key: txt(k), full: landing.keys[i], reach: reach.keys[i] })),
          clipped: [...td.slice(1), ...tr.querySelectorAll(".itxt")].filter(shown).filter((c) => c.scrollWidth > c.clientWidth + 1).map(txt),
          nameWhole: (() => { const n = tr.querySelector(".iname"); return !!n && n.getBoundingClientRect().right <= td[0].getBoundingClientRect().right; })(),
        };
      }),
      contrast: shown(ip) ? contrastIn(ip) : null,
    };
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
        pillShown: !!r.querySelector('[data-part="stp"]') && shown(r.querySelector('[data-part="stp"]')),
        mark: (() => { const m = r.querySelector(".tr .mk"); return m && shown(m) ? m.getAttribute("title") : null; })(),
        jump: r.querySelector('[data-part="needs"]') && !r.querySelector('[data-part="needs"]').hidden ? txt(r.querySelector('[data-part="needs"]')) : null,
        note: r.querySelector('[data-part="note"]') && !r.querySelector('[data-part="note"]').hidden ? txt(r.querySelector('[data-part="note"]')) : null,
        noteWhole: r.querySelector('[data-part="note"]') ? r.querySelector('[data-part="note"]').scrollWidth <= r.querySelector('[data-part="note"]').clientWidth + 1 : null,
        holds: r.querySelector('[data-part="holds"]') && !r.querySelector('[data-part="holds"]').hidden ? txt(r.querySelector('[data-part="holds"]')) : null,
        step: r.querySelector('[data-part="wstep"]') && shown(r.querySelector('[data-part="wstep"]')) ? txt(r.querySelector('[data-part="wstep"]')) : null,
        dots: [...r.querySelectorAll(".st-dot")].filter(shown).length,
        title: txt(r.querySelector('[data-part="title"]')),
        seen: shown(r) ? r.innerText.replace(/\s+/g, " ").trim() : null,
        workers: [...r.querySelectorAll(".wi")].filter(shown).length,
      })),
      subs: [...open.querySelectorAll(":scope > .tsub")].filter(shown).map(txt),
      quiet: [...open.querySelectorAll(":scope > .tquiet")].filter(shown).map(txt),
      parentChipsInDom: [...open.querySelectorAll('.tk [data-part="parent"]')].filter((c) => c.textContent).length,
      parentChipsShown: chips.filter(shown).length,
      watcherLeads: !!watcher && watcher.previousElementSibling && watcher.previousElementSibling.classList.contains("tgroup"),
      nestedUnderSub: !!nested && nested.previousElementSibling && nested.previousElementSibling.classList.contains("tsub"),
      contrastTix: shown(document.getElementById("p-tix")) ? contrastIn(document.getElementById("p-tix")) : null,
      contrastPage: contrastIn(document.body),
      prs, newIssues, cardWords, needs, init, n1: slop(),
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

  const tixKeys = () => page.evaluate(() => {
    const vh = innerHeight, vw = innerWidth;
    const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
    const fullyInView = (el) => {
      const r = el.getBoundingClientRect();
      if (r.width <= 0 || r.height <= 0 || el.closest("[hidden]")) return false;
      let top = 0, bottom = vh, left = 0, right = vw;
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a), c = a.getBoundingClientRect();
        if (cs.overflowY !== "visible") { top = Math.max(top, c.top); bottom = Math.min(bottom, c.bottom); }
        if (cs.overflowX !== "visible") { left = Math.max(left, c.left); right = Math.min(right, c.right); }
      }
      return r.top >= top - 1 && r.bottom <= bottom + 1 && r.left >= left - 1 && r.right <= right + 1;
    };
    const open = document.getElementById("open");
    const keys = [];
    let group = null;
    const legible = (el) => !!el && fullyInView(el) && el.scrollWidth <= el.clientWidth + 1;
    for (const el of open.children) {
      if (el.classList.contains("tgroup")) group = el.dataset.group;
      const [kind, parts] = el.classList.contains("tk") ? ["row", [el.querySelector('[data-part="label"]')]]
        : el.classList.contains("tgroup") ? ["header", [el.querySelector('[data-part="gkeys"]')]]
        : el.classList.contains("tquiet") ? ["quiet", [...el.querySelectorAll(".mono")]] : [null, []];
      for (const part of parts.filter(legible)) {
        for (const m of txt(part).matchAll(/[a-z]+#\d+/g)) keys.push([m[0], group, kind]);
      }
    }
    return { top: Math.round(open.scrollTop), height: open.clientHeight, total: open.scrollHeight, keys };
  });

  const tixScroll = async (layout) => {
    const landing = await tixKeys();
    const slices = [];
    for (let k = 1, at = landing; k <= 12 && at.top + at.height < at.total - 1; k++) {
      await page.evaluate(() => {
        const open = document.getElementById("open");
        const edge = open.getBoundingClientRect().top + open.clientHeight;
        const next = [...open.children].find((el) => el.getBoundingClientRect().bottom > edge + 1);
        const d = next ? next.getBoundingClientRect().top - open.getBoundingClientRect().top : 0;
        open.scrollTop += d >= 2 ? d : open.clientHeight;
      });
      await page.waitForTimeout(150);
      await page.mouse.move(0, 0);
      await page.screenshot({ path: `${out}/${layout}-tix-scroll-${k}.png` });
      at = { scrolls: k, ...(await tixKeys()) };
      slices.push(at);
    }
    return { landing, slices };
  };

  const phone = () => page.evaluate(() => {
    const vw = innerWidth, vh = innerHeight;
    const shown = (el) => {
      if (!el || el.closest("[hidden]")) return false;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden") return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };
    const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
    const box = (el) => { const r = el.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), left: Math.round(r.left), right: Math.round(r.right), height: Math.round(r.height) }; };
    const fullyInView = (el) => {
      if (!shown(el)) return false;
      const r = el.getBoundingClientRect();
      let top = 0, bottom = vh, left = 0, right = vw;
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a), c = a.getBoundingClientRect();
        if (cs.overflowY !== "visible") { top = Math.max(top, c.top); bottom = Math.min(bottom, c.bottom); }
        if (cs.overflowX !== "visible") { left = Math.max(left, c.left); right = Math.min(right, c.right); }
      }
      return r.top >= top - 1 && r.bottom <= bottom + 1 && r.left >= left - 1 && r.right <= right + 1;
    };
    const bar = document.getElementById("phone-bar");
    const main = document.getElementById("main");
    const stacked = (row, first, second, age) => {
      const a = row.querySelector(first), b = row.querySelector(second), g = row.querySelector(age);
      if (!a || !b || !g || !shown(a) || !shown(b) || !shown(g)) return null;
      const ra = a.getBoundingClientRect(), rb = b.getBoundingClientRect(), rg = g.getBoundingClientRect(), rr = row.getBoundingClientRect();
      return { second: rb.top >= ra.bottom - 2, ageRight: rr.right - rg.right <= 16, ageBelow: rg.top >= ra.bottom - 2 };
    };
    const tixRows = [...document.querySelectorAll("#open > .tk")].filter(shown).map((r) => ({
      label: txt(r.querySelector('[data-part="label"]')),
      titleWhole: (() => { const t = r.querySelector('[data-part="title"]'); const cs = getComputedStyle(t); return cs.whiteSpace !== "nowrap" && cs.textOverflow !== "ellipsis" && cs.webkitLineClamp === "none"; })(),
      ...stacked(r, '[data-part="label"]', ['[data-part="stp"]', '[data-part="wstep"]', '[data-part="parent"]', '[data-part="needs"]'].find((q) => r.querySelector(q) && shown(r.querySelector(q))) || '[data-part="stp"]', '[data-part="tm"]'),
    }));
    const prRows = [...document.querySelectorAll("#prs > .prow")].filter(shown).map((r) => ({
      pr: txt(r.querySelector('[data-part="pb"]')),
      ...stacked(r, '[data-part="pt"]', '[data-part="pp"]', '[data-part="age"]'),
      statusOnLine2: (() => { const v = r.querySelector('[data-part="pv"]'), pp = r.querySelector('[data-part="pp"]'); return Math.abs(v.getBoundingClientRect().top - pp.getBoundingClientRect().top) <= 6; })(),
    }));
    const wide = [...main.querySelectorAll("*")].filter((el) => shown(el) && el.getBoundingClientRect().right > vw + 1 && !el.closest(".pbar")).map((el) => el.className || el.tagName).slice(0, 5);
    const ph = (id, ctl) => { const p = document.getElementById(id); const h = p.querySelector(".ph h2"), c = p.querySelector(ctl); return shown(p) ? { titleAbove: c.getBoundingClientRect().top >= h.getBoundingClientRect().bottom - 2 } : null; };
    return {
      viewport: [vw, vh],
      sideways: document.scrollingElement.scrollWidth > vw + 1 || main.scrollWidth > main.clientWidth + 1,
      wide,
      header: box(document.querySelector("header.top")),
      bar: shown(bar) ? { ...box(bar), role: bar.getAttribute("role"), label: bar.getAttribute("aria-label") } : null,
      tabs: [...bar.querySelectorAll("[data-ptab]")].filter(shown).map((b) => ({ key: b.dataset.ptab, text: txt(b), selected: b.getAttribute("aria-selected"), height: Math.round(b.getBoundingClientRect().height) })),
      viewTabs: shown(document.getElementById("views")),
      wnav: shown(document.getElementById("wnav")),
      panes: { dec: shown(document.getElementById("p-dec")), init: shown(document.getElementById("p-init")), tix: shown(document.getElementById("p-tix")), prs: shown(document.getElementById("p-prs")) },
      init: {
        heads: [...document.querySelectorAll("#p-init thead th")].filter(shown).map(txt),
        rows: [...document.querySelectorAll("#p-init tbody tr, #p-init tfoot tr")].filter(shown).length,
        clipped: [...document.querySelectorAll("#p-init td")].filter(shown).filter((c) => c.scrollWidth > c.clientWidth + 1).map(txt),
        top: Math.round(document.getElementById("p-init").getBoundingClientRect().top),
      },
      tixTop: Math.round(document.getElementById("p-tix").getBoundingClientRect().top),
      prsTop: Math.round(document.getElementById("p-prs").getBoundingClientRect().top),
      cards: [...document.querySelectorAll("#cards .card")].filter(shown).map((c) => ({ id: c.dataset.id, full: fullyInView(c), ...box(c) })),
      cardButtons: [...document.querySelectorAll("#cards .card .act .btn")].filter(shown).map((b) => Math.round(b.getBoundingClientRect().height)),
      tixRows, prRows,
      phTix: ph("p-tix", "#tix-by"), phPrs: ph("p-prs", "#pr-filter"),
    };
  });

  const keys = async (layout) => {
    const k = {};
    const focus = () => page.evaluate(() => {
      const a = document.activeElement;
      const cs = a ? getComputedStyle(a) : null;
      const list = a && a.closest ? a.closest("#open, #prs, #nis, #cards") : null;
      const row = a && a.dataset && a.dataset.key ? a : null;
      const head = a && a.closest && a.closest(".tgroup, .tquiet, .ngroup");
      return {
        list: list ? list.id : null,
        kind: row ? "row" : head ? "head" : a ? a.tagName.toLowerCase() : null,
        key: row ? row.dataset.key : head ? head.dataset.group || null : a ? a.id || null : null,
        text: a ? a.textContent.replace(/\s+/g, " ").trim().slice(0, 40) : "",
        outline: cs ? [cs.outlineStyle, cs.outlineWidth] : null,
        expanded: a && a.getAttribute ? a.getAttribute("aria-expanded") : null,
      };
    });
    const live = () => page.evaluate(() => document.getElementById("live").textContent);
    const press = async (key) => { await page.keyboard.press(key); await page.waitForTimeout(150); };
    await open({ layout, theme: "light", w: 1440, h: 900 });
    k.skip = await page.evaluate(() => [...document.querySelectorAll(".skip a")].map((a) => ({ text: a.textContent, hidden: a.hidden, href: a.getAttribute("href"), target: !!document.querySelector(a.getAttribute("href")) })));
    await press("Tab");
    k.skipFocus = await page.evaluate(() => { const a = document.activeElement; const r = a.getBoundingClientRect(); return { text: a.textContent, visible: r.width > 0 && r.left >= 0 && r.top >= 0 }; });
    const viaSkip = async (text) => {
      await page.evaluate(() => document.activeElement && document.activeElement.blur());
      await page.evaluate((t) => [...document.querySelectorAll(".skip a")].find((a) => a.textContent === t).focus(), text);
      await press("Enter");
      return focus();
    };
    k.skipTo = { needs: await viaSkip("Skip to Needs you"), init: await viaSkip("Skip to Initiatives"), tix: await viaSkip("Skip to Issues in progress"), prs: await viaSkip("Skip to PRs in progress") };
    await viaSkip("Skip to Issues in progress");
    await press("k");
    const walk = [await focus()];
    const expected = await page.evaluate(() => [...document.getElementById("open").children].filter((el) => !el.hidden && el.getAttribute("aria-hidden") !== "true")
      .map((el) => (el.dataset.key ? ["row", el.dataset.key] : ["head", el.dataset.group || null])));
    for (let i = 1; i < expected.length; i++) { await press("j"); walk.push(await focus()); }
    await press("k");
    k.jk = { expected, walk: walk.map((f) => [f.kind, f.key]), back: await focus(), outlines: [...new Set(walk.map((f) => f.outline.join(" ")))] };
    await viaSkip("Skip to Issues in progress");
    await press("k");
    const head = await focus();
    await press("Space");
    const folded = await focus();
    const foldSaid = await live();
    await press("Enter");
    k.toggle = { head, folded, unfolded: await focus(), said: foldSaid };
    await viaSkip("Skip to Issues in progress");
    const row = await focus();
    const scroll0 = await page.evaluate(() => document.getElementById("main").scrollTop);
    await press("Enter");
    const opened = await page.evaluate(() => ({ open: document.getElementById("drawer").classList.contains("open"), focus: document.activeElement.id, dialog: document.getElementById("drawer").getAttribute("role"), modal: document.getElementById("drawer").getAttribute("aria-modal") }));
    const openSaid = await live();
    await press("Escape");
    const closed = { ...(await focus()), open: await page.evaluate(() => document.getElementById("drawer").classList.contains("open")), scroll: await page.evaluate(() => document.getElementById("main").scrollTop) };
    await press("Space");
    const spaceOpen = await page.evaluate(() => document.getElementById("drawer").classList.contains("open"));
    await press("Escape");
    k.drawer = { row, opened, openSaid, closed, scroll0, spaceOpen, afterSpace: await focus() };
    const by = {};
    for (const [key, want] of [["s", "state"], ["r", "repo"], ["i", "initiative"]]) {
      await press("g");
      await press(key);
      by[want] = { pressed: await page.evaluate(() => [...document.querySelectorAll("#tix-by [data-by]")].filter((b) => b.getAttribute("aria-pressed") === "true").map((b) => b.dataset.by)), said: await live() };
    }
    k.groupBy = by;
    await press("/");
    const search = await focus();
    await press("j");
    const typed = await page.evaluate(() => ({ focus: document.activeElement.id, value: document.getElementById("filter-q").value }));
    await page.evaluate(() => { const q = document.getElementById("filter-q"); q.value = ""; q.dispatchEvent(new Event("input")); q.blur(); });
    k.search = { search, typed };
    const views = {};
    for (const n of ["2", "3", "4", "1"]) { await press(n); views[n] = await page.evaluate(() => document.getElementById("app").dataset.view); }
    k.views = views;
    k.theme = [];
    for (let i = 0; i < 3; i++) {
      await press("t");
      k.theme.push([await page.evaluate(() => document.documentElement.dataset.theme), await live()]);
    }
    await open({ layout, theme: "light", w: 1440, h: 900 });
    k.rescue = await page.evaluate(() => {
      const row = [...document.querySelectorAll("#prs > .prow")].find((r) => !r.hidden && r.dataset.init === "run:run-1");
      row.focus();
      const before = document.activeElement === row;
      togglePrGroup("run:run-1");
      const a = document.activeElement;
      const g = a.closest && a.closest(".tgroup");
      return { before, hidden: row.hidden, focus: g ? ["head", g.dataset.group] : [a.tagName, a.id] };
    });
    await page.emulateMedia({ colorScheme: "light", reducedMotion: "no-preference" });
    k.motion = { normal: await page.evaluate(() => getComputedStyle(document.querySelector("#open .grp-hd .chev")).transitionDuration) };
    await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });
    k.motion.reduce = await page.evaluate(() => getComputedStyle(document.querySelector("#open .grp-hd .chev")).transitionDuration);
    k.glyphs = await page.evaluate(() => {
      const shown = (el) => !el.closest("[hidden]") && el.getClientRects().length > 0 && getComputedStyle(el).display !== "none";
      const marks = [...document.querySelectorAll("#main .spill.mark")].filter((el) => shown(el) && el.textContent.trim());
      const glyph = (el) => { const b = getComputedStyle(el, "::before"); return b.content !== "none" && b.display !== "none" && parseFloat(b.width) >= 8; };
      const bare = marks.filter((el) => !glyph(el) && !(el.querySelector(".w") && glyph(el.querySelector(".w"))));
      return { marks: marks.length, bare: bare.map((el) => el.textContent.trim()).slice(0, 10) };
    });
    k.landmarks = await page.evaluate(() => ({
      header: !!document.querySelector("header.top"),
      views: [document.getElementById("views").tagName, document.getElementById("views").getAttribute("role"), document.getElementById("views").getAttribute("aria-label")],
      wnav: [document.getElementById("wnav").tagName, document.getElementById("wnav").getAttribute("aria-label"), [...document.querySelectorAll("#wnav [aria-current]")].map((b) => b.getAttribute("aria-current"))],
      main: document.getElementById("main").tagName,
      drawer: [document.getElementById("drawer").tagName, document.getElementById("drawer").getAttribute("role"), document.getElementById("drawer").getAttribute("aria-modal"), document.getElementById("drawer").getAttribute("aria-labelledby")],
      live: [document.getElementById("live").getAttribute("aria-live"), document.getElementById("live").getAttribute("aria-atomic")],
      heads: [...document.querySelectorAll("#open .grp-hd, #prs .grp-hd")].every((b) => b.tagName === "BUTTON" && b.hasAttribute("aria-expanded")),
      segs: ["tix-by", "pr-filter", "new-by"].map((id) => [document.getElementById(id).getAttribute("role"), [...document.getElementById(id).querySelectorAll("button")].every((b) => b.hasAttribute("aria-pressed"))]),
    }));
    return k;
  };

  const zoom = async (layout) => {
    const z = {};
    const dr = () => page.evaluate(() => {
      const d = document.getElementById("drawer");
      const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
      const dp = (name) => d.querySelector('[data-part="' + name + '"]');
      const vis = (el) => !!el && !el.hidden && !el.closest("[hidden]") && el.getBoundingClientRect().height > 0;
      const a = document.activeElement;
      const first = document.querySelector("#cards .card[data-key]");
      const r = d.getBoundingClientRect();
      return {
        open: d.classList.contains("open"), view: document.getElementById("app").dataset.view, width: Math.round(r.width),
        dialog: [d.getAttribute("role"), d.getAttribute("aria-modal")], title: txt(dp("title")),
        crumb: [...dp("crumb").children].map(txt), crumbCurrent: txt(dp("crumb").querySelector("[aria-current]")),
        needJump: vis(document.getElementById("dr-need-jump")) ? txt(document.getElementById("dr-need-jump")) : null,
        topJump: vis(document.getElementById("top-need-jump")) ? txt(document.getElementById("top-need-jump")) : null,
        sections: [...d.querySelectorAll(".dr-sec")].filter(vis).map((x) => txt(x.querySelector("h3"))),
        head: vis(dp("zhead")) ? txt(dp("zhead")) : null,
        chain: vis(dp("chain")) ? txt(dp("chain-l")) : null,
        chainButtons: vis(dp("chain")) ? [...dp("chain-l").querySelectorAll("button")].map(txt) : [],
        tix: vis(dp("ztix")) ? [...dp("ztix-l").children].map(txt) : [],
        prs: vis(dp("zprs")) ? [...dp("zprs-l").children].map(txt) : [],
        backlog: vis(dp("blog")) ? [...dp("blog-b").children].map(txt) : [],
        down: vis(dp("down")) ? [...dp("down-l").children].map((tr) => [...tr.children].map(txt)) : [],
        downN: txt(dp("down-n")),
        text: txt(d),
        focus: a ? { id: a.id || null, part: a.dataset ? a.dataset.part || null : null, init: a.closest && a.closest("tr[data-init]") ? a.closest("tr[data-init]").dataset.init : null,
          inspect: !!(a.classList && a.classList.contains("iinsp")), firstCard: !!first && a === first, inDrawer: d.contains(a) } : null,
        scroll: { open: document.getElementById("open").scrollTop, prs: document.getElementById("prs").scrollTop, main: document.getElementById("main").scrollTop },
        live: txt(document.getElementById("live")),
      };
    });
    const go = '#init-rows tr[data-init="run:run-1"] .iinsp';
    await open({ layout, theme: "light", w: 1440, h: 900 });
    await click("#tix-fold");
    z.before = await page.evaluate((sel) => {
      for (const id of ["open", "prs"]) document.getElementById(id).scrollTop = 48;
      document.querySelector(sel).focus();
      return { view: document.getElementById("app").dataset.view, open: document.getElementById("open").scrollTop, prs: document.getElementById("prs").scrollTop,
        label: document.querySelector(sel).getAttribute("aria-label"), text: document.querySelector(sel).textContent };
    }, go);
    await click(go);
    z.init = await dr();
    await page.screenshot({ path: `${out}/${layout}-zoom-initiative.png` });
    await click('#drawer [data-part="chain-l"] button');
    z.item = await dr();
    await page.screenshot({ path: `${out}/${layout}-zoom-item.png` });
    await page.click('#drawer [data-part="crumb"] li:nth-child(2) button');
    await page.waitForTimeout(150);
    z.crumbBack = await dr();
    await page.keyboard.press("j");
    await page.waitForTimeout(100);
    z.jKept = (await dr()).focus;
    await page.keyboard.press("Escape");
    await page.waitForTimeout(200);
    z.closed = await dr();
    await page.click('#init-rows tr[data-init="epic:acme/gizmo#20"] td:first-child');
    await page.waitForTimeout(150);
    z.row = await dr();
    await page.click('#drawer [data-part="crumb"] li:first-child button');
    await page.waitForTimeout(200);
    z.crumbClose = await dr();
    await click(go);
    await page.mouse.click(200, 400);
    await page.waitForTimeout(200);
    z.backdrop = await dr();
    const cardsIn = async () => (await measure()).needs.cards.map((c) => c.full);
    await click(go);
    await click("#dr-need-jump");
    z.jumpLanding = { ...(await dr()), cards: await cardsIn() };
    await click(go);
    await click("#top-need-jump");
    z.jumpBar = { ...(await dr()), cards: await cardsIn() };
    await click(layout === "workspace" ? "#wn-graph" : "#vt-queue");
    await page.waitForSelector('#gz-sum [data-gnode-group="run:run-1"]', { state: "attached" });
    await click('#gz-sum [data-gnode-group="run:run-1"]');
    await page.waitForSelector('#gz-cols .xnode[data-id="acme/widgets#103"]', { state: "attached" });
    await page.evaluate(() => document.querySelector('#gz-cols .xnode[data-id="acme/widgets#103"]').click());
    await page.waitForTimeout(150);
    z.queueOpen = await dr();
    await click("#dr-need-jump");
    z.jumpQueue = { ...(await dr()), cards: await cardsIn() };
    await open({ layout, theme: "light", w: 390, h: 844 });
    await page.click('#phone-bar [data-ptab="initiatives"]');
    await page.waitForTimeout(200);
    await page.focus(go);
    await page.keyboard.press("Enter");
    await page.waitForTimeout(150);
    z.phoneKey = await dr();
    await page.keyboard.press("Escape");
    await page.waitForTimeout(200);
    z.phoneKeyBack = await dr();
    await page.click('#phone-bar [data-ptab="issues"]');
    await page.waitForTimeout(200);
    await page.click('#open .tk[data-key] [data-part="title"]');
    await page.waitForTimeout(150);
    z.phoneOpen = await dr();
    await page.screenshot({ path: `${out}/${layout}-390-zoom.png` });
    await click("#dr-need-jump");
    const ph = await phone();
    z.jumpPhone = { ...(await dr()), cards: ph.cards.map((c) => c.full && c.bottom <= ph.viewport[1]), sideways: ph.sideways };
    return z;
  };

  const graphNow = () => page.evaluate(() => {
    const vh = innerHeight, vw = innerWidth;
    const shown = (el) => {
      if (!el || el.closest("[hidden]")) return false;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden") return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0;
    };
    const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
    const fullyInView = (el) => {
      if (!shown(el)) return false;
      const r = el.getBoundingClientRect();
      let top = 0, bottom = vh, left = 0, right = vw;
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a), c = a.getBoundingClientRect();
        if (cs.overflowY !== "visible") { top = Math.max(top, c.top); bottom = Math.min(bottom, c.bottom); }
        if (cs.overflowX !== "visible") { left = Math.max(left, c.left); right = Math.min(right, c.right); }
      }
      return r.top >= top - 1 && r.bottom <= bottom + 1 && r.left >= left - 1 && r.right <= right + 1;
    };
    const parseRgb = (s) => { const m = s.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)/); return m ? [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]] : null; };
    const lum = ([r, g, b]) => { const f = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
    const effBg = (el) => { for (let cur = el; cur; cur = cur.parentElement) { const bg = parseRgb(getComputedStyle(cur).backgroundColor); if (bg && bg[3] > 0.9) return bg; } return parseRgb(getComputedStyle(document.body).backgroundColor); };
    const contrastIn = (root) => {
      let min = 99, worst = null;
      for (const el of root.querySelectorAll("*")) {
        if (!shown(el) || !fullyInView(el)) continue;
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
    const box = (id) => document.getElementById(id).getBoundingClientRect();
    const main = document.getElementById("main").getBoundingClientRect();
    const g = box("p-graph"), f = box("p-flow");
    const slop = [...document.querySelectorAll("#view-queue .pane, #view-queue .gzn, #view-queue .xnode")].filter(shown)
      .filter((el) => { const cs = getComputedStyle(el); return (cs.backgroundImage && cs.backgroundImage !== "none") || (cs.boxShadow && cs.boxShadow !== "none"); }).length;
    const a = document.activeElement;
    const bn = document.getElementById("gz-bn");
    return {
      view: document.getElementById("app").dataset.view,
      mode: document.getElementById("view-queue").dataset.gz || null,
      pageScroll: document.scrollingElement.scrollHeight > vh + 1,
      sideways: document.scrollingElement.scrollWidth > vw + 1 || document.getElementById("main").scrollWidth > document.getElementById("main").clientWidth + 1,
      graphFirst: g.top < f.top,
      split: { graph: +(g.height / main.height).toFixed(3), flow: +(f.height / main.height).toFixed(3), flowBottom: Math.round(f.bottom), mainBottom: Math.round(main.bottom) },
      header: txt(document.querySelector("#p-graph .ph")),
      seg: [...document.querySelectorAll("#gz-seg [data-gz]")].map((b) => [b.dataset.gz, txt(b), b.getAttribute("aria-pressed")]),
      segRole: document.getElementById("gz-seg").getAttribute("role"),
      cp: shown(document.getElementById("gz-cp")) ? txt(document.getElementById("gz-cp")) : null,
      fresh: shown(document.getElementById("graph-fresh")) ? txt(document.getElementById("graph-fresh")) : null,
      banner: shown(bn) ? { text: txt(bn), oneLine: bn.getBoundingClientRect().height <= 32, inView: fullyInView(bn) } : null,
      summary: [...document.querySelectorAll("#gz-sum .gzn")].filter(shown).map((b) => ({
        id: b.dataset.gnodeGroup, inView: fullyInView(b), expanded: b.getAttribute("aria-expanded"),
        lines: [...b.children].map(txt), label: b.getAttribute("aria-label"),
      })),
      compact: document.getElementById("gz-sum").classList.contains("compact"),
      expanded: shown(document.getElementById("gz-exp")) ? {
        head: txt(document.getElementById("gz-exp-h")), note: txt(document.getElementById("gz-exp-note")),
        cols: [...document.querySelectorAll("#gz-cols .gzcol")].map((c) => [txt(c.querySelector("h4")), [...c.querySelectorAll(".xnode")].map((n) => n.dataset.id)]),
        nodes: [...document.querySelectorAll("#gz-cols .xnode")].map((n) => ({ id: n.dataset.id, cls: n.className, inView: fullyInView(n), tag: txt(n.querySelector(".xtag")),
          border: getComputedStyle(n).borderTopColor, meta: txt(n.querySelector(".xm")) })),
      } : null,
      flow: {
        ready: txt(document.getElementById("h-flow-r")),
        blocked: txt(document.getElementById("flow-blocked-btn")),
        rows: [...document.querySelectorAll("#flow-q > li")].map((li) => ({ label: txt(li.querySelector(".tl")), slot: txt(li.querySelector('[data-part="slot"]')), pills: li.querySelectorAll(".spill").length })),
        held: [...document.querySelectorAll("#flow-b > li")].map((li) => ({ label: txt(li.querySelector(".tl")), hot: li.classList.contains("hot") })),
      },
      focus: a ? { id: a.dataset ? a.dataset.id || a.dataset.gnodeGroup || null : null, cls: a.className || "" } : null,
      drawer: { open: document.getElementById("drawer").classList.contains("open"), title: txt(document.querySelector('#drawer [data-part="title"]')),
        crumb: [...document.querySelectorAll('#drawer [data-part="crumb"] li')].map(txt) },
      contrast: contrastIn(document.getElementById("view-queue")),
      slop,
    };
  });

  const cardContext = async (layout) => {
    const ctx = {};
    const at = () => page.evaluate((label) => {
      const c = [...document.querySelectorAll("#cards .card[data-key]")].find((x) => x.querySelector('[data-part="id"]').textContent.trim() === label);
      return c ? `#cards .card[data-key="${c.dataset.key}"]` : null;
    }, ctxLabel);
    const read = (sel) => page.evaluate((sel) => {
      const d = document.getElementById("cc-dlg");
      const card = document.querySelector(sel);
      const txt = (el) => (el && !el.closest("[hidden]") ? el.textContent.replace(/\s+/g, " ").trim() : null);
      const raw = (el) => (el && !el.closest("[hidden]") ? el.textContent : null);
      const r = d.getBoundingClientRect();
      const a = document.activeElement;
      const se = document.scrollingElement;
      return {
        open: d.open, modal: d.open && d.matches(":modal"), hash: location.hash, view: document.getElementById("app").dataset.view,
        drawer: document.getElementById("drawer").classList.contains("open"),
        title: txt(document.getElementById("cc-h")), kind: txt(document.getElementById("cc-kw")),
        ask: txt(document.getElementById("cc-ask")), cardAsk: txt(card.querySelector('[data-part="ask"]')),
        msg: raw(document.getElementById("cc-msg")), thread: raw(document.getElementById("cc-th")), note: txt(document.getElementById("cc-th-note")),
        inView: d.open && r.width > 0 && r.top >= 0 && r.left >= 0 && r.bottom <= innerHeight && r.right <= innerWidth,
        sideways: se.scrollWidth > se.clientWidth || d.scrollWidth > d.clientWidth + 1,
        focus: !a ? null : a.id || (a.dataset && (a.dataset.part || a.dataset.key)) || a.tagName.toLowerCase(),
        cardKey: card.dataset.key,
      };
    }, sel);
    const settle = async () => { await page.waitForFunction(() => !/Loading/.test(document.getElementById("cc-dlg").textContent), null, { timeout: 5000 }).catch(() => {}); await page.waitForTimeout(150); };
    await open({ layout, theme: "light", w: 1440, h: 900 });
    let sel = await at();
    if (!sel) return { missing: ctxLabel };
    await page.click(`${sel} [data-part="ask"]`);
    await settle();
    ctx.tap = await read(sel);
    await page.screenshot({ path: `${out}/${layout}-card-context.png`, fullPage: false });
    await page.keyboard.press("Escape");
    await page.waitForTimeout(150);
    ctx.tapEsc = await read(sel);
    await page.focus(`${sel} [data-part="fullbtn"]`);
    await page.keyboard.press("Enter");
    await settle();
    ctx.key = await read(sel);
    await page.keyboard.press("Escape");
    await page.waitForTimeout(150);
    ctx.keyEsc = await read(sel);
    await open({ layout, theme: "dark", w: 1440, h: 900 });
    sel = await at();
    await page.click(`${sel} [data-part="ask"]`);
    await settle();
    ctx.dark = await read(sel);
    await page.screenshot({ path: `${out}/${layout}-card-context-dark.png`, fullPage: false });
    await open({ layout, theme: "light", w: 390, h: 844 });
    sel = await at();
    await page.click(`${sel} [data-part="ask"]`);
    await settle();
    ctx.phone = await read(sel);
    await page.screenshot({ path: `${out}/${layout}-390-card-context.png`, fullPage: false });
    await page.keyboard.press("Escape");
    await page.waitForTimeout(150);
    ctx.phoneEsc = await read(sel);
    return ctx;
  };

  const graphProbe = async (layout) => {
    const g = {};
    const toQueue = () => click(layout === "workspace" ? "#wn-graph" : "#vt-queue");
    const ready = () => page.waitForSelector('#gz-sum [data-gnode-group="run:run-1"]', { state: "visible", timeout: 20000 });
    for (const [key, w, hh, theme] of [["arrive", 1440, 900, "light"], ["arriveDark", 1440, 900, "dark"], ["arrive1280", 1280, 800, "light"]]) {
      await open({ layout, theme, w, h: hh });
      await toQueue();
      await ready();
      await page.waitForTimeout(200);
      g[key] = await graphNow();
      if (key === "arrive") await page.screenshot({ path: `${out}/${layout}-queue.png` });
    }
    await click('#gz-sum [data-gnode-group="run:run-1"]');
    await page.waitForSelector("#gz-exp:not([hidden])");
    await page.waitForTimeout(150);
    g.expand1280 = await graphNow();
    await open({ layout, theme: "light", w: 1440, h: 900 });
    await toQueue();
    await ready();
    await click('#gz-sum [data-gnode-group="run:run-1"]');
    await page.waitForSelector("#gz-exp:not([hidden])");
    await page.waitForTimeout(150);
    g.expanded = await graphNow();
    await page.screenshot({ path: `${out}/${layout}-queue-expanded.png` });
    await page.focus('#gz-cols .xnode[data-id="acme/widgets#103"]');
    await page.keyboard.press("Enter");
    await page.waitForTimeout(200);
    g.inspect = await graphNow();
    await page.keyboard.press("Escape");
    await page.waitForTimeout(200);
    g.inspectBack = await graphNow();
    await click("#gz-collapse");
    g.collapsed = await graphNow();
    await click("#gz-cp");
    g.critical = await graphNow();
    await open({ layout, theme: "light", w: 1440, h: 900 });
    await click('#init-rows tr[data-init="run:run-1"] .iinsp');
    g.chain = await page.evaluate(() => [...document.querySelectorAll('#drawer [data-part="chain-l"] button')].map((b) => b.textContent.trim()));
    await page.evaluate(() => [...document.querySelectorAll('#drawer [data-part="chain-l"] button')].find((b) => b.textContent.trim() === "Trace on Graph").click());
    await page.waitForTimeout(250);
    g.trace = await graphNow();
    await page.screenshot({ path: `${out}/${layout}-queue-trace.png` });
    await open({ layout, theme: "light", w: 390, h: 844 });
    await page.click('#phone-bar [data-ptab="graph"]');
    await ready();
    await page.waitForTimeout(200);
    g.phone = await graphNow();
    return g;
  };

  for (const layout of ["dispatch", "workspace"]) {
    report.graph[layout] = await graphProbe(layout);
    for (const theme of ["light", "dark"]) {
      const name = `${layout}-1440-${theme}`;
      await open({ layout, theme, w: 1440, h: 900 });
      await page.screenshot({ path: `${out}/${name}.png` });
      report.stills[name] = await measure();
    }
    await open({ layout, theme: "light", w: 1280, h: 800 });
    report.stills[`${layout}-1280-light`] = await measure();
    await open({ layout, theme: "light", w: 1440, h: 900 });
    report.tixScroll[layout] = await tixScroll(layout);
    await open({ layout, theme: "light", w: 1440, h: 900 });
    const steps = {};
    await click("#init-fold");
    steps.initFolded = await measure();
    await click("#init-fold");
    steps.initOpened = await measure();
    await click("#tix-fold");
    steps.expanded = await measure();
    await page.screenshot({ path: `${out}/${layout}-expanded.png`, fullPage: false });
    await click("#tix-fold");
    steps.folded = await measure();
    for (const by of ["state", "repo", "initiative"]) {
      await click(`#tix-by [data-by="${by}"]`);
      steps[by] = await measure();
    }
    const jumpFrom = await page.evaluate(() => {
      const b = document.querySelector('#open .tk [data-part="needs"]:not([hidden])');
      const row = b && b.closest(".tk");
      return { button: b ? b.textContent.replace(/\s+/g, " ").trim() : null, thread: row ? row.dataset.thread || null : null };
    });
    await click('#open .tk [data-part="needs"]:not([hidden])');
    steps.jump = await page.evaluate((from) => {
      const a = document.activeElement;
      const card = a && a.closest ? a.closest("#cards [data-key]") : null;
      return { ...from, focusedCard: !!(a && a.closest && a.closest("#cards")), key: card ? card.dataset.key : null, ticket: card ? card.dataset.ticket || null : null };
    }, jumpFrom);
    await open({ layout, theme: "light", w: 1440, h: 900 });
    await click('#cards [data-part="bnbtn"]');
    steps.inspect = await page.evaluate(() => ({
      open: document.getElementById("drawer").classList.contains("open"),
      title: document.querySelector('#drawer [data-part="title"]') ? document.querySelector('#drawer [data-part="title"]').textContent.replace(/\s+/g, " ").trim() : null,
      label: document.getElementById("drawer").textContent.includes("widgets#103"),
      view: document.getElementById("app").dataset.view,
    }));
    await page.keyboard.press("Escape");
    await page.waitForTimeout(150);
    steps.inspect.back = await page.evaluate(() => ({ open: document.getElementById("drawer").classList.contains("open"), focus: document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.part || null : null }));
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
    const ph = {};
    await open({ layout, theme: "light", w: 390, h: 844 });
    ph.landing = await phone();
    await page.screenshot({ path: `${out}/${layout}-390-light.png` });
    await page.click('#phone-bar [data-ptab="initiatives"]');
    await page.waitForTimeout(200);
    ph.initiatives = await phone();
    await page.screenshot({ path: `${out}/${layout}-390-initiatives.png` });
    await page.click('#phone-bar [data-ptab="issues"]');
    await page.waitForTimeout(200);
    ph.issues = await phone();
    await page.screenshot({ path: `${out}/${layout}-390-issues.png` });
    await page.click('#phone-bar [data-ptab="prs"]');
    await page.waitForTimeout(200);
    ph.prs = await phone();
    await page.click('#phone-bar [data-ptab="all"]');
    await page.waitForTimeout(200);
    ph.all = await phone();
    report.phone[layout] = ph;
    report.keys[layout] = await keys(layout);
    report.zoom[layout] = await zoom(layout);
    report.context[layout] = await cardContext(layout);
  }
  return report;
}
