async (page) => {
  const base = "__MOCKUP_URL__";
  const out = "__CAPTURE_DIR__";
  const report = { base, cspErrors: [], consoleErrors: [], externalRequests: [], stills: {}, probes: {}, gates: {} };

  page.on("console", (msg) => {
    if (msg.type() === "error") report.consoleErrors.push(msg.text());
  });
  page.on("pageerror", (err) => report.consoleErrors.push(String(err)));
  await page.route("**/*", (route) => {
    const url = route.request().url();
    if (url.startsWith("http://127.0.0.1:") || url === "about:blank") {
      return route.continue();
    }
    report.externalRequests.push(url);
    return route.abort();
  });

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
      return bottom - top >= Math.min(r.height, 20) - 1;
    };
    const fullyInView = (el) => {
      if (!shown(el)) return false;
      const r = el.getBoundingClientRect();
      let top = 0, bottom = vh, left = 0, right = vw;
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a);
        const c = a.getBoundingClientRect();
        if (cs.overflowY !== "visible") {
          top = Math.max(top, c.top);
          bottom = Math.min(bottom, c.bottom);
        }
        if (cs.overflowX !== "visible") {
          left = Math.max(left, c.left);
          right = Math.min(right, c.right);
        }
      }
      return r.top >= top - 1 && r.bottom <= bottom + 1 && r.left >= left - 1 && r.right <= right + 1;
    };
    const txt = (el) => (el ? el.textContent.replace(/\s+/g, " ").trim() : "");
    const rect = (el) => {
      if (!shown(el)) return null;
      const r = el.getBoundingClientRect();
      return { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
    };
    // Contrast helper (WCAG 2.1 relative luminance)
    const parseRgb = (s) => {
      const m = s.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)/);
      return m ? [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]] : null;
    };
    const lum = ([r, g, b]) => {
      const f = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
      return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
    };
    const effBg = (el) => {
      let cur = el;
      while (cur) {
        const bg = parseRgb(getComputedStyle(cur).backgroundColor);
        if (bg && bg[3] > 0.9) return bg;
        cur = cur.parentElement;
      }
      return parseRgb(getComputedStyle(document.body).backgroundColor) || [18, 24, 34, 1];
    };
    const contrast = (fg, bg) => {
      const l1 = lum(fg), l2 = lum(bg);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    };

    let minContrast = 99;
    let worstContrastEl = null;
    for (const el of document.querySelectorAll("body *")) {
      if (!shown(el) || el.closest(".sr")) continue;
      const hasDirectText = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim().length > 0);
      if (!hasDirectText) continue;
      const cs = getComputedStyle(el);
      if (parseFloat(cs.opacity) < 0.95) continue; // skip dimmed graph/backdrop nodes
      const fg = parseRgb(cs.color);
      const bg = effBg(el);
      if (fg && bg) {
        const cr = contrast(fg, bg);
        if (cr < minContrast) {
          minContrast = cr;
          worstContrastEl = { text: txt(el).slice(0, 40), ratio: +cr.toFixed(2), fg: cs.color, bg: `rgb(${bg[0]},${bg[1]},${bg[2]})` };
        }
      }
    }

    // No-slop N1 audit: gradients or box-shadows on panels/cards
    let gradients = 0, shadows = 0;
    for (const el of document.querySelectorAll(".pane, .card, .drawer, .g-group-node")) {
      if (!shown(el)) continue;
      const cs = getComputedStyle(el);
      if (cs.backgroundImage && cs.backgroundImage !== "none") gradients++;
      if (cs.boxShadow && cs.boxShadow !== "none") shadows++;
    }

    const cards = [...document.querySelectorAll("#cards .card")].filter(shown);
    const trowsAll = [...document.querySelectorAll("#open .trow")];
    const trowsShown = trowsAll.filter(shown);
    const prRowsAll = [...document.querySelectorAll("#prs .prow")];
    const prParents = prRowsAll.map((r) => txt(r.querySelector("[data-part=pp]")));
    const groups = [...document.querySelectorAll("#open .grp-hd")].filter(shown);
    const parentChipsAll = [...document.querySelectorAll("#open .trow [data-part=parent]")];
    const initRows = [...document.querySelectorAll("#init-rows tr, #init-foot tr")].filter(shown);
    const gSummary = [...document.querySelectorAll("#gscroll .gnode-summary")];
    const gAll = [...document.querySelectorAll("#gscroll .gnode, #gscroll .gnode-summary")];
    const brandBox = document.documentElement.dataset.layout === "workspace" && vw > 720
      ? rect(document.querySelector(".wnav .wlogo"))
      : rect(document.querySelector(".top .brand"));

    const offlineRow = document.querySelector('#init-rows tr[data-init-row="offline_mode"]');
    const offlineCells = offlineRow ? [...offlineRow.querySelectorAll("td")].map(txt) : [];
    const cardLabels = cards.map((c) => c.dataset.label);

    return {
      viewport: [vw, vh],
      layout: document.documentElement.dataset.layout,
      theme: document.documentElement.dataset.theme,
      view: document.getElementById("app").dataset.view,
      pageScroll: document.scrollingElement.scrollHeight > vh + 1,
      sideways: document.scrollingElement.scrollWidth > vw + 1,
      scrollHeight: document.scrollingElement.scrollHeight,
      telemetry: txt(document.getElementById("t-slots")),
      waitingText: txt(document.getElementById("t-wait")),
      bottleneckText: txt(document.getElementById("bn-text")),
      brandBox,
      cards: {
        total: cards.length,
        inView: cards.filter(fullyInView).length,
        labels: cardLabels,
      },
      initiatives: {
        rows: initRows.length,
        inView: initRows.filter(inView).length,
        slotLegend: txt(document.getElementById("slot-legend")),
        offlineMode: offlineRow ? {
          shown: shown(offlineRow),
          inView: fullyInView(offlineRow),
          nameText: offlineCells[0] || "",
          healthText: offlineCells[1] || "",
          progressText: offlineCells[2] || "",
          attentionText: offlineCells[4] || "",
          hasOpenCard: cards.some((c) => c.dataset.init === "offline_mode"),
        } : null,
      },
      tickets: {
        totalDom: trowsAll.length,
        orderAll: trowsAll.map((r) => r.dataset.ticket),
        initOrderAll: trowsAll.map((r) => r.dataset.init),
        shown: trowsShown.length,
        inView: trowsShown.filter(inView).length,
        groupsShown: groups.length,
        groupsInView: groups.filter(inView).length,
        parentChipsInDom: parentChipsAll.length,
        parentChipsShown: parentChipsAll.filter(shown).length,
      },
      prs: {
        totalDom: prRowsAll.length,
        orderAll: prRowsAll.map((r) => "PR #" + r.dataset.pr),
        initOrderAll: prRowsAll.map((r) => r.dataset.init),
        parentSubtitles: prParents,
        allRepoQualified: prParents.every((s) => /^(widgets|ledger|atlas|gizmo)#\d+/.test(s)),
      },
      graph: shown(document.getElementById("gscroll")) ? {
        summaryNodes: gSummary.length,
        summaryInView: gSummary.filter(inView).length,
        allNodes: gAll.length,
        allInView: gAll.filter(inView).length,
        paneTop: rect(document.getElementById("p-graph"))?.y ?? null,
      } : null,
      contrast: { min: +minContrast.toFixed(2), worst: worstContrastEl },
      n1: { gradients, shadows },
    };
  });

  const openUrl = async (query, w, h, theme) => {
    await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
    await page.setViewportSize({ width: w, height: h });
    await page.goto(`${base}?${query}`);
    await page.waitForSelector("#cards .card", { state: "attached" });
    await page.waitForTimeout(150);
    await page.mouse.move(0, 0);
  };

  // 1. Capture all 36 core stills (2 layouts x 3 views x 3 widths x 2 themes)
  const sizes = [["1440", 1440, 900], ["1280", 1280, 800], ["390", 390, 844]];
  for (const layout of ["dispatch", "workspace"]) {
    for (const view of ["dispatch", "issues", "queue"]) {
      for (const [sz, w, h] of sizes) {
        for (const theme of ["dark", "light"]) {
          const name = `${layout}-${view}-${sz}-${theme}`;
          await openUrl(`layout=${layout}&view=${view}&theme=${theme}`, w, h, theme);
          await page.screenshot({ path: `${out}/${name}.png` });
          report.stills[name] = await measure();
        }
      }
    }
  }

  // 2. Capture interactive probes and unified Z1 traces per layout
  for (const layout of ["dispatch", "workspace"]) {
    // Expand all groups on landing (demonstrates C3/C4 progressive disclosure)
    await openUrl(`layout=${layout}&view=dispatch&theme=light`, 1440, 900, "light");
    await page.click("#btn-expand-all");
    await page.waitForTimeout(150);
    await page.screenshot({ path: `${out}/probe-${layout}-expanded.png` });
    const expState = await measure();

    // Verify Expand all -> manual quiet-row fold updates label to "Expand all" -> re-expand -> Fold healthy restores defaults
    await page.click("#toggle-quiet-idle");
    await page.waitForTimeout(60);
    const labelAfterManualQuietFold = await page.evaluate(() => document.getElementById("btn-expand-all").textContent.trim());
    await page.click("#btn-expand-all");
    await page.waitForTimeout(60);
    const labelAfterReExpand = await page.evaluate(() => document.getElementById("btn-expand-all").textContent.trim());
    await page.click("#btn-expand-all");
    await page.waitForTimeout(80);
    const foldHealthyState = await page.evaluate(() => {
      const states = {};
      for (const b of document.querySelectorAll("#open [data-toggle-grp]")) {
        states[b.getAttribute("data-toggle-grp")] = b.getAttribute("aria-expanded") === "true";
      }
      states._buttonLabel = document.getElementById("btn-expand-all").textContent.trim();
      return states;
    });
    const foldHealthyOk = (
      labelAfterManualQuietFold === "Expand all"
      && labelAfterReExpand === "Fold healthy"
      && foldHealthyState._buttonLabel === "Expand all"
      && foldHealthyState.sync_engine_v2 === true
      && foldHealthyState.ledger_v2 === true
      && foldHealthyState.ad_hoc === true
      && foldHealthyState.billing === false
      && foldHealthyState.milestone_v23 === false
      && foldHealthyState.offline_mode === false
    );

    // Test group-by switching C3 (Initiative -> State -> Repo -> Initiative)
    const gbCounts = {};
    for (const gb of ["initiative", "state", "repo", "initiative"]) {
      await page.click(`#groupby-seg button[data-gb="${gb}"]`);
      await page.waitForTimeout(80);
      gbCounts[gb] = await page.evaluate(() => document.querySelectorAll("#open .trow").length);
    }

    // Unified Z1 scripted navigation trace (captures S-2 and S-3 stills):
    await openUrl(`layout=${layout}&view=dispatch&theme=light`, 1440, 900, "light");
    const viewBefore = await page.evaluate(() => document.getElementById("app").dataset.view);
    // Click 1: Inspect Sync engine v2
    await page.click('button[data-open-init="sync_engine_v2"]');
    await page.waitForSelector("#drawer:not([hidden])");
    await page.waitForTimeout(150);
    await page.screenshot({ path: `${out}/probe-${layout}-focus-sync.png` });
    const focusInfo = await page.evaluate(() => {
      const d = document.getElementById("drawer");
      const needBtn = document.getElementById("dr-need-jump");
      return {
        view: document.getElementById("app").dataset.view,
        title: d.querySelector("#dr-title")?.textContent || "",
        mentionsRun: /run-1/i.test(d.textContent),
        needsYouVisible: !!needBtn && needBtn.getBoundingClientRect().height > 0,
      };
    });
    // Click 2: Inspect widgets#103 from Sync engine v2 focus
    await page.click("#dr-open-103");
    await page.waitForTimeout(150);
    await page.screenshot({ path: `${out}/probe-${layout}-drawer-103.png` });
    const drawerInfo = await page.evaluate(() => {
      const d = document.getElementById("drawer");
      return {
        view: document.getElementById("app").dataset.view,
        title: d.querySelector("#dr-title")?.textContent || "",
        mentionsRun: /run-1|flow run/i.test(d.textContent),
        hasCrossRepoLedger58: /ledger#58/i.test(d.textContent),
        hasTransitive6: /6 transitive/i.test(d.textContent),
      };
    });
    await page.keyboard.press("Escape");
    await page.waitForTimeout(100);

    // Separate Z1 restoration probe with nonzero scroll offsets on both #open and #prs plus focus return
    await openUrl(`layout=${layout}&view=dispatch&theme=light`, 1440, 900, "light");
    await page.click("#btn-expand-all");
    await page.evaluate(() => {
      for (const b of document.querySelectorAll('#prs [data-toggle-prgrp][aria-expanded="false"]')) b.click();
    });
    await page.waitForTimeout(80);
    const beforeRestore = await page.evaluate(() => {
      const openEl = document.getElementById("open");
      const prsEl = document.getElementById("prs");
      openEl.scrollTop = 48;
      prsEl.scrollTop = 48;
      const trigger = document.querySelector('button[data-open-init="sync_engine_v2"]');
      trigger.focus();
      return {
        view: document.getElementById("app").dataset.view,
        openScrollTop: openEl.scrollTop,
        prsScrollTop: prsEl.scrollTop,
        triggerFocused: document.activeElement === trigger,
      };
    });
    await page.click('button[data-open-init="sync_engine_v2"]');
    await page.waitForSelector("#drawer:not([hidden])");
    await page.click("#dr-open-103");
    await page.waitForTimeout(80);
    await page.keyboard.press("Escape");
    await page.waitForTimeout(120);
    const afterBack = await page.evaluate(() => {
      const trigger = document.querySelector('button[data-open-init="sync_engine_v2"]');
      return {
        drawerHidden: document.getElementById("drawer").hidden,
        view: document.getElementById("app").dataset.view,
        openScrollTop: document.getElementById("open").scrollTop,
        prsScrollTop: document.getElementById("prs").scrollTop,
        focusRestored: !!trigger && document.activeElement === trigger,
      };
    });
    const selectionPreserved = (
      beforeRestore.openScrollTop > 0
      && beforeRestore.prsScrollTop > 0
      && beforeRestore.triggerFocused
      && afterBack.drawerHidden
      && afterBack.view === beforeRestore.view
      && afterBack.openScrollTop === beforeRestore.openScrollTop
      && afterBack.prsScrollTop === beforeRestore.prsScrollTop
      && afterBack.focusRestored
    );

    // Verify drawer Needs you jump works from landing, Queue & Graph, and phone Issues tab
    const verifyNeedsYouJump = async () => {
      await page.click("#dr-need-jump");
      await page.waitForTimeout(120);
      const after = await measure();
      const extra = await page.evaluate(() => {
        const firstCard = document.querySelector("#cards .card");
        return {
          drawerHidden: document.getElementById("drawer").hidden,
          view: document.getElementById("app").dataset.view,
          ptab: document.getElementById("app").dataset.ptab || "overview",
          focusedFirstCard: !!firstCard && document.activeElement === firstCard,
        };
      });
      return {
        ...extra,
        cardsInView: after.cards.inView,
        ok: extra.drawerHidden && extra.view === "dispatch" && extra.ptab === "overview" && extra.focusedFirstCard && after.cards.inView === 4,
      };
    };

    // Jump from landing drawer
    await page.click('button[data-open-init="sync_engine_v2"]');
    await page.waitForSelector("#drawer:not([hidden])");
    const jumpFromLanding = await verifyNeedsYouJump();

    // Graph expanded + Critical Path trace (1 view switch + 1 click, 0 scrolls)
    await openUrl(`layout=${layout}&view=queue&theme=light`, 1440, 900, "light");
    const graphArrival = await measure();
    await page.click('button[data-gnode-group="sync_engine_v2"]');
    await page.waitForSelector("#g-sync-exp");
    await page.waitForTimeout(150);
    await page.screenshot({ path: `${out}/probe-${layout}-graph-trace.png` });
    const graphTraceInfo = await page.evaluate(() => ({
      expandedVisible: !!document.getElementById("g-sync-exp"),
      hotNodes: [...document.querySelectorAll("#gscroll .gnode.hot")].map((n) => n.dataset.id),
      downstreamNodes: [...document.querySelectorAll("#gscroll .gnode.down")].map((n) => n.dataset.id),
    }));
    // Jump from drawer opened on Queue & Graph
    await page.click('#g-sync-exp .gnode[data-id="acme/widgets#103"]');
    await page.waitForSelector("#drawer:not([hidden])");
    const jumpFromQueue = await verifyNeedsYouJump();

    report.probes[`graph-${layout}`] = {
      arrivalSummaryInView: graphArrival.graph?.summaryInView || 0,
      steps: [
        { step: "open Queue & Graph", view_switches: 1, scrolls: 0, clicks: 0 },
        { step: "click Sync engine v2 group node (expands + critical path)", view_switches: 0, scrolls: 0, clicks: 1 },
      ],
      trace: graphTraceInfo,
    };

    // Phone 1-tap to Issues in progress (Z3c)
    await openUrl(`layout=${layout}&view=dispatch&theme=light`, 390, 844, "light");
    await page.click('#phone-bar button[data-ptab="issues"]');
    await page.waitForTimeout(150);
    await page.screenshot({ path: `${out}/probe-${layout}-phone-issues.png` });
    const phoneIssues = await measure();
    // Jump from drawer opened on phone Issues tab
    await page.click('#open .trow[data-ticket="widgets#103"]');
    await page.waitForSelector("#drawer:not([hidden])");
    const jumpFromPhoneIssues = await verifyNeedsYouJump();

    report.probes[`z1-${layout}`] = {
      recorded_z1_trace: true,
      reachable: true,
      view_switches: (focusInfo.view === viewBefore && drawerInfo.view === viewBefore) ? 0 : 1,
      scrolls: 0,
      clicks: 2,
      mentions_run: focusInfo.mentionsRun && drawerInfo.mentionsRun,
      selection_preserved: selectionPreserved,
      restore_probe: { before: beforeRestore, after: afterBack },
      needs_you_reachable_in_detail: focusInfo.needsYouVisible && jumpFromLanding.ok && jumpFromQueue.ok && jumpFromPhoneIssues.ok,
      needs_you_jumps: {
        from_landing: jumpFromLanding,
        from_queue: jumpFromQueue,
        from_phone_issues: jumpFromPhoneIssues,
      },
      capture_ids: ["S-1.png", "S-2.png", "S-3.png"],
      groupby_row_counts: gbCounts,
      expanded_groups_tickets_shown: expState.tickets.shown,
      expanded_parent_chips_shown: expState.tickets.parentChipsShown,
      fold_healthy_preserves_interrupt_groups: foldHealthyOk,
      fold_healthy_states: foldHealthyState,
    };

    report.probes[`phone-issues-${layout}`] = {
      taps: 1,
      ticketsInView: phoneIssues.tickets.inView,
      groupsInView: phoneIssues.tickets.groupsInView,
      sideways: phoneIssues.sideways,
    };
  }

  return JSON.stringify(report, null, 2);
}
