async (page) => {
  const base = "__BOARD_URL__";
  const out = "__CAPTURE_DIR__";
  const now = "__NOW__";
  const views = JSON.parse('__VIEWS__');
  const report = { base, now, views: {} };

  await page.route("**/*", (route) => {
    const req = route.request();
    if (!req.url().startsWith(base) && req.url() !== "about:blank") return route.abort();
    return req.method() === "GET" ? route.continue() : route.abort();
  });
  if (now) await page.clock.setFixedTime(new Date(now));

  const probe = () => page.evaluate(() => {
    const rgb = (s) => {
      const m = /rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?\)/.exec(s || "");
      return m ? { r: +m[1], g: +m[2], b: +m[3], a: m[4] === undefined ? 1 : +m[4] } : null;
    };
    const pover = (t, u) => ({ r: t.r + u.r * (1 - t.a), g: t.g + u.g * (1 - t.a), b: t.b + u.b * (1 - t.a), a: t.a + u.a * (1 - t.a) });
    const pm = (c) => ({ r: c.r * c.a, g: c.g * c.a, b: c.b * c.a, a: c.a });
    const fade = (c, o) => ({ r: c.r * o, g: c.g * o, b: c.b * o, a: c.a * o });
    const paint = (el, top) => {
      const chain = [];
      for (let n = el; n && n.nodeType === 1; n = n.parentElement) chain.unshift(n);
      const group = (i) => {
        let acc = { r: 0, g: 0, b: 0, a: 0 };
        for (let j = i; j < chain.length; j++) {
          if (j > i && +getComputedStyle(chain[j]).opacity < 1) return fade(pover(group(j), acc), +getComputedStyle(chain[i]).opacity);
          const c = rgb(getComputedStyle(chain[j]).backgroundColor);
          if (c && c.a > 0) acc = pover(pm(c), acc);
        }
        if (top) acc = pover(pm(top), acc);
        return fade(acc, +getComputedStyle(chain[i]).opacity);
      };
      const o = pover(group(0), { r: 255, g: 255, b: 255, a: 1 });
      return [Math.round(o.r), Math.round(o.g), Math.round(o.b)];
    };
    const rectOf = (el) => {
      if (getComputedStyle(el).display !== "contents") return el.getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(el);
      return range.getBoundingClientRect();
    };
    const clip = (el) => {
      const r = rectOf(el);
      let x0 = Math.max(r.left, 0), y0 = Math.max(r.top, 0);
      let x1 = Math.min(r.right, innerWidth), y1 = Math.min(r.bottom, innerHeight);
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const cs = getComputedStyle(a);
        if (cs.display === "contents" || (cs.overflowX === "visible" && cs.overflowY === "visible")) continue;
        const c = a.getBoundingClientRect();
        x0 = Math.max(x0, c.left); y0 = Math.max(y0, c.top);
        x1 = Math.min(x1, c.right); y1 = Math.min(y1, c.bottom);
      }
      return x1 > x0 && y1 > y0 ? [Math.round(x0), Math.round(y0), Math.round(x1), Math.round(y1)] : null;
    };
    const shown = (el) => {
      if (!el || el.closest("[hidden], .sr")) return null;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden" || +cs.opacity === 0) return null;
      return clip(el);
    };
    const desc = (el) => el.tagName.toLowerCase() + (el.id ? "#" + el.id : "") +
      (el.className && typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\s+/).join(".") : "");
    const flat = (s) => (s || "").replace(/\s+/g, " ").trim();

    const regions = [];
    const addRegion = (el, kind) => {
      const box = shown(el);
      if (!box) return;
      const hid = el.getAttribute("aria-labelledby");
      const head = hid && document.getElementById(hid);
      regions.push({ id: el.id || desc(el), kind, label: flat(head ? head.innerText : el.getAttribute("aria-label")), box, el });
    };
    document.querySelectorAll("header.top, nav.wnav, #tele").forEach((el) => addRegion(el, "chrome"));
    document.querySelectorAll("section.pane").forEach((el) => addRegion(el, "pane"));
    const regionOf = (el) => {
      const hit = regions.filter((g) => g.el.contains(el));
      return hit.length ? hit[hit.length - 1].id : null;
    };

    const cardEls = [...document.querySelectorAll("#p-dec .card, .pane.needs .card")]
      .filter((c, i, a) => a.indexOf(c) === i && !c.classList.contains("gone") && shown(c));
    const actionOf = (card) => [...card.querySelectorAll(".opts button, .opts .btn, [data-part=replybtn]")].find((b) => shown(b)) || null;
    const lineCount = (el) => {
      if (!el || !shown(el)) return null;
      const frags = [];
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      let n;
      while ((n = walk.nextNode())) {
        if (!n.textContent.trim() || !shown(n.parentElement)) continue;
        const range = document.createRange();
        range.selectNodeContents(n);
        for (const r of range.getClientRects()) if (r.width >= 1 && r.height >= 1) frags.push([r.top, r.bottom]);
      }
      frags.sort((a, b) => a[0] - b[0]);
      const lines = [];
      for (const [t, b] of frags) {
        const hit = lines.find(([lt, lb]) => Math.min(b, lb) - Math.max(t, lt) >= 0.5 * Math.min(b - t, lb - lt));
        if (!hit) lines.push([t, b]);
      }
      return lines.length;
    };
    const textBefore = (card, stop) => {
      if (!stop) return null;
      const walk = document.createTreeWalker(card, NodeFilter.SHOW_TEXT);
      let n, text = "";
      while ((n = walk.nextNode())) {
        if (stop.compareDocumentPosition(n) & Node.DOCUMENT_POSITION_FOLLOWING || stop.contains(n)) break;
        if (n.parentElement && shown(n.parentElement)) text += " " + n.textContent;
      }
      return flat(text);
    };
    const cards = cardEls.map((card, i) => {
      const act = actionOf(card);
      const before = textBefore(card, act);
      return {
        index: i + 1,
        box: shown(card),
        region: regionOf(card),
        text: flat(card.innerText),
        prompt_lines: lineCount(card.querySelector(".q [data-part=ask]") || card.querySelector(".q")),
        action: act ? flat(act.textContent) : null,
        chars_before_action: before === null ? null : before.length,
      };
    });
    const cardOf = (el) => {
      const c = el.closest(".card");
      const i = cardEls.indexOf(c);
      return i >= 0 ? i + 1 : null;
    };

    const painted = (el) => {
      for (let n = el; n && n.nodeType === 1; n = n.parentElement) {
        const cs = getComputedStyle(n);
        if (cs.backgroundImage !== "none" || cs.filter !== "none" || cs.mixBlendMode !== "normal" ||
            (cs.backdropFilter && cs.backdropFilter !== "none")) return true;
      }
      return false;
    };
    const fgEffect = (el) => {
      let opacity = 1, unresolved = false, layered = false;
      for (let n = el; n && n.nodeType === 1; n = n.parentElement) {
        const cs = getComputedStyle(n);
        if (cs.filter !== "none" || cs.mixBlendMode !== "normal") unresolved = true;
        const c = rgb(cs.backgroundColor);
        if ((c && c.a > 0) || cs.backgroundImage !== "none") layered = true;
        if (+cs.opacity < 1) {
          opacity *= +cs.opacity;
          if (layered) unresolved = true;
        }
      }
      return { opacity, unresolved };
    };
    const ctx = document.createElement("canvas").getContext("2d");
    const xHeight = (cs) => {
      ctx.font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
      const m = ctx.measureText("x");
      return Math.round(m.actualBoundingBoxAscent * 100) / 100;
    };
    const text = [];
    for (const el of document.querySelectorAll("body *")) {
      const nodes = [...el.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim());
      if (!nodes.length) continue;
      const box = shown(el);
      if (!box) continue;
      const cs = getComputedStyle(el);
      let area = 0;
      for (const n of nodes) {
        const range = document.createRange();
        range.selectNodeContents(n);
        for (const r of range.getClientRects()) {
          const w = Math.min(r.right, box[2]) - Math.max(r.left, box[0]);
          const h = Math.min(r.bottom, box[3]) - Math.max(r.top, box[1]);
          if (w > 0 && h > 0) area += w * h;
        }
      }
      if (area <= 0) continue;
      const fg = rgb(cs.color);
      text.push({
        el: desc(el),
        text: flat(nodes.map((n) => n.textContent).join(" ")).slice(0, 60),
        chars: flat(nodes.map((n) => n.textContent).join(" ")).length,
        region: regionOf(el),
        card: cardOf(el),
        box,
        area: Math.round(area),
        size_px: parseFloat(cs.fontSize),
        weight: +cs.fontWeight || 400,
        inactive: !!el.closest("button:disabled, input:disabled, select:disabled, textarea:disabled, fieldset:disabled, [aria-disabled=true]"),
        x_height_px: xHeight(cs),
        fg: paint(el, fg),
        fg_raw: fg ? [fg.r, fg.g, fg.b, fg.a] : null,
        bg: paint(el, null),
        bg_unresolved: painted(el),
        fg_opacity: fgEffect(el).opacity,
        fg_effects_unresolved: fgEffect(el).unresolved,
      });
    }

    const controls = [];
    const STATE_ATTRS = ["aria-selected", "aria-pressed", "aria-checked", "aria-current", "aria-expanded"];
    const ctlSel = "button, input, select, textarea, [role=button], [role=tab], [role=checkbox], [role=switch], a.btn";
    const cuesOf = (el) => {
      const cs = getComputedStyle(el);
      const outside = el.parentElement ? paint(el.parentElement, null) : [255, 255, 255];
      const cues = [];
      for (const side of ["Top", "Right", "Bottom", "Left"]) {
        if (parseFloat(cs[`border${side}Width`]) < 1 || cs[`border${side}Style`] === "none") continue;
        const bc = rgb(cs[`border${side}Color`]);
        if (!bc || bc.a === 0) continue;
        cues.push({ cue: `border-${side.toLowerCase()}`, color: paint(el.parentElement || el, bc), against: outside });
      }
      const fill = rgb(cs.backgroundColor);
      if (fill && fill.a > 0) cues.push({ cue: "fill", color: paint(el, null), against: outside });
      const shadow = rgb(cs.boxShadow);
      if (cs.boxShadow !== "none" && shadow && shadow.a > 0) cues.push({ cue: "box-shadow", color: paint(el, shadow), against: paint(el, null) });
      for (const pseudo of ["::before", "::after"]) {
        const ps = getComputedStyle(el, pseudo);
        if (!ps.content || ps.content === "none" || ps.display === "none") continue;
        const pf = rgb(ps.backgroundColor);
        if (pf && pf.a > 0) cues.push({ cue: `${pseudo}-fill`, color: paint(el, pf), against: paint(el, null) });
        const pb = rgb(ps.borderBottomColor);
        if (pb && pb.a > 0 && parseFloat(ps.borderBottomWidth) >= 1) cues.push({ cue: `${pseudo}-border`, color: paint(el, pb), against: paint(el, null) });
      }
      const tc = rgb(cs.color);
      if (tc) cues.push({ cue: "text", color: paint(el, tc), against: paint(el, null) });
      return cues;
    };
    const sameColor = (a, b) => a && b && a.every((v, i) => Math.abs(v - b[i]) <= 2);
    const flipped = (el, attr) => {
      const style = el.getAttribute("style");
      el.style.setProperty("transition", "none", "important");
      let off;
      if (attr === "checked") {
        el.checked = false;
        off = cuesOf(el);
        el.checked = true;
      } else {
        const was = el.getAttribute(attr);
        el.setAttribute(attr, "false");
        off = cuesOf(el);
        el.setAttribute(attr, was);
      }
      getComputedStyle(el).backgroundColor;
      if (style === null) el.removeAttribute("style");
      else el.setAttribute("style", style);
      return off;
    };
    for (const el of document.querySelectorAll(ctlSel)) {
      if (el.disabled || el.getAttribute("aria-disabled") === "true" || el.type === "hidden") continue;
      const box = shown(el);
      if (!box) continue;
      const cs = getComputedStyle(el);
      const cues = cuesOf(el);
      const stateAttr = STATE_ATTRS.find((a) => el.hasAttribute(a) && el.getAttribute(a) !== "false") || (el.checked ? "checked" : null);
      const entry = {
        _el: el,
        el: desc(el),
        label: flat(el.textContent || el.getAttribute("aria-label") || el.value || "").slice(0, 40),
        region: regionOf(el),
        card: cardOf(el),
        box,
        author_styled: cs.appearance === "none" || el.classList.length > 0 || el.hasAttribute("style"),
        state: stateAttr ? (stateAttr === "checked" ? "checked" : `${stateAttr}=${el.getAttribute(stateAttr)}`) : null,
        cues,
      };
      if (stateAttr) {
        const off = flipped(el, stateAttr);
        entry.state_cues = cues.filter((q) => !sameColor(q.color, (off.find((p) => p.cue === q.cue) || {}).color)).map((q) => q.cue);
      }
      controls.push(entry);
    }
    for (const c of controls) delete c._el;

    return {
      viewport: [innerWidth, innerHeight],
      layout: document.documentElement.dataset.layout || null,
      theme: document.documentElement.dataset.theme || null,
      regions: regions.map(({ el, ...r }) => r),
      cards,
      text,
      controls,
    };
  });

  for (const v of views) {
    await page.emulateMedia({ colorScheme: v.theme, reducedMotion: "reduce" });
    await page.setViewportSize({ width: v.w, height: v.h });
    await page.goto(base + (v.hash || ""));
    await page.evaluate(([layout, theme]) => {
      localStorage.clear();
      localStorage.setItem("t3board.layout", layout);
      localStorage.setItem("t3board.theme", theme);
    }, [v.layout, v.theme]);
    await page.goto("about:blank");
    await page.goto(base + (v.hash || ""));
    await page.waitForSelector(v.ready || ".card", { state: "attached", timeout: 20000 });
    await page.waitForTimeout(v.settle_ms || 1000);
    await page.mouse.move(0, 0);
    await page.screenshot({ path: `${out}/${v.name}.png` });
    report.views[v.name] = { ...v, still: `${v.name}.png`, bg_still: `${v.name}-bg.png`, ...(await probe()) };
    const hide = await page.addStyleTag({ content: "*, *::before, *::after, ::placeholder { -webkit-text-fill-color: transparent !important; text-shadow: none !important; caret-color: transparent !important; }" });
    await page.waitForTimeout(100);
    await page.screenshot({ path: `${out}/${v.name}-bg.png` });
    await hide.evaluate((n) => n.remove());
  }
  return JSON.stringify(report);
}
