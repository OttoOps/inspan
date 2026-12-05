export type Inline =
  | { t: "text"; s: string }
  | { t: "code"; s: string }
  | { t: "b"; kids: Inline[] }
  | { t: "a"; href: string; kids: Inline[]; bare: boolean }
  | { t: "tok"; kind: string; id: string; cut: string };

const TOK = /^\[\[([a-z]+):([^[\]\n]+)\]\]/;
const TOK_CUT = /^\[\[([a-z]*)(?::([^[\]\n]*?))?\]?(\.\.\.|…)(?=[*_`~]*$)/;

export function tokAt(s: string, tail: boolean): { len: number; n: Extract<Inline, { t: "tok" }> } | null {
  if (!s.startsWith("[[")) return null;
  const m = TOK.exec(s);
  const id = m?.[2]?.trim();
  if (m && id) return { len: m[0].length, n: { t: "tok", kind: m[1] ?? "", id, cut: "" } };
  if (!tail) return null;
  const c = TOK_CUT.exec(s);
  return c ? { len: c[0].length, n: { t: "tok", kind: c[1] ?? "", id: (c[2] ?? "").trim(), cut: c[3] ?? "" } } : null;
}
export type Line = Inline[];
export type ListBlock = { t: "ul" | "ol"; start: number; items: Line[][]; depth: 0 | 1; cont: boolean };
export type Block =
  | { t: "p"; lines: Line[] }
  | { t: "h"; level: number; lines: Line[] }
  | { t: "table"; head: Line[]; align: string[]; rows: Line[][] }
  | ListBlock;

function urlAt(rest: string): string {
  const raw = /^[^\s<>]{1,4096}/.exec(rest)?.[0] ?? "";
  let open = 0;
  let close = 0;
  for (const ch of raw) {
    if (ch === "(") open += 1;
    else if (ch === ")") close += 1;
  }
  let end = raw.length;
  while (end > 0) {
    const ch = raw[end - 1] ?? "";
    if (!".,;:!?'\"*)]".includes(ch) || (ch === ")" && open >= close)) break;
    if (ch === ")") close -= 1;
    end -= 1;
  }
  return raw.slice(0, end);
}

const LINK_CUT = /^\[([^\]\n]{0,500})(\](?:\((?:[^()\n]|\([^()\n]{0,500}\)){0,2000}(?:\([^()\n]{0,500})?|\.\.\.))?$/;

export function mdInline(s: string, inLabel = false, tail = false): Line {
  const out: Line = [];
  let buf = "";
  const push = (n: Inline) => {
    if (buf) out.push({ t: "text", s: buf });
    buf = "";
    out.push(n);
  };
  let i = 0;
  while (i < s.length) {
    const rest = s.slice(i);
    let m: RegExpExecArray | null;
    if ((m = /^`([^`\n]{1,500})`/.exec(rest))) {
      const code = m[1] ?? "";
      const k = inLabel ? null : tokAt(code, tail && m[0].length === rest.length);
      push(k && k.len === code.length ? k.n : { t: "code", s: code });
      i += m[0].length;
      continue;
    }
    const k = inLabel ? null : tokAt(rest, tail);
    if (k) {
      push(k.n);
      i += k.len;
      continue;
    }
    if ((m = /^\*\*(?=\S)(.{0,1000}?\S)\*\*/.exec(rest))) {
      push({ t: "b", kids: mdInline(m[1] ?? "", inLabel) });
      i += m[0].length;
      continue;
    }
    if (!inLabel && (m = /^\[([^\]\n]{0,500})\]\(\s{0,8}<?((?:[^\s<>()]|\([^\s<>()]{0,500}\)){0,2000})>?\s{0,8}\)/.exec(rest))) {
      push({ t: "a", kids: mdInline(m[1] ?? "", true), href: m[2] ?? "", bare: false });
      i += m[0].length;
      continue;
    }
    if (tail && (m = LINK_CUT.exec(rest))) {
      for (const n of mdInline(m[1] ?? "", true)) {
        if (n.t === "text") buf += n.s;
        else push(n);
      }
      if (m[2]?.endsWith("...")) buf += "...";
      i = s.length;
      break;
    }
    if (!inLabel && /^https?:\/\//.test(rest) && !/[\w/]/.test(s.charAt(i - 1))) {
      const u = urlAt(rest);
      if (tail && rest.slice(u.length) === "...") {
        buf += "...";
        i = s.length;
        break;
      }
      push({ t: "a", href: u, kids: [], bare: true });
      i += u.length;
      continue;
    }
    buf += rest[0];
    i += 1;
  }
  if (buf) out.push({ t: "text", s: buf });
  return out;
}

