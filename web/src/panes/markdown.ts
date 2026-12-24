export type Inline =
  | { t: "text"; s: string }
  | { t: "code"; s: string }
  | { t: "b"; kids: Inline[] }
  | { t: "i"; kids: Inline[] }
  | { t: "a"; href: string; kids: Inline[]; bare: boolean }
  | { t: "tok"; kind: string; id: string; cut: string; broken?: string };

const TOK_LABEL = String.raw`(?<=\[\[(?:ticket|worker):)[^[\]\n]{0,500}(?:\[[^[\]\n]{0,500}\][^[\]\n]{0,500})`;
const TOK_SRC = String.raw`\[\[([a-z]+):([^[\]\n]+|${TOK_LABEL}{1,8})\]\]`;
const TOK_CUT_SRC = String.raw`\[\[([a-z]*)(?::([^[\]\n]*?|${TOK_LABEL}{0,8}(?:\[[^[\]\n]{0,500})?))?\]?(\.\.\.|…)(?=[*_\x60~]*$)`;
const TOK = new RegExp(`^${TOK_SRC}`);
const TOK_CUT = new RegExp(`^${TOK_CUT_SRC}`);
export const REF_TOK = new RegExp(TOK_SRC, "g");
export const REF_TOK_CUT = new RegExp(TOK_CUT_SRC);

function tokId(kind = "", raw = "", cut = "", lost?: string[]): string {
  const id = raw.trim();
  if (kind !== "ticket" && kind !== "worker") return id;
  const text = unmarkAction(id + cut);
  const line = mdInline(text, false, cutShort(text), lost);
  lost?.push(...hrefs(line, false));
  const said = mdPlain(oneLine(line));
  return (cut && said.endsWith(cut) ? said.slice(0, -cut.length) : said).trim() || id;
}

export function tokAt(s: string, tail: boolean, lost?: string[]): { len: number; n: Extract<Inline, { t: "tok" }> } | null {
  if (!s.startsWith("[[")) return null;
  const m = TOK.exec(s);
  const id = tokId(m?.[1], m?.[2], "", lost);
  if (m && id) return { len: m[0].length, n: { t: "tok", kind: m[1] ?? "", id, cut: "" } };
  if (!tail) return null;
  const c = TOK_CUT.exec(s);
  const cut = c?.[3] ?? "";
  return c ? { len: c[0].length, n: { t: "tok", kind: c[1] ?? "", id: tokId(c[1], c[2], cut, lost), cut } } : null;
}
export type Line = Inline[];
export type ListBlock = { t: "ul" | "ol"; start: number; items: Line[][]; depth: 0 | 1; cont: boolean };
export type Block =
  | { t: "p"; lines: Line[] }
  | { t: "h"; level: number; lines: Line[] }
  | { t: "table"; head: Line[]; align: string[]; rows: Line[][] }
  | { t: "code"; lang: string; lines: string[] }
  | { t: "quote"; blocks: Block[] }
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

export function safeUrl(u: string | null | undefined): string | null {
  return typeof u === "string" && /^https?:\/\//.test(u) ? u : null;
}

const CUT_END = /(\.\.\.|…)[*_`~]*$/;
const CUT_LINE = /(?:\.\.\.|…)[*_`~]*$/;
const CUT_DOTS = /(?:\.\.\.|…)(?=[*_`~]*$)/;
const CUT_URL = /…|\.\.\.$/;
const CUT_MARKS = /(?:[*_`]|!?\[){1,20}(?=(?:\.\.\.|…)[*_`~]*$)/;
const CUT_DEST = /^\((?:[^()\n]|\([^()\n]{0,500}\)){0,2000}(?:\([^()\n]{0,500})?$/;
const CUT_STRAY = /^\([^\s()]{0,2000}(\.\.\.|…)$/;
const LINK_CUT = /^\[([^\]\n]{0,500})(\](?:\((?:[^()\n]|\([^()\n]{0,500}\)){0,2000}(?:\([^()\n]{0,500})?|\.\.\.|…))?$/;
const TOK_OPEN = new RegExp(String.raw`^\[\[(card|commit|issue|pr|ticket|worker):(?:([^[\]\n]{1,500}|${TOK_LABEL}{1,8})\](?!\])|([^\s[\]*\x60]{1,500}))`);
const DEST = /^\(\s{0,8}(?:<([^<>\n]{0,2000})>|((?:[^\s<>()]|\([^\s<>()]{0,500}\)){0,2000}))(?:\s{1,8}(?:"[^"\n]{0,500}"|'[^'\n]{0,500}'|\([^()\n]{0,500}\)))?\s{0,8}\)/;
const DEST_URL = /^\(\s{0,8}<?[a-z][a-z0-9+.-]{0,30}:[^\s)]/i;
const LABEL_MAX = 500;
const LABEL_DEPTH = 16;
const DEST_MAX = 2000;

function labelEnd(s: string, from: number): number {
  let depth = 0;
  for (let i = from; i < s.length && i - from <= LABEL_MAX + 1; i += 1) {
    const ch = s[i];
    if (ch === "\n" && s[i + 1] === "\n") return -1;
    if (ch === "`") {
      const shut = s.indexOf("`", i + 1);
      if (shut > 0 && shut - from <= LABEL_MAX) i = shut;
    } else if (ch === "[") {
      if ((depth += 1) > LABEL_DEPTH) return -1;
    } else if (ch === "]" && --depth === 0) return i;
  }
  return -1;
}

