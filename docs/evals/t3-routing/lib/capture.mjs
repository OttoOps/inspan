import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";

const T3 = "mcp__t3-code__";
const T3CM = "mcp__t3cm__";
const LAST_T3_SECTION = "### Text the user must read mid-turn";

function recentTranscripts(root, days) {
  const since = Date.now() - days * 864e5;
  const out = [];
  for (const dir of fs.readdirSync(root)) {
    const full = path.join(root, dir);
    if (!fs.statSync(full).isDirectory()) continue;
    for (const name of fs.readdirSync(full)) {
      if (!name.endsWith(".jsonl")) continue;
      const file = path.join(full, name);
      const { mtimeMs } = fs.statSync(file);
      if (mtimeMs > since) out.push({ file, mtimeMs });
    }
  }
  return out;
}

export function hostAppend(systemText) {
  const start = systemText.indexOf("<runtime_info>");
  const heading = systemText.indexOf(LAST_T3_SECTION, start);
  if (start === -1 || heading === -1) return null;
  const paragraph = systemText.indexOf("\n\n", heading + LAST_T3_SECTION.length);
  const end = systemText.indexOf("\n\n", paragraph + 2);
  const text = systemText.slice(start, end === -1 ? undefined : end).trim();
  return text.includes("## T3 Code orchestration") ? text : null;
}

const SESSION_PARTS = ["deferred", "append", "instructions", "searchDef", "executeDef"];

export function pickSession(sessions) {
  const complete = sessions.filter((s) => SESSION_PARTS.every((k) => s[k])).sort((a, b) => b.at - a.at);
  return complete[0] ?? null;
}

async function scanTranscripts(root, days) {
  const defs = new Map();
  const sessions = [];
  for (const { file, mtimeMs } of recentTranscripts(root, days)) {
    const lines = readline.createInterface({ input: fs.createReadStream(file) });
    const session = { file, at: 0, deferred: null, append: null, instructions: null, searchDef: null, executeDef: null };
    const loaded = new Set();
    for await (const line of lines) {
      if (!line.includes(T3) && !line.includes("## t3cm\\n")) continue;
      let rec;
      try {
        rec = JSON.parse(line);
      } catch {
        continue;
      }
      const at = Date.parse(rec.timestamp ?? "") || mtimeMs;
      session.at = Math.max(session.at, at);
      const def = (tool) => {
        if (!tool?.name?.startsWith(T3) && !tool?.name?.startsWith(T3CM)) return;
        const cur = defs.get(tool.name);
        if (!cur || cur.at < at) defs.set(tool.name, { at, value: tool });
        if (tool.name === `${T3CM}search`) session.searchDef = tool;
        if (tool.name === `${T3CM}execute`) session.executeDef = tool;
      };
      const att = rec.attachment;
      if (rec.type === "attachment" && att?.type === "deferred_tools_record") att.entries.forEach(def);
      if (rec.type === "attachment" && att?.type === "deferred_tools_delta") {
        const names = att.addedNames.filter((n) => n.startsWith(T3));
        if (names.length >= 20) session.deferred = names;
      }
      if (rec.type === "attachment" && att?.type === "mcp_instructions_delta") {
        const block = att.addedBlocks.find((b) => b.startsWith("## t3cm\n"));
        if (block) session.instructions = block.slice("## t3cm\n".length);
      }
      if (rec.type === "api-request-shape") {
        const tools = rec.shape?.tools ?? [];
        tools.forEach(def);
        for (const t of tools) if (t.name.startsWith(T3)) loaded.add(t.name);
        const append = hostAppend((rec.shape?.system ?? []).map((b) => b.text ?? "").join("\n"));
        if (append) session.append = append;
      }
    }
    if (session.deferred) session.eager = [...loaded].filter((n) => !session.deferred.includes(n)).sort();
    sessions.push(session);
  }
  return { defs, sessions };
}

function t3cm(args, input) {
  return execFileSync(process.env.T3CM ?? "t3cm", args, { input, encoding: "utf8", maxBuffer: 64 << 20 });
}

