export type YamlMap = Record<string, string | Record<string, string>>;

export type YamlParsed = { ok: true; value: YamlMap } | { ok: false; message: string };

const LINE = /^( *)([A-Za-z0-9_.-]+)[ \t]*:(?:[ \t]+(.*))?$/;

const UNCLOSED = { problem: "has a quoted value that does not close" };

const ESCAPES: Readonly<Record<string, string>> = {
  "0": "\0", a: "\x07", b: "\b", t: "\t", "\t": "\t", n: "\n", v: "\v", f: "\f", r: "\r", e: "\x1b",
  " ": " ", '"': '"', "/": "/", "\\": "\\", N: "\u0085", _: "\u00a0", L: "\u2028", P: "\u2029",
};
const HEX_DIGITS: Readonly<Record<string, number>> = { x: 2, u: 4, U: 8 };

function scalar(raw: string): string | { problem: string } {
  const text = raw.trim();
  if (text.startsWith('"')) {
    let out = "";
    let i = 1;
    while (i < text.length && text[i] !== '"') {
      if (text[i] !== "\\") {
        out += text[i++];
        continue;
      }
      const code = text[i + 1] ?? "";
      const width = HEX_DIGITS[code];
      if (width !== undefined) {
        const digits = text.slice(i + 2, i + 2 + width);
        const point = /^[0-9a-fA-F]+$/.test(digits) && digits.length === width ? parseInt(digits, 16) : NaN;
        if (!(point <= 0x10ffff) || (point >= 0xd800 && point <= 0xdfff)) return { problem: `has a bad \\${code} escape` };
        out += String.fromCodePoint(point);
        i += 2 + width;
      } else if (Object.hasOwn(ESCAPES, code)) {
        out += ESCAPES[code];
        i += 2;
      } else return { problem: code ? `has an unknown escape \\${code}` : UNCLOSED.problem };
    }
    if (i >= text.length) return UNCLOSED;
    const rest = text.slice(i + 1).trim();
    return rest === "" || rest.startsWith("#") ? out : UNCLOSED;
  }
  if (text.startsWith("'")) {
    let out = "";
    let i = 1;
    for (;;) {
      if (i >= text.length) return UNCLOSED;
      if (text[i] === "'") {
        if (text[i + 1] === "'") {
          out += "'";
          i += 2;
          continue;
        }
        break;
      }
      out += text[i++];
    }
    const rest = text.slice(i + 1).trim();
    return rest === "" || rest.startsWith("#") ? out : UNCLOSED;
  }
  const comment = text.search(/(^|[ \t])#/);
  return (comment < 0 ? text : text.slice(0, comment)).trim();
}

export function parseFlatYaml(text: string): YamlParsed {
  const value: YamlMap = Object.create(null) as YamlMap;
  const lines = text.replace(/^﻿/, "").split(/\r?\n/);
  let block: Record<string, string> | null = null;
  let blockIndent: number | null = null;
  let skipDeeperThan: number | null = null;
  let started = false;
  let ended = false;
  for (const [index, line] of lines.entries()) {
    const at = `line ${index + 1}`;
    const trimmed = line.trim();
    if (trimmed === "" || trimmed.startsWith("#")) continue;
    if (ended) return { ok: false, message: `${at} follows the end of the document` };
    if (/^(\.\.\.|---)([ \t]|$)/.test(line)) {
      if (!/^(\.\.\.|---)([ \t]+(#.*)?)?$/.test(line)) return { ok: false, message: `${at} has text after a document marker` };
      if (line.startsWith("...")) {
        ended = true;
        continue;
      }
      if (started) return { ok: false, message: `${at} starts a second document` };
      started = true;
      continue;
    }
    started = true;
    if (/^ *\t/.test(line)) return { ok: false, message: `${at} indents with a tab` };
    const indent = line.length - line.trimStart().length;
    if (skipDeeperThan !== null) {
      if (indent > skipDeeperThan) continue;
      skipDeeperThan = null;
    }
    const m = LINE.exec(line);
    if (!m) return { ok: false, message: `${at} is not a "key: value" line` };
    const key = m[2]!;
    const raw = m[3] ?? "";
    const isBlock = raw.trim() === "" || raw.trim().startsWith("#");
    if (raw.trim() === "|" || raw.trim() === ">") {
      skipDeeperThan = indent;
      continue;
    }
    if (indent === 0) {
      block = null;
      blockIndent = null;
      if (isBlock) {
        block = Object.create(null) as Record<string, string>;
        value[key] = block;
        continue;
      }
      const v = scalar(raw);
      if (typeof v !== "string") return { ok: false, message: `${at} ${v.problem}` };
      value[key] = v;
      continue;
    }
    if (!block) return { ok: false, message: `${at} is indented under nothing` };
    blockIndent ??= indent;
    if (indent !== blockIndent) return { ok: false, message: `${at} is indented unlike the lines above it` };
    if (isBlock) {
      skipDeeperThan = indent;
      continue;
    }
    const v = scalar(raw);
    if (typeof v !== "string") return { ok: false, message: `${at} ${v.problem}` };
    block[key] = v;
  }
  return { ok: true, value };
}