function openAt(s: string): number {
  let shut = 0;
  for (let i = s.length - 1; i >= Math.max(0, s.length - DEST_MAX); i -= 1) {
    if (s[i] === "]") shut += 1;
    else if (s[i] === "[" && --shut < 0) return i;
  }
  return -1;
}

interface Dest {
  href: string | null;
  url: string;
  end: number;
  drop: number;
}

const destUrl = (raw: string) => raw.trim().replace(CUT_END, "$1").replace(/^<([^>]*)>?(\.\.\.|…)?$/, "$1$2");

function destAt(s: string, from: number): Dest | null {
  const rest = s.slice(from, from + 2 * DEST_MAX);
  const m = DEST.exec(rest);
  if (m) {
    const href = (m[1] ?? m[2] ?? "").trim().replace(/\s/g, "%20");
    return { href: CUT_URL.test(href) ? null : href, url: href, end: from + m[0].length, drop: -1 };
  }
  if (!DEST_URL.test(rest)) return null;
  let depth = 0;
  let end = -1;
  for (let i = 0; i < rest.length && i <= DEST_MAX; i += 1) {
    const ch = rest[i] ?? "";
    if (ch === "\n") break;
    if (ch === "(") depth += 1;
    else if (ch === ")" && --depth === 0) return end < 0 ? { href: null, url: destUrl(rest.slice(1, i)), end: from + i + 1, drop: -1 } : { href: null, url: destUrl(rest.slice(1, end)), end: from + end, drop: from + i };
    else if (end < 0 && depth === 1 && /\s/.test(ch) && /[^\s(<]/.test(rest.slice(0, i))) end = i;
  }
  if (end < 0) end = /^\(\s*\S*/.exec(rest)?.[0].length ?? 0;
  const cut = from + end === s.length ? (CUT_LINE.exec(rest.slice(0, end))?.[0].length ?? 0) : 0;
  return { href: null, url: destUrl(rest.slice(1, end)), end: from + end - cut, drop: -1 };
}

const EM_STAR = String.raw`(?<![\w*/\\])\*(?=[^\s*.,;:!?)\]/\\])((?:[^*\n\x60]|\x60[^\x60\n]{0,200}\x60|\*\*[^*\n]{1,200}\*\*){1,300}?)(?<=[^\s(\[])\*(?![\w*]|[./-]\w)`;
const EM_BAR = String.raw`(?<![\w*/\\.-])_(?=[^\s_.,;:!?)\]/\\])((?:[^_\n\x60]|\x60[^\x60\n]{0,200}\x60|(?<=[\p{L}\p{N}])_+(?=[\p{L}\p{N}])|__[^_\n]{1,200}__){1,300}?)(?<=[^\s(\[])_(?![\w(]|[./-]\w)`;
const EM = new RegExp(`${EM_STAR}|${EM_BAR}`, "uy");
const STRONG = /(?:(?<!\/)|(?=\*\*\w))\*\*(?=\S)(?!\/\*)(.{0,1000}?\S)\*\*(?!\*)/y;
const BAR = String.raw`(?<![\w/\\.-])__(?=[^\s_])(.{0,1000}?[^\s_])__(?![\w(]|[./-]\w)`;
const STRONG_BAR = new RegExp(BAR, "y");
const CODE = /(`{1,3})(?!`)([^\n]{0,500}?[^`\n])\1(?!`)/y;
const HREF_AT = /<(https?:\/\/[^\s<>]{1,4096})>/y;
const SPECIAL = /[`[\]*_<!h]/g;

const NOT_EM = String.raw`\x60[^\x60\n]*\x60|\[\[[^[\]\n]*(?:\[[^[\]\n]*\][^[\]\n]*)*\]\]|https?:\/\/\S+`;

function maskDests(s: string): string {
  let out = "";
  let from = 0;
  const next = /`+|\]\(|<h|\[(?=\[)/g;
  const hide = (start: number, url: string) => {
    out += s.slice(from, start) + "x".repeat(url.length);
    next.lastIndex = from = start + url.length;
  };
  for (let m = next.exec(s); m; m = next.exec(s)) {
    if (m[0] === "](") {
      const dest = destAt(s, m.index + 1);
      if (dest) hide(m.index + 2, s.slice(m.index + 2, dest.end).replace(CUT_END, "").replace(/\)$/, ""));
    } else if (m[0] === "<h") {
      HREF_AT.lastIndex = m.index;
      const url = HREF_AT.exec(s)?.[1];
      if (url) hide(m.index + 1, url);
    } else if (m[0] === "[") {
      const rest = s.slice(m.index);
      const whole = TOK.exec(rest);
      const cut = whole ? null : TOK_CUT.exec(rest);
      const tok = whole ?? cut ?? TOK_OPEN.exec(rest);
      if (tok?.[2]) hide(m.index + 2, tok[0].slice(2, -(cut?.[3]?.length ?? 1)));
    } else {
      CODE.lastIndex = m.index;
      const code = CODE.exec(s);
      if (code) hide(m.index + m[0].length, code[2] ?? "");
      next.lastIndex = m.index + (code?.[0] ?? m[0]).length;
    }
  }
  return out + s.slice(from);
}

function remark(s: string, forms: string, len: number, mark: string): string {
  let out = "";
  let from = 0;
  for (const m of maskDests(s).matchAll(new RegExp(`${NOT_EM}|${forms}`, "gu"))) {
    if ((m[1] ?? m[2]) === undefined) continue;
    const end = m.index + m[0].length;
    out += s.slice(from, m.index) + mark + s.slice(m.index + len, end - len) + mark;
    from = end;
  }
  return out + s.slice(from);
}

const unbar = (text: string): string => remark(text, BAR, 2, "**");

export const unslant = (text: string): string => remark(unbar(text), `${EM_STAR}|${EM_BAR}`, 1, "");

function unstray(t: string, cut: boolean, after: boolean, before: boolean): string {
  const lead = after ? t.replace(cut ? /^[*_]{1,3}(?![\w*])/ : /^(?:\*{2,3}|_{2,3})(?![\w*])/, "") : t;
  const s = (before ? lead.replace(/(^|[\s("'“‘[])[*_]{1,3}$/, "$1") : lead)
    .replace(/(?<!`)`{1,2}(?!`)/g, "")
    .replace(/(?<!\*)\*{2,3}(?!\*)/g, (m, at: number, all: string) => {
      const before = all[at - 1] ?? "";
      const after = all[at + m.length] ?? "";
      if (/\w/.test(before) && /\w/.test(after)) return m;
      const opens = /[\p{L}\p{N}"'“‘([`<#@]/u.test(after);
      const closes = /[^\s/]/.test(before) && !/[\w/]/.test(after);
      return opens || closes ? "" : m;
    });
  if (!cut) return s;
  const open = CUT_LINE.test(s) ? s.replace(CUT_MARKS, "") : s;
  return open.replace(/(^|[\s("'“‘[])(?:\*|__?)(?=[\p{L}\p{N}"“'(])(?=[^*_]*$)/u, "$1");
}

function isPower(s: string, i: number, t: string): boolean {
  return /\w/.test(s[i - 1] ?? "") && (/\s\*\*/.test(t) || (/\w/.test(s[i + t.length + 4] ?? "") && /^\d|\s/.test(t)));
}

export function mdInline(s: string, inLabel = false, tail = false, lost?: string[]): Line {
  const out: Line = [];
  let buf = "";
  const flush = (before = false) => {
    const t = unstray(buf, tail, out.length > 0, before);
    if (t) out.push({ t: "text", s: t });
    buf = "";
  };
  const push = (n: Inline) => {
    flush(true);
    out.push(n);
  };
  const splice = (line: Line) => {
    for (const n of line) {
      if (n.t === "text") buf += n.s;
      else push(n);
    }
  };
  const at = (re: RegExp, i: number) => {
    re.lastIndex = i;
    return re.exec(s);
  };
  let masked: string | null = null;
  const within = (re: RegExp, i: number, mark: number) => {
    masked ??= maskDests(s);
    re.lastIndex = i;
    const m = re.exec(masked);
    return m && s.slice(i + mark, i + m[0].length - mark);
  };
  const drops = new Set<number>();
  let i = 0;
  while (i < s.length) {
    SPECIAL.lastIndex = i;
    const next = drops.size ? i : (SPECIAL.exec(s)?.index ?? s.length);
    if (next > i) {
      buf += s.slice(i, next);
      i = next;
      continue;
    }
    if (drops.delete(i)) {
      i += 1;
      continue;
    }
    const ch = s[i] ?? "";
    const ends = (len: number) => tail && /^(?:(?:\.\.\.|…)[*_`~]*)?$/.test(s.slice(i + len, i + len + 40));
    let m: RegExpExecArray | null;
    if (ch === "`") {
      if ((m = at(CODE, i))) {
        const code = (m[2] ?? "").replace(/^ (.*\S.*) $/, "$1");
        const inside: string[] = [];
        const k = tokAt(code, ends(m[0].length), lost && inside);
        if (k?.len !== code.length) push({ t: "code", s: code });
        else {
          lost?.push(...inside);
          if (inLabel) buf += k.n.id + k.n.cut;
          else push(k.n);
        }
        i += m[0].length;
      } else
        while (s[i] === "`") {
          buf += "`";
          i += 1;
        }
      continue;
    }
    if (ch === "[" || (ch === "!" && s[i + 1] === "[")) {
      const from = ch === "[" ? i : i + 1;
      const rest = s.slice(from);
      const k = ch === "[" ? tokAt(rest, tail, lost) : null;
      if (k) {
        if (inLabel) buf += k.n.id + k.n.cut;
        else push(k.n);
        i += k.len;
        continue;
      }
      const shut = labelEnd(s, from);
      const dest = shut > 0 && s[shut + 1] === "(" ? destAt(s, shut + 1) : null;
      if (dest) {
        const kids = mdInline(s.slice(from + 1, shut), true, false, lost);
        if (inLabel || dest.href === null) {
          lost?.push(dest.url);
          splice(kids);
        } else push({ t: "a", kids, href: dest.href, bare: false });
        if (dest.drop >= 0) drops.add(dest.drop);
        i = dest.end;
        continue;
      }
      if (tail && shut > 0 && CUT_DEST.test(s.slice(shut + 1, shut + 2 * DEST_MAX))) {
        splice(mdInline(s.slice(from + 1, shut), true, false, lost));
        lost?.push(destUrl(s.slice(shut + 2)));
        buf += CUT_DOTS.exec(s)?.[0] ?? "";
        break;
      }
      if (tail && (m = LINK_CUT.exec(rest))) {
        splice(mdInline(m[1] ?? "", true, !m[2], lost));
        if (m[2]?.startsWith("](")) lost?.push(destUrl(m[2].slice(2)));
        buf += CUT_DOTS.exec(m[2] ?? "")?.[0] ?? "";
        break;
      }
      if ((m = TOK_OPEN.exec(rest))) {
        const id = tokId(m[1], m[2] ?? m[3], "", lost);
        if (inLabel) buf += id;
        else push({ t: "tok", kind: "", id, cut: "", broken: m[0] });
        i = from + m[0].length;
        continue;
      }
    }
    if (ch === "]" && s[i + 1] === "(") {
      if (tail && (m = CUT_STRAY.exec(s.slice(i + 1, i + 2 * DEST_MAX)))) {
        lost?.push(destUrl(m[0].slice(1)));
        buf += m[1] ?? "";
        break;
      }
      const rest = s.slice(i + 1, i + 40);
      const dest = DEST_URL.test(rest) ? destAt(s, i + 1) : null;
      if (dest) {
        const open = openAt(buf);
        if (open >= 0) buf = buf.slice(0, open) + buf.slice(open + 1);
        lost?.push(dest.url);
        if (dest.drop >= 0) drops.add(dest.drop);
        i = dest.end;
        continue;
      }
    }
    if (ch === "*" || ch === "_") {
      const bold = within(ch === "*" ? STRONG : STRONG_BAR, i, 2);
      if (bold !== null && !(ch === "*" && isPower(s, i, bold))) {
        push({ t: "b", kids: mdInline(bold, inLabel, ends(bold.length + 4), lost) });
        i += bold.length + 4;
        continue;
      }
      const slant = within(EM, i, 1);
      if (slant !== null) {
        push({ t: "i", kids: mdInline(slant, inLabel, ends(slant.length + 2), lost) });
        i += slant.length + 2;
        continue;
      }
    }
    if (!inLabel && ch === "<" && (m = at(HREF_AT, i))) {
      push({ t: "a", href: m[1] ?? "", kids: [], bare: true });
      i += m[0].length;
      continue;
    }
    if (!inLabel && ch === "h" && /^https?:\/\//.test(s.slice(i, i + 8)) && !/[\w/]/.test(s.charAt(i - 1))) {
      const rest = s.slice(i, i + 4100);
      const u = urlAt(rest);
      const over = s.slice(i + u.length);
      if (tail && (/^\.{3,}$/.test(over) || (u.endsWith("…") && !over))) {
        lost?.push(u + over);
        buf += over ? "..." : "…";
        break;
      }
      if (u.includes("…") || /^\.{3,}[^.]/.test(over)) buf += u;
      else push({ t: "a", href: u, kids: [], bare: true });
      i += u.length;
      continue;
    }
    buf += ch;
    i += 1;
  }
  flush();
  return out;
}

export function untok(text: string): string {
  return text.replace(REF_TOK, (_, kind: string, id: string) => tokId(kind, id)).replace(REF_TOK_CUT, (_, kind: string, id: string | undefined, cut: string) => tokId(kind, id, cut) + cut);
}

const oneLine = (line: Line): Line =>
  line.map((n) => {
    if (n.t === "text") return { ...n, s: n.s.replace(/`{3,}/g, "") };
    if (n.t === "code") return { ...n, s: untok(n.s) };
    return n.t === "tok" ? n : { ...n, kids: oneLine(n.kids) };
  });

export const cutShort = (text: string): boolean => CUT_LINE.test(text);

export function mdLine(text: string): Line {
  return oneLine(mdInline(text, false, cutShort(text)));
}

function hrefs(inl: Line, bare: boolean): string[] {
  return inl.flatMap((n) => {
    if (n.t === "a") return bare || (!n.bare && (n.kids.length || !safeUrl(n.href))) ? [n.href] : [];
    return n.t === "b" || n.t === "i" ? hrefs(n.kids, bare) : [];
  });
}

function spoken(inl: Line, urls: boolean): string {
  return inl
    .map((n) => {
      if (n.t === "text" || n.t === "code") return n.s;
      if (n.t === "tok") return n.id + n.cut;
      const kids = spoken(n.kids, urls);
      if (n.t !== "a") return kids;
      if (n.bare || !n.kids.length) return safeUrl(n.href) ?? (urls ? n.href : "");
      return urls && kids !== n.href ? `${kids} (${n.href})` : kids;
    })
    .join("");
}

export const mdPlain = (inl: Line): string => spoken(inl, false);

const MARK_ANY = /(?:\*\*ACTION NEEDED(?::\*\*|\*\*:)|__ACTION NEEDED:__|\bACTION NEEDED:)\s*/g;

export const unmarkAction = (text: string) => text.replace(MARK_ANY, "");

export function cutLine(line: Line, max: number): { line: Line; whole: boolean } {
  const out: Line = [];
  let left = max;
  for (const n of line) {
    const size = mdPlain([n]).length;
    if (size > left) {
      if (n.t === "text" && left > 0) out.push({ ...n, s: n.s.slice(0, left) });
      return { line: out, whole: n.t === "text" || left === 0 };
    }
    out.push(n);
    left -= size;
  }
  return { line: out, whole: true };
}

const HAS_MD = /[`[\]*_<]|https?:/;

export function plain(text: string): string {
  const t = unmarkAction(text);
  return HAS_MD.test(t) ? mdPlain(mdLine(t)) : t;
}

export function plainWithUrls(text: string): string {
  if (!HAS_MD.test(text)) return text;
  const lost: string[] = [];
  const line = mdInline(text, false, cutShort(text), lost);
  const shown = new Set(hrefs(line, true));
  const hidden = [...new Set(lost)].filter((u) => /[^.…]/.test(u) && !shown.has(u));
  const said = spoken(line, true);
  return hidden.length ? `${said} (${hidden.join(", ")})` : said;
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

export function mdTableRows(src: string): boolean[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const code = fences(lines, false);
  let rows = -1;
  let skip = -1;
  return lines.map((raw, n) => {
    if (n === skip) return true;
    if (code[n]) {
      rows = -1;
      return false;
    }
    const line = raw.trimEnd();
    if (rows >= 0 && line.includes("|") && rows < TABLE_MAX_ROWS && !BREAKS_TABLE.test(line) && !headOf(line)) {
      rows += 1;
      return true;
    }
    const next = lines[n + 1];
    rows = line.includes("|") && next !== undefined && isSep(next) && cells(line).length <= TABLE_MAX_COLS ? 0 : -1;
    if (rows === 0) skip = n + 1;
    return rows === 0;
  });
}

const FENCE = /^(`{3,}|~{3,})\s*([^\s{`]*)(.*)$/;
const FENCE_END = /^\s*(`{3,}|~{3,})\s*$/;

const indent = (line: string) => (/^\s*/.exec(line)?.[0] ?? "").replace(/\t/g, "    ").length;

function dedent(line: string, cols: number): string {
  let i = 0;
  let at = 0;
  for (; at < cols && (line[i] === " " || line[i] === "\t"); i += 1) at += line[i] === "\t" ? 4 : 1;
  return " ".repeat(Math.max(0, at - cols)) + line.slice(i);
}

function fenceEnds(lines: readonly string[]): { n: number; mark: string; ind: number }[] {
  return lines.flatMap((line, n) => {
    const mark = FENCE_END.exec(line)?.[1];
    return mark ? [{ n, mark, ind: indent(line) }] : [];
  });
}

const shuts = (mark: string, ind: number, open: { mark: string; floor: number }) => mark[0] === open.mark[0] && mark.length >= open.mark.length && ind - open.floor <= 3;

type FenceLine = { is: "open"; lang: string; item: string } | { is: "code"; text: string } | { is: "close" };

function fences(lines: readonly string[], open: boolean): (FenceLine | null)[] {
  const closers = open ? [] : fenceEnds(lines);
  let next = 0;
  const items: number[] = [];
  let cur: { mark: string; at: number; floor: number } | null = null;
  return lines.map((raw, n) => {
    const line = raw.trimEnd();
    const ind = indent(raw);
    if (cur) {
      if (shuts(FENCE_END.exec(line)?.[1] ?? "", ind, cur)) {
        cur = null;
        return { is: "close" };
      }
      if (!line || ind >= cur.floor) return { is: "code", text: dedent(raw, cur.at) };
      cur = null;
    }
    if (line) while (items.length && ind < (items[items.length - 1] ?? 0)) items.pop();
    const item = /^\s*(?:[-*+]|\d{1,9}[.)])\s+(?=\S)/.exec(line)?.[0] ?? "";
    if (item) items.push(item.replace(/\t/g, "    ").length);
    const floor = items[items.length - 1] ?? 0;
    const m = FENCE.exec(item ? line.slice(item.length) : line.trimStart());
    const mark = m?.[1] ?? "";
    if (!m || (!item && ind - floor > 3) || (mark[0] === "`" && m[3]?.includes("`"))) return null;
    while ((closers[next]?.n ?? lines.length) <= n) next += 1;
    if (!open && !closers.slice(next).some((c) => shuts(c.mark, c.ind, { mark, floor }))) return null;
    cur = { mark, at: item ? floor : ind, floor };
    return { is: "open", lang: m[2] ?? "", item };
  });
}

const QUOTE = /^ {0,3}> ?/;
const QUOTE_DEPTH = 4;

export function mdBlocks(src: string, cut = false, depth = 0): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").trimEnd().split("\n");
  const last = cut ? lines.length - 1 : -1;
  const blocks: Block[] = [];
  let cur: Block | null = null;
  let top: { t: "ul" | "ol"; ind: number; start: number; n: number } | null = null;
  let skip = -1;
  const marks = fences(lines, cut);
  let code: string[] = [];
  const openCode = (lang: string) => {
    blocks.push({ t: "code", lang, lines: (code = []) });
    cur = null;
  };
  let quote: string[] | null = null;
  const endQuote = (tail: boolean) => {
    if (quote?.some((l) => l.trim())) blocks.push({ t: "quote", blocks: mdBlocks(quote.join("\n"), tail, depth + 1) });
    quote = null;
  };
  lines.forEach((raw, n) => {
    const inline = (t: string) => mdInline(t, false, n === last);
    if (n === skip) return;
    const mark = marks[n];
    if (mark?.is === "code") code.push(mark.text);
    if (mark && mark.is !== "open") return;
    const line = mark?.item || raw.trimEnd();
    let m: RegExpExecArray | null;
    const ind = indent(raw);
    if (depth < QUOTE_DEPTH && (m = QUOTE.exec(raw))) {
      (quote ??= []).push(raw.slice(m[0].length));
      cur = top = null;
      return;
    }
    endQuote(false);
    if (mark && !mark.item) return openCode(mark.lang);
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
      if (mark) openCode(mark.lang);
    } else if (cur && (cur.t === "ul" || cur.t === "ol") && /^\s/.test(raw)) cur.items[cur.items.length - 1]?.push(inline(line.trim()));
    else if (cur?.t === "p") cur.lines.push(inline(line));
    else {
      blocks.push((cur = { t: "p", lines: [inline(line)] }));
      top = null;
    }
  });
  endQuote(cut);
  return blocks;
}

const MARK = "**ACTION NEEDED:**";
export const ACT_MAX = 2000;
const QUOTED = String.raw`"[^"]*"|“[^”]*”`;
const HERE_AT = /,? here:\s*(?:`?https?:\/\/|\[[^\]\n]*\]\(https?:\/\/)/;
const unquoted = (t: string) => t.replace(new RegExp("`[^`]*`|" + QUOTED, "gu"), (q) => (q[0] === "`" ? q : " ".repeat(q.length)));
const bareMarks = (t: string) =>
  unslant(t)
    .replace(/\*\*/g, "")
    .replace(/`([^`\n]+)`/g, (m, code: string) => (plain(code) === code ? code : m))
    .replace(/`(?=["“])|(?<=["”])`/g, "");
function beforeHere(t: string): string {
  const s = bareMarks(unmarkAction(t));
  const hi = unquoted(s).search(HERE_AT);
  return (hi < 0 ? s : s.slice(0, hi)).replace(/\s+/g, " ");
}
const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);

const MARKS = [MARK, "**ACTION NEEDED**:", "__ACTION NEEDED:__"];
const PLAIN_MARK = /\bACTION NEEDED:/;
const masked = (l: string) =>
  l
    .replace(/\[([^\]\n]{0,500})\](?=\([^\s()])/g, (m) => m.replace(/[.?!]/g, "x"))
    .replace(/`[^`\n]*`|https?:\/\/\S*[^\s.,;:!?)\]*_]/g, (m) => "x".repeat(m.length));

function markAt(lines: readonly string[]): { i: number; at: number; len: number } | null {
  for (const [i, l] of lines.entries()) {
    for (const m of MARKS) {
      const at = l.indexOf(m);
      if (at >= 0) return { i, at, len: m.length };
    }
  }
  const code = fences(lines, true);
  for (const [i, l] of lines.entries()) {
    const m = code[i] ? null : PLAIN_MARK.exec(masked(l));
    if (m) return { i, at: m.index, len: m[0].length };
  }
  return null;
}

export interface AskAt {
  how: "action" | "call" | "question";
  i: number;
  start: number;
  end: number;
  text: string;
}

const CALL = /(?:\*\*|__)?\byour call(?::(?:\*\*|__)?|(?:\*\*|__):)[ \t]*/i;
const DECIDE = /^\s*(?:\*\*|__)decide:?(?:\*\*|__)/im;
const SENT_END = String.raw`(?<!\b(?:e\.g|i\.e|vs|cf))[.?!](?=[*_)\]"”'’]*(?:\s|$))`;
const ITEM = /^\s*(?:[-*+]\s+|\d+[.)]\s+)/;
const ends = (m: string) => [...m.matchAll(new RegExp(SENT_END, "g"))];

function paragraphs(text: string): { from: number; to: number; item: boolean }[] {
  const out: { from: number; to: number; item: boolean }[] = [];
  let at = 0;
  let cur: { from: number; to: number; item: boolean } | null = null;
  const lines = text.split("\n");
  const code = fences(lines, true);
  for (const [i, l] of lines.entries()) {
    const from = at;
    at += l.length + 1;
    const prose = !code[i] && /\S/.test(l) && !/^\s*(?:\||#{1,6}\s|>)/.test(l);
    if (!prose) {
      cur = null;
      continue;
    }
    if (cur && !ITEM.test(l) && (!cur.item || /^\s/.test(l))) cur.to = from + l.length;
    else out.push((cur = { from, to: from + l.length, item: ITEM.test(l) }));
  }
  return out;
}

function sentenceEnd(m: string, from: number): number {
  const e = ends(m).find((x) => x.index >= from);
  return e ? e.index + 1 : m.length;
}

function sentenceStart(m: string, to: number): number {
  const start = (ends(m).filter((x) => x.index < to).pop()?.index ?? -1) + 1;
  const lead = /^\s*(?:[-*+]\s+|\d+[.)]\s+)?(?:\*\*|__)?/.exec(m.slice(start))?.[0].length ?? 0;
  return start + lead;
}

const flat = (t: string) => unbar(t).replace(/(?<!`)(`{1,3})(?!`)[^`\n]{1,500}\1(?!`)|\*\*/g, (m) => (m === "**" ? "" : m)).replace(/\s+/g, " ").trim();

function closer(t: string): string {
  const s = flat(t);
  return s.replace(/^\w/, (c) => c.toUpperCase()).replace(/\.$/, /\bor\b/i.test(s) ? "?" : ".");
}

const lineOf = (text: string, at: number) => text.slice(0, at).split("\n").length - 1;

export function askAt(body: string): AskAt | null {
  const text = body.replace(/\r\n?/g, "\n");
  const lines = text.split("\n");
  const mk = markAt(lines);
  if (mk) {
    const l = lines[mk.i] ?? "";
    const t = l.slice(mk.at + mk.len).trim();
    const off = lines.slice(0, mk.i).reduce((n, x) => n + x.length + 1, 0);
    return l.length > ACT_MAX || !t ? null : { how: "action", i: mk.i, start: off + mk.at, end: off + l.length, text: t };
  }
  if (DECIDE.test(text)) return null;
  const paras = paragraphs(text);
  for (const p of paras) {
    const m = masked(text.slice(p.from, p.to));
    const c = CALL.exec(m);
    if (!c) continue;
    const from = c.index + c[0].length;
    const end = sentenceEnd(m, from);
    const t = text.slice(p.from + from, p.from + end);
    if (flat(t)) return { how: "call", i: lineOf(text, p.from + c.index), start: p.from + c.index, end: p.from + end, text: closer(t) };
  }
  for (const p of [...paras].reverse()) {
    const m = masked(text.slice(p.from, p.to));
    const q = ends(m).filter((e) => e[0] === "?").pop();
    if (!q) continue;
    const start = sentenceStart(m, q.index);
    const t = flat(text.slice(p.from + start, p.from + q.index + 1));
    if (/\p{L}{2}/u.test(t)) return { how: "question", i: lineOf(text, p.from + start), start: p.from + start, end: p.from + q.index + 1, text: t };
  }
  return null;
}

const REQUEST = /^(?:please|choose|decide|confirm|approve|pick|authorize|select|do not|don['’]t|never|(?:can|could|would|will) you|(?:I|we) need (?:you to|your))\b/i;
const REPLY = /^(?:then )?(?:reply|answer|say)(?:…|\s+(?:with\b|["“'‘`]))/i;
const COMMAND = /^(?:review|merge|retry|rerun|deploy|publish|ship|allow|start|release|open|run|hold|accept)\s+(?:(?:the|this|it|PR|MR)\b|#\d)/i;
const CONDITION = /^(?:do not|don['’]t|only|until|unless|if|before|after|wait|otherwise|never|but|except|provided|once)\b/i;
const QUESTION = /^(?:should|shall|can|could|would|will|do|which|what|when|how|may|are|is)\b/i;
const ACTION = /(?:^\s*|[.!?"]\s+|\n\s*)(?:\*\*)?Action:(?:\*\*)?\s+(?=\S)/i;

function requestMask(text: string, spans = paragraphs(text)): string {
  let quote: { close: string; escaped: boolean } | null = null;
  let prose = "";
  let from = 0;
  let span = 0;
  for (const match of text.matchAll(/["“”‘’']|`+/gu)) {
    const ch = match[0];
    const at = match.index;
    while (at >= (spans[span]?.to ?? Infinity)) span++;
    if (at < (spans[span]?.from ?? Infinity)) continue;
    let start = at;
    while (text[start - 1] === "\\") start--;
    const escaped = (at - start) % 2 === 1;
    if (!quote) {
      if (ch === "”" || ch === "’" || ((ch === "'" || ch === "‘") && /[\p{L}\p{N}]/u.test(text[start - 1] ?? ""))) continue;
      quote = { close: ch === "“" ? "”" : ch === "‘" ? "’" : ch, escaped };
      prose += text.slice(from, start);
    } else if (ch === quote.close && escaped === quote.escaped) {
      if ((ch === "'" || ch === "’") && /[\p{L}\p{N}]/u.test(text[at + 1] ?? "")) continue;
      from = at + ch.length;
      prose += '"' + "x".repeat(from - prose.length - 2) + '"';
      quote = null;
    }
  }
  return masked(quote ? prose : prose + text.slice(from));
}

export function trimCutQuote(text: string): string {
  const end = requestMask(text).length;
  return end === text.length ? text : text.slice(0, end).trimEnd().replace(/\s+or$/i, "") + "…";
}

export function cutsMarkedAction(prefix: string, action: string): boolean {
  const at = prefix.indexOf(MARK);
  if (at < 0) return false;
  const tail = prefix.slice(at + MARK.length);
  if (tail.includes("\n") || !action.startsWith(tail.trimStart())) return false;
  const spans = paragraphs(prefix);
  return spans.some((p) => p.from <= at && at < p.to) && requestMask(prefix, spans).startsWith(MARK, at);
}

const followsRequest = (s: string) => CONDITION.test(s) || REPLY.test(s) || REQUEST.test(s);
const startsRequest = (s: string) => REQUEST.test(s) || REPLY.test(s) || COMMAND.test(s) || QUESTION.test(s);
const startsClause = (s: string) => startsRequest(s) || CONDITION.test(s);

export function requestText(body: string): string | null {
  const text = unslant(body.replace(/\r\n?/g, "\n"));
  const spans = paragraphs(text);
  const mask = requestMask(text, spans);
  const blocks: { from: number; to: number }[] = [];
  for (const p of spans) {
    const prev = blocks.at(-1);
    if (prev && !text.slice(prev.to, p.from).trim() && CONDITION.test(flat(mask.slice(p.from, p.to)))) prev.to = p.to;
    else blocks.push(p);
  }
  const mark = markAt(blocks.map((p) => mask.slice(p.from, p.to)));
  let question: string | null = null;
  let command: string | null = null;
  let marked: string | null = null;
  for (const [i, p] of blocks.entries()) {
    if (mark && i < mark.i) continue;
    const at = p.from + (mark?.i === i ? mark.at + mark.len : 0);
    const prose = text.slice(at, p.to);
    const m = mask.slice(at, p.to);
    if (mark?.i === i) marked = flat(prose);
    const action = ACTION.exec(m) ?? DECIDE.exec(m);
    if (action) return flat(prose.slice(action.index + action[0].length).replace(/^\s*:\s*/, ""));
    const call = CALL.exec(m);
    if (call) {
      const from = call.index + call[0].length;
      const end = sentenceEnd(m, from);
      return closer(prose.slice(from, followsRequest(flat(m.slice(end))) ? undefined : end));
    }
    let start = 0;
    const boundaries = [...m.matchAll(new RegExp(`${SENT_END}|\\n|"(?=\\s)`, "g"))];
    for (const end of [...boundaries.map((e) => e.index + 1), m.length]) {
      const tail = flat(m.slice(end));
      const lead = flat(m.slice(start, end));
      if (end < m.length && (m[end - 1] === "\n" || m[end - 1] === '"')) {
        if (CONDITION.test(lead) && startsRequest(tail)) return flat(prose.slice(start));
        if (startsClause(lead) || !startsClause(tail)) continue;
      }
      const decision = m[end - 1] === "?" && /\p{L}{2}/u.test(lead);
      const directive = decision || COMMAND.test(lead) || REQUEST.test(lead);
      if (mark?.i === i && directive && /^\s*\n/.test(m.slice(end)) && !CONDITION.test(tail) && !REPLY.test(tail)) {
        return flat(prose.slice(start, end));
      }
      const instruction = flat(prose.slice(start, followsRequest(tail) ? undefined : end));
      if (REPLY.test(lead)) return flat(prose.slice(start));
      if (REQUEST.test(lead) || (directive && CONDITION.test(tail))) return instruction;
      if (decision) {
        if (!command || QUESTION.test(lead)) question = instruction;
      } else if (COMMAND.test(lead)) {
        command = instruction;
        question = null;
      }
      start = end;
    }
    if (mark?.i === i && (question || command)) return question ?? command;
  }
  return question ?? command ?? marked;
}

export function gateBody(text: string, found: AskAt | null = null): string {
  const t0 = text.replace(/\r\n?/g, "\n");
  if (found && found.how !== "action") {
    const p = paragraphs(t0).find((x) => x.from <= found.start && found.end <= x.to);
    const before = t0.slice(0, found.start).replace(/[ \t]+$/, "");
    const after = t0.slice(found.end).replace(/^[*_]*[ \t]*/, "");
    const rest = p ? t0.slice(p.from, found.start) + t0.slice(found.end, p.to) : "x";
    const out = !p || /[\p{L}\p{N}]/u.test(rest.replace(/(?:\*\*|__)/g, "")) ? before + (before && !before.endsWith("\n") && after && !after.startsWith("\n") ? " " : "") + after : t0.slice(0, p.from) + t0.slice(p.to + 1);
    return out.replace(/\n[ \t]+\n/g, "\n\n").replace(/\n{3,}/g, "\n\n").replace(/^\s*\n/, "").replace(/\s+$/, "");
  }
  const lines = t0.split("\n");
  const mk = markAt(lines);
  if (!mk) return lines.join("\n");
  const i = mk.i;
  const l = lines[i] ?? "";
  if (l.length > ACT_MAX) return lines.join("\n");
  const at = mk.at;
  const act = l.slice(at);
  const hi = unquoted(act).search(HERE_AT);
  const rest = hi < 0 ? "" : (/^,? here:\s*(?:`?https?:\/\/[^\s`]+?`?|\[[^\]\n]*\]\([^\s()]*\))(?:\s*\.)?(?:\s+(.*))?$/s.exec(act.slice(hi))?.[1] ?? "");
  const keep = [l.slice(0, at).trim(), rest.trim()].filter(Boolean).join(" ");
  if (keep) lines[i] = keep;
  else lines.splice(i, 1);
  return lines.join("\n").replace(/^\s*\n/, "");
}

const unquote = (t: string) =>
  t
    .trim()
    .replace(/^["“'‘]|["”'’]$/g, "")
    .trim()
    .toLowerCase();
const optKey = (t: string) => unquote(t.trim().replace(/:$/, ""));
interface Want {
  exact: Map<string, number>;
  loose: Map<string, number>;
}
const lookup = (want: Want, t: string) => want.exact.get(unquote(t)) ?? want.loose.get(optKey(t));
const OPT_SEP = /^\s*[:\-\u2013\u2014]\s*/;

function optItem(it: Line[], want: Want): { i: number; lines: Line[] } | null {
  const l = it[0] ?? [];
  const f = l[0];
  if (!f) return null;
  let i: number | undefined;
  let first: Line;
  if (f.t === "b" || f.t === "code") {
    i = lookup(want, f.t === "b" ? mdPlain(f.kids) : f.s);
    const r = l[1];
    first = r && r.t === "text" ? [{ t: "text", s: r.s.replace(OPT_SEP, "") }, ...l.slice(2)] : l.slice(1);
  } else if (f.t === "text") {
    const m = /^\s*["“]([^"”]+)["”]/.exec(f.s);
    if (!m || !OPT_SEP.test(f.s.slice(m[0].length))) return null;
    i = lookup(want, m[1] ?? "");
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

export function gateParts(options: readonly string[], body: string, decide = true): GateParts {
  const keys = options.map(optKey);
  const want: Want = {
    exact: new Map(options.map((o, i) => [unquote(o), i])),
    loose: new Map(keys.flatMap((k, i) => (keys.indexOf(k) === keys.lastIndexOf(k) ? [[k, i] as const] : []))),
  };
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
    if (decide && !ask && b.t === "p" && f?.t === "b" && /^decide:?$/i.test(mdPlain(f.kids).trim())) {
      const r = l[1];
      ask = [r?.t === "text" ? [{ t: "text", s: r.s.replace(/^\s*:?\s*/, "") }, ...l.slice(2)] : l.slice(1), ...b.lines.slice(1)];
      continue;
    }
    if (list && !list.depth && options.length) {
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
  const a = askAt(body);
  return a?.how === "action" ? a.text : null;
}

export function askCovered(text: string, options: readonly string[]): boolean {
  if (text.length > ACT_MAX) return false;
  const s = beforeHere(text);
  const first = s.search(new RegExp(QUOTED, "u"));
  if (first < 0 || !options.length) return false;
  return /^[\s,:;.]*(?:(?:please|either|just|reply|answer|say|with|one of)\b[\s,:;.]*)*$/i.test(s.slice(0, first));
}

export function optWhy(text: string, options: readonly string[]): (string | null)[] {
  if (text.length > ACT_MAX) return options.map(() => null);
  const i = text.indexOf(MARK);
  const s = beforeHere(i < 0 ? text : text.slice(i));
  const esc = (t: string) => bareMarks(t).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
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