function search(code) {
  const out = JSON.parse(t3cm(["search", "-"], code));
  if (out.truncated) throw new Error(`search output was truncated for: ${code}`);
  return out.result;
}

function liveCatalog() {
  const count = search("async () => catalog.length");
  const entries = [];
  for (let i = 0; i < count; i += 1) entries.push(search(`async () => catalog[${i}]`));
  return entries;
}

function privateWords() {
  const words = new Set();
  const add = (value) => {
    for (const w of String(value ?? "").split(/[\s+.]+/)) if (w.length >= 4) words.add(w.toLowerCase());
  };
  const git = (key) => {
    try {
      return execFileSync("git", ["config", key], { encoding: "utf8" }).trim();
    } catch {
      return "";
    }
  };
  add(os.userInfo().username);
  add(git("user.name"));
  add(git("user.email").split("@")[0]);
  return [...words];
}

export function privacyFindings(text, words = privateWords()) {
  const found = [];
  const email = text.match(/[\w.+-]+@[\w-]+\.[\w.-]+/g) ?? [];
  found.push(...email.filter((e) => !/@(example|acme)\./.test(e)).map((e) => `email ${e}`));
  const home = text.match(/\/(?:home|Users)\/[\w.-]+\//g) ?? [];
  found.push(...home.filter((h) => !/\/(?:home|Users)\/user\//.test(h)).map((h) => `path ${h}`));
  for (const w of words) {
    if (new RegExp(`\\b${w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`, "i").test(text)) found.push(`word ${w}`);
  }
  return found;
}

export async function capture({ dir, transcripts, days }) {
  const { defs, sessions } = await scanTranscripts(transcripts, days);
  const session = pickSession(sessions);
  if (!session) {
    throw new Error(
      `No T3 Code session in ${transcripts} from the last ${days} days recorded all of a deferred T3 tool list, T3's system prompt append, t3cm's MCP instructions, and loaded mcp__t3cm__search and mcp__t3cm__execute.`,
    );
  }
  const { deferred, append, instructions, searchDef, executeDef } = session;
  const catalog = liveCatalog();
  const catalogT3 = new Map(catalog.filter((e) => e.kind === "t3").map((e) => [e.name, e]));
  const eager = session.eager ?? [];
  const names = [...new Set([...eager, ...deferred])];
  const tools = names.map((full) => {
    const name = full.slice(T3.length);
    const def = defs.get(full)?.value;
    const fromCatalog = catalogT3.get(name);
    const source = def ? "session" : fromCatalog ? "catalog" : "stub";
    return {
      name,
      description: def?.description ?? fromCatalog?.description ?? `T3 Code tool ${name}.`,
      inputSchema: def?.input_schema ?? fromCatalog?.inputSchema ?? { type: "object", additionalProperties: true },
      eager: eager.includes(full),
      hostOnly: !catalogT3.has(name),
      source,
    };
  });
  const files = {
    "fixtures/session-tools.json": `${JSON.stringify({ tools }, null, 1)}\n`,
    "fixtures/catalog.ndjson": `${catalog.map((e) => JSON.stringify(e)).join("\n")}\n`,
    "fixtures/host-append.md": `${append}\n`,
    "variants/baseline.json": `${JSON.stringify(
      {
        name: "baseline",
        about: "t3cm's production text, captured from a live session.",
        instructions,
        searchDescription: searchDef.description,
        executeDescription: executeDef.description,
        ruleText: null,
        hiddenTools: [],
        settings: null,
      },
      null,
      2,
    )}\n`,
  };
  const words = privateWords();
  const problems = Object.entries(files).flatMap(([file, text]) =>
    privacyFindings(text, words).map((f) => `${file}: ${f}`),
  );
  if (problems.length) throw new Error(`Captured text holds private data; nothing written:\n${problems.join("\n")}`);
  for (const [file, text] of Object.entries(files)) fs.writeFileSync(path.join(dir, file), text);
  const counts = tools.reduce((acc, t) => ({ ...acc, [t.source]: (acc[t.source] ?? 0) + 1 }), {});
  return {
    tools: tools.length,
    hostOnly: tools.filter((t) => t.hostOnly).length,
    bySource: counts,
    catalog: catalog.length,
  };
}