export function mdPlain(inl: Line): string {
  return inl
    .map((n) => (n.t === "text" || n.t === "code" ? n.s : n.t === "tok" ? n.id + n.cut : n.t === "b" ? mdPlain(n.kids) : n.bare || !n.kids.length ? n.href : mdPlain(n.kids)))
    .join("");
}

export const MD_MAX_CHARS = 64_000;
export const MD_MAX_LINES = 2000;

export function mdTooBig(src: string): boolean {
  if (src.length > MD_MAX_CHARS) return true;
  let n = 0;
  for (let i = src.indexOf("\n"); i >= 0; i = src.indexOf("\n", i + 1)) if (++n >= MD_MAX_LINES) return true;
  return false;
}

export const TABLE_MAX_COLS = 24;
export const TABLE_MAX_ROWS = 200;
const isSep = (line: string) => {
  const t = line.trim();
  if (!t.includes("-") || t.length > 4000) return false;
  const inner = t.slice(t.startsWith("|") ? 1 : 0, t.endsWith("|") && t.length > 1 ? -1 : undefined);
  return inner.split("|").every((c) => /^:?-+:?$/.test(c.trim()));
};
const headOf = (line: string): { level: number; text: string } | null => {
  const m = /^ {0,3}(#{1,6})[ \t]/.exec(line);
  if (!m) return null;
  let t = line.slice(m[0].length).trim();
  let j = t.length;
  while (j > 0 && t[j - 1] === "#") j -= 1;
  if (j < t.length && (j === 0 || t[j - 1] === " " || t[j - 1] === "\t")) t = t.slice(0, j).trimEnd();
  return { level: (m[1] ?? "").length, text: t };
};
const cells = (line: string) =>
  line
    .trim()
    .replace(/^\|/, "")
    .replace(/(?<!\\)\|$/, "")
    .split(/(?<!\\)\|/)
    .map((x) => x.trim().replace(/\\\|/g, "|"));

const BREAKS_TABLE = /^\s*(?:[-*+]|\d{1,9}[.)])\s/;

export function mdBlocks(src: string, cut = false): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").trimEnd().split("\n");
  const last = cut ? lines.length - 1 : -1;
  const blocks: Block[] = [];
  let cur: Block | null = null;
  let top: { t: "ul" | "ol"; ind: number; start: number; n: number } | null = null;
  let skip = -1;
  lines.forEach((raw, n) => {
    const inline = (t: string) => mdInline(t, false, n === last);
    if (n === skip) return;
    const line = raw.trimEnd();
    let m: RegExpExecArray | null;
    if (!line.trim()) {
      cur = null;
      return;
    }
    if (cur?.t === "table" && line.includes("|") && cur.rows.length < TABLE_MAX_ROWS && !BREAKS_TABLE.test(line) && !headOf(line)) {
      const row = cells(line);
      const w = Math.max(cur.head.length, 1);
      if (row.length > w) row.splice(w - 1, row.length, row.slice(w - 1).join(" | "));
      cur.rows.push(row.map((c, k) => mdInline(c, false, n === last && k === row.length - 1)));
      return;
    }
    const next = lines[n + 1];
    if (line.includes("|") && next !== undefined && isSep(next) && cells(line).length <= TABLE_MAX_COLS) {
      const align = cells(next).map((x) => (/^:-+:$/.test(x) ? "center" : /-:$/.test(x) ? "right" : /^:-/.test(x) ? "left" : ""));
      blocks.push((cur = { t: "table", head: cells(line).map((c) => mdInline(c)), align, rows: [] }));
      top = null;
      skip = n + 1;
      return;
    }
    const hd = headOf(line);
    if (hd) {
      blocks.push({ t: "h", level: hd.level, lines: [inline(hd.text)] });
      cur = top = null;
      return;
    }
    const ind = (/^\s*/.exec(raw)?.[0] ?? "").replace(/\t/g, "    ").length;
    if ((m = /^\s*(\d{1,9})[.)]\s+(.*)$/.exec(line)) || (m = /^\s*([-*+])\s+(.*)$/.exec(line))) {
      const t = /\d/.test(m[1] ?? "") ? "ol" : "ul";
      const num = Number(m[1]);
      let list: ListBlock;
      if (top && ind >= top.ind + 2) {
        if (cur && cur.t === t && cur.depth) list = cur;
        else blocks.push((list = { t, start: t === "ol" ? num : 0, items: [], depth: 1, cont: false }));
      } else if (cur && cur.t === t && !cur.depth) list = cur;
      else {
        const cont = !!cur && (cur.t === "ul" || cur.t === "ol") && cur.depth === 1 && top?.t === t;
        blocks.push((list = { t, start: t === "ol" ? (cont && top ? top.start + top.n : num) : 0, items: [], depth: 0, cont }));
        if (!cont) top = { t, ind, start: list.start, n: 0 };
      }
      if (!list.depth && top) top.n += 1;
      list.items.push([inline(m[2] ?? "")]);
      cur = list;
    } else if (cur && (cur.t === "ul" || cur.t === "ol") && /^\s/.test(raw)) cur.items[cur.items.length - 1]?.push(inline(line.trim()));
    else if (cur?.t === "p") cur.lines.push(inline(line));
    else {
      blocks.push((cur = { t: "p", lines: [inline(line)] }));
      top = null;
    }
  });
  return blocks;
}

