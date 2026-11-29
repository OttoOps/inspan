import fs from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import vm from "node:vm";

const APP_RS = new URL("../../../../src/app.rs", import.meta.url);
const MAX_CHARS = 24_000;
const MARKER = "--- TRUNCATED ---";

export function execPrelude() {
  const src = fs.readFileSync(APP_RS, "utf8");
  const m = /const EXEC_PRELUDE: &str = r#"([\s\S]*?)"#;/.exec(src);
  if (!m) throw new Error("EXEC_PRELUDE not found in src/app.rs");
  return m[1];
}

function stripFences(src) {
  let s = src.trim();
  if (s.startsWith("```")) {
    s = s.slice(s.indexOf("\n") + 1);
    s = s.trimEnd().replace(/```$/, "");
  }
  return s.trim();
}

const compiles = (code) => {
  try {
    new vm.Script(code);
    return true;
  } catch {
    return false;
  }
};

export function prepare(code) {
  let js;
  try {
    js = stripTypeScriptTypes(stripFences(code), { mode: "strip" });
  } catch (e) {
    throw new Error(`SyntaxError: ${e.message}`);
  }
  const body = js.trim().replace(/;\s*$/, "");
  if (compiles(`(${body}\n)`)) return body;
  for (const cut of [body.lastIndexOf("\n"), body.lastIndexOf(";")]) {
    const withReturn = `async () => {\n${body.slice(0, cut + 1)}\nreturn (${body.slice(cut + 1)});\n}`;
    if (compiles(`(${withReturn})`)) return withReturn;
  }
  const plain = `async () => {\n${js}\n}`;
  if (compiles(`(${plain})`)) return plain;
  try {
    new vm.Script(`(${plain})`);
  } catch (e) {
    throw new Error(`SyntaxError: ${e.message}`);
  }
  return plain;
}

const size = (v) => JSON.stringify(v)?.length ?? 0;

function shrink(v, budget) {
  if (size(v) <= budget) return v;
  if (typeof v === "string") {
    const tail = ` ${MARKER} (${v.length} chars in full)`;
    return v.slice(0, Math.max(0, budget - tail.length - 4)) + tail;
  }
  if (Array.isArray(v)) {
    const out = [];
    let used = 2;
    for (const item of v) {
      const s = shrink(item, Math.max(48, Math.floor((budget - used) / Math.max(1, v.length - out.length))));
      if (used + size(s) + 40 > budget) break;
      out.push(s);
      used += size(s) + 1;
    }
    if (out.length < v.length) out.push(`${MARKER} ${v.length - out.length} more items`);
    return out;
  }
  if (v && typeof v === "object") {
    const keys = Object.keys(v);
    const out = {};
    let used = 2;
    for (const [i, k] of keys.entries()) {
      const s = shrink(v[k], Math.max(48, Math.floor((budget - used) / (keys.length - i))));
      if (used + size(s) + k.length + 40 > budget) {
        out[MARKER] = `${keys.length - i} more keys`;
        break;
      }
      out[k] = s;
      used += size(s) + k.length + 4;
    }
    return out;
  }
  return MARKER;
}

export function render(result, logs) {
  const full = logs.length ? { result, logs } : { result };
  const text = JSON.stringify(full);
  if (text.length <= MAX_CHARS) return text;
  const note = `${MARKER} The output was ${text.length} chars, over the ${MAX_CHARS} cap; the largest values were cut. Narrow the request to reduce response size.`;
  return JSON.stringify({ ...shrink(full, MAX_CHARS - note.length - 20), truncated: note });
}

const describe = (e) => {
  if (e && typeof e === "object" && "message" in e) {
    const msg = String(e.message).replace(/^.* is not a function$/, "not a function");
    return e.name === "Error" ? msg : `${e.name}: ${msg}`;
  }
  return String(e);
};

const CONSOLE = `(() => {
  const sink = globalThis.__log;
  delete globalThis.__log;
  const fmt = (a) => a.map((x) => { if (typeof x === "string") return x; try { return JSON.stringify(x); } catch { return String(x); } }).join(" ");
  const at = (level) => (...a) => sink(level === "log" ? fmt(a) : "[" + level + "] " + fmt(a));
  globalThis.console = Object.freeze({ log: at("log"), info: at("log"), debug: at("log"), warn: at("warn"), error: at("error") });
})();`;

export async function run({ code, prelude = "", globals = {}, host = null, timeoutMs = 60_000, globalNames }) {
  const logs = [];
  let js;
  try {
    js = prepare(code);
  } catch (e) {
    return { isError: true, text: `Error: ${e.message}`, logs };
  }
  const ctx = vm.createContext(vm.constants.DONT_CONTEXTIFY, { codeGeneration: { strings: false, wasm: false } });
  ctx.__log = (line) => logs.push(String(line));
  if (host) {
    ctx.__host = async (op, args) => {
      try {
        return JSON.stringify(await host(op, JSON.parse(args)));
      } catch (e) {
        return JSON.stringify({ ok: false, error: String(e?.message ?? e) });
      }
    };
  }
  for (const [k, v] of Object.entries(globals)) ctx[`__json_${k}`] = JSON.stringify(v);
  const failure = (e) => {
    let text = `Error: ${describe(e)}`;
    if (/is not defined/.test(text)) text += `\nAvailable globals: ${globalNames}.`;
    if (logs.length) text += `\nLogs:\n${logs.join("\n")}`;
    return { isError: true, text, logs };
  };
  try {
    vm.runInContext(CONSOLE, ctx);
    for (const k of Object.keys(globals)) {
      vm.runInContext(`globalThis.${k} = JSON.parse(globalThis.__json_${k}); delete globalThis.__json_${k};`, ctx);
    }
    if (prelude) vm.runInContext(prelude, ctx);
    vm.runInContext(`globalThis.__main = (\n${js}\n);`, ctx, { timeout: timeoutMs });
    const pending = vm.runInContext(
      "(async () => { const m = globalThis.__main; const v = await (typeof m === \"function\" ? m() : m); return JSON.stringify(v === undefined ? null : v) ?? \"null\"; })()",
      ctx,
      { timeout: timeoutMs },
    );
    let timer;
    const limit = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`execution timed out after ${timeoutMs} ms`)), timeoutMs);
    });
    const out = await Promise.race([pending, limit]).finally(() => clearTimeout(timer));
    const value = JSON.parse(out);
    const vars = host ? JSON.parse(vm.runInContext("JSON.stringify(globalThis.vars ?? {})", ctx)) : undefined;
    return { isError: false, text: render(value, logs), logs, vars };
  } catch (e) {
    return failure(e);
  }
}