const MARK = "**ACTION NEEDED:**";
export const ACT_MAX = 2000;
const QUOTED = String.raw`"[^"]*"|“[^”]*”`;
const HERE_AT = /,? here:\s*`?https?:\/\//;
const unquoted = (t: string) => t.replace(new RegExp("`[^`]*`|" + QUOTED, "gu"), (q) => (q[0] === "`" ? q : " ".repeat(q.length)));
const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);

export function gateBody(text: string): string {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const i = lines.findIndex((l) => l.includes(MARK));
  if (i < 0) return lines.join("\n");
  const l = lines[i] ?? "";
  if (l.length > ACT_MAX) return lines.join("\n");
  const at = l.indexOf(MARK);
  const act = l.slice(at);
  const hi = unquoted(act).search(HERE_AT);
  const rest = hi < 0 ? "" : (/^,? here:\s*`?https?:\/\/[^\s`]+?`?(?:\s*\.)?(?:\s+(.*))?$/s.exec(act.slice(hi))?.[1] ?? "");
  const keep = [l.slice(0, at).trim(), rest.trim()].filter(Boolean).join(" ");
  if (keep) lines[i] = keep;
  else lines.splice(i, 1);
  return lines.join("\n").replace(/^\s*\n/, "");
}

const optKey = (t: string) =>
  t
    .trim()
    .replace(/:$/, "")
    .trim()
    .replace(/^["“'‘]|["”'’]$/g, "")
    .trim()
    .toLowerCase();
const OPT_SEP = /^\s*[:\-\u2013\u2014]\s*/;

function optItem(it: Line[], want: Map<string, number>): { i: number; lines: Line[] } | null {
  const l = it[0] ?? [];
  const f = l[0];
  if (!f) return null;
  let i: number | undefined;
  let first: Line;
  if (f.t === "b" || f.t === "code") {
    i = want.get(optKey(f.t === "b" ? mdPlain(f.kids) : f.s));
    const r = l[1];
    first = r && r.t === "text" ? [{ t: "text", s: r.s.replace(OPT_SEP, "") }, ...l.slice(2)] : l.slice(1);
  } else if (f.t === "text") {
    const m = /^\s*["“]([^"”]+)["”]/.exec(f.s);
    if (!m || !OPT_SEP.test(f.s.slice(m[0].length))) return null;
    i = want.get(optKey(m[1] ?? ""));
    first = [{ t: "text", s: f.s.slice(m[0].length).replace(OPT_SEP, "") }, ...l.slice(1)];
  } else return null;
  if (i === undefined) return null;
  const lines = [first, ...it.slice(1)].filter((x) => mdPlain(x).trim());
  return lines.length ? { i, lines } : null;
}

export interface GateParts {
  ask: Line[] | null;
  why: (Line[] | null)[];
  subs: Block[][];
  blocks: Block[];
}

export function gateParts(options: readonly string[], body: string): GateParts {
  const want = new Map(options.map((o, i) => [optKey(o), i]));
  const why: (Line[] | null)[] = options.map(() => null);
  const subs: Block[][] = options.map(() => []);
  let ask: Line[] | null = null;
  const blocks: Block[] = [];
  let owner = -1;
  const push = (b: Block) => {
    const prev = blocks[blocks.length - 1];
    blocks.push((b.t === "ul" || b.t === "ol") && b.cont && !(prev && prev.t === b.t) ? { ...b, cont: false } : b);
  };
  for (const b of mdBlocks(body)) {
    const list = b.t === "ul" || b.t === "ol" ? b : null;
    if (list?.depth && owner >= 0) {
      subs[owner]?.push({ ...list, depth: 0 });
      continue;
    }
    owner = -1;
    const l = b.t === "p" ? (b.lines[0] ?? []) : [];
    const f = l[0];
    if (!ask && b.t === "p" && f?.t === "b" && /^decide:?$/i.test(mdPlain(f.kids).trim())) {
      const r = l[1];
      ask = [r?.t === "text" ? [{ t: "text", s: r.s.replace(/^\s*:?\s*/, "") }, ...l.slice(2)] : l.slice(1), ...b.lines.slice(1)];
      continue;
    }
    if (list && !list.depth && want.size) {
      const items = list.items.filter((it, n) => {
        const hit = optItem(it, want);
        if (!hit || why[hit.i]) return true;
        why[hit.i] = hit.lines;
        if (n === list.items.length - 1) owner = hit.i;
        return false;
      });
      if (!items.length) continue;
      if (items.length < list.items.length) {
        push({ ...list, items });
        continue;
      }
    }
    push(b);
  }
  return { ask, why, subs, blocks };
}

export function actionText(body: string): string | null {
  for (const l of body.replace(/\r\n?/g, "\n").split("\n")) {
    const i = l.indexOf(MARK);
    if (i >= 0) return l.length > ACT_MAX ? null : l.slice(i + MARK.length).trim() || null;
  }
  return null;
}

export function askCovered(text: string, options: readonly string[]): boolean {
  if (text.length > ACT_MAX) return false;
  let s = text.replace(/\*\*ACTION NEEDED:\*\*\s*/g, "").replace(/\*\*|__|`/g, "").replace(/\s+/g, " ");
  const hi = unquoted(s).search(HERE_AT);
  if (hi >= 0) s = s.slice(0, hi);
  const first = s.search(new RegExp(QUOTED, "u"));
  if (first < 0 || !options.length) return false;
  return /^[\s,:;.]*(?:(?:please|either|just|reply|answer|say|with|one of)\b[\s,:;.]*)*$/i.test(s.slice(0, first));
}

export function optWhy(text: string, options: readonly string[]): (string | null)[] {
  if (text.length > ACT_MAX) return options.map(() => null);
  const i = text.indexOf(MARK);
  let s = (i < 0 ? text : text.slice(i)).replace(/\*\*ACTION NEEDED:\*\*\s*/g, "").replace(/\*\*|__|`/g, "").replace(/\s+/g, " ");
  const hi = unquoted(s).search(HERE_AT);
  if (hi >= 0) s = s.slice(0, hi);
  const esc = (t: string) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const why: (string | null)[] = options.map(() => null);
  if (options.some((o) => (s.match(new RegExp('["“]' + esc(o) + '["”]', "gu")) ?? []).length > 1)) return why;
  const at = options
    .map((o, k) => {
      const m = new RegExp('["“]' + esc(o) + '["”]', "u").exec(s);
      return m ? { k, start: m.index, end: m.index + m[0].length } : null;
    })
    .filter((x): x is { k: number; start: number; end: number } => x !== null)
    .sort((a, b) => a.start - b.start);
  at.forEach((x, n) => {
    const seg = s
      .slice(x.end, at[n + 1]?.start ?? s.length)
      .replace(/,?\s*(?:\b(?:or|and)\b)?\s*(?:\b(?:reply|answer|say)\b)?\s*$/i, "")
      .replace(/,? (?:or review it first|or reply with changes)$/i, "")
      .replace(/^\s*[,:;\-\u2013\u2014]?\s*/, "")
      .replace(/^(?:to|and|so)\s+/i, "")
      .trim();
    if (seg) why[x.k] = cap(seg);
  });
  return why;
}

export function linkName(href: string, fallback: string): string {
  const m = /^https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/compare\/([^?#\s]+)/.exec(href);
  if (!m) return fallback;
  let range = m[1] ?? "";
  try {
    range = decodeURIComponent(range);
  } catch {
    return fallback;
  }
  return "Diff " + range.replace(/\.\.\.?/, "…");
}

export function splitLabel(label: string | null | undefined): { ref: string | null; title: string } | null {
  const m = /^(\S+#\d+):\s+(.+)$/s.exec(label ?? "");
  return m ? { ref: m[1] ?? null, title: cap((m[2] ?? "").trim()) } : null;
}
