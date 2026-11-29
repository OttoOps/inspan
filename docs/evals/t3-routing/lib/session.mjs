import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { FakeServers, t3cmTools } from "./mcp-server.mjs";
import { grade, measure, parseStream } from "./metrics.mjs";
import { World } from "./world.mjs";

const REPO_TEMPLATE = new URL("../fixtures/repo/", import.meta.url);
const T3 = "mcp__t3-code__";
const MAX_TEXT = 4000;

export function substitute(prompt, world) {
  return prompt.replace(/\{\{(thread|link):(\w+)\}\}/g, (_, kind, key) => {
    const t = world.byKey[key];
    if (!t) throw new Error(`unknown thread key ${key}`);
    return kind === "thread" ? t.threadId : t.link;
  });
}

function makeRepo(cwd) {
  fs.cpSync(REPO_TEMPLATE, cwd, { recursive: true });
  const git = (...args) =>
    execFileSync("git", ["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", ...args], {
      cwd,
      stdio: "ignore",
      env: { ...process.env, GIT_AUTHOR_NAME: "Acme Dev", GIT_AUTHOR_EMAIL: "dev@acme.example", GIT_COMMITTER_NAME: "Acme Dev", GIT_COMMITTER_EMAIL: "dev@acme.example" },
    });
  git("init", "-q", "-b", "main");
  git("add", ".");
  git("commit", "-q", "-m", "chore: initial commit");
}

export function allowedTools(root) {
  return [
    `${T3}*`,
    "mcp__t3cm__*",
    "ToolSearch",
    `Read(/${root}/**)`,
    `Write(/${root}/**)`,
    `Edit(/${root}/**)`,
    "Glob",
    "Grep",
    "TodoWrite",
    "Skill",
    "Monitor",
    "TaskStop",
    "Bash(sleep:*)",
    "Bash(echo:*)",
    "Bash(ls:*)",
    "Bash(pwd)",
    "Bash(git status:*)",
    "Bash(git log:*)",
  ];
}

export function childEnv(configDir) {
  const env = {
    HOME: os.homedir(),
    PATH: `${path.dirname(process.execPath)}:/usr/local/bin:/usr/bin:/bin`,
    LANG: process.env.LANG ?? "C.UTF-8",
    TERM: "dumb",
    USER: os.userInfo().username,
    SHELL: "/bin/bash",
  };
  if (configDir) env.CLAUDE_CONFIG_DIR = configDir;
  for (const key of ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"]) if (process.env[key]) env[key] = process.env[key];
  return env;
}

export function claudeArgs({ prompt, mcpConfig, hostAppend, variant, model, effort, budgetUsd, root }) {
  const args = [
    "-p", prompt,
    "--output-format", "stream-json",
    "--verbose",
    "--model", model,
    "--effort", effort,
    "--thinking=adaptive",
    "--setting-sources", "project",
    "--strict-mcp-config",
    "--mcp-config", mcpConfig,
    "--permission-mode", "dontAsk",
    "--allowedTools", ...allowedTools(root),
    "--append-system-prompt", hostAppend,
    "--no-session-persistence",
    "--max-budget-usd", String(budgetUsd),
  ];
  const hidden = (variant.hiddenTools ?? []).map((t) => (t.startsWith("mcp__") ? t : `${T3}${t}`));
  if (hidden.length) args.push("--disallowedTools", ...hidden);
  if (variant.settings) args.push("--settings", JSON.stringify(variant.settings));
  return args;
}

function scrub(text, { cwd, base }) {
  return String(text).replaceAll(cwd, "<cwd>").replaceAll(base, "<work>").replaceAll(os.homedir(), "~");
}

function spawnClaude({ claude, args, cwd, env, transcript, timeoutSec }) {
  return new Promise((resolve) => {
    const out = fs.createWriteStream(transcript);
    const child = spawn(claude, args, { cwd, env, stdio: ["ignore", "pipe", "pipe"], detached: true });
    const lines = [];
    let buffer = "";
    let stderr = "";
    let timedOut = false;
    child.stdout.on("data", (chunk) => {
      out.write(chunk);
      buffer += chunk;
      const parts = buffer.split("\n");
      buffer = parts.pop();
      lines.push(...parts);
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    const timer = setTimeout(() => {
      timedOut = true;
      try {
        process.kill(-child.pid, "SIGKILL");
      } catch {
        child.kill("SIGKILL");
      }
    }, timeoutSec * 1000);
    child.on("close", (code) => {
      clearTimeout(timer);
      try {
        process.kill(-child.pid, "SIGKILL");
      } catch {}
      if (buffer) lines.push(buffer);
      out.end(() => resolve({ code, lines, stderr, timedOut }));
    });
  });
}

export async function runOne(opts) {
  const { task, variant, fixtures, model, effort, index, transcriptsDir, timeoutSec, budgetUsd, claude, configDir, workDir } = opts;
  const base = fs.mkdtempSync(path.join(workDir, "t3-routing-"));
  const cwd = path.join(base, "acme-web");
  makeRepo(cwd);
  const world = new World({ cwd });
  const start = { threads: [...world.threads.values()].map((t) => ({ ...t })) };
  const servers = new FakeServers({ world, variant, fixtures });
  const port = await servers.listen();
  const mcpConfig = path.join(base, "mcp.json");
  fs.writeFileSync(
    mcpConfig,
    JSON.stringify({
      mcpServers: {
        "t3-code": { type: "http", url: `http://127.0.0.1:${port}/t3-code/mcp` },
        t3cm: { type: "http", url: `http://127.0.0.1:${port}/t3cm/mcp` },
      },
    }),
  );
  if (variant.ruleText) {
    fs.mkdirSync(path.join(cwd, ".claude", "rules"), { recursive: true });
    fs.writeFileSync(path.join(cwd, ".claude", "rules", "t3cm-routing.md"), `${variant.ruleText.trim()}\n`);
  }
  const prompt = substitute(task.prompt, world);
  const args = claudeArgs({ prompt, mcpConfig, hostAppend: variant.hostAppend ?? fixtures.hostAppend, variant, model, effort, budgetUsd, root: base });
  const transcript = path.join(transcriptsDir, `${task.id}-${index}.jsonl`);
  const startedAt = new Date().toISOString();
  const t0 = Date.now();
  const proc = await spawnClaude({ claude, args, cwd, env: childEnv(configDir), transcript, timeoutSec });
  const localMs = Date.now() - t0;
  await servers.close();
  const record = { task: task.id, category: task.category, variant: variant.name, run: index, model, effort, startedAt, localMs };
  try {
    const parsed = parseStream(proc.lines);
    const servers_ = parsed.init?.mcp_servers ?? [];
    const notConnected = ["t3-code", "t3cm"].filter((n) => servers_.find((s) => s.name === n)?.status !== "connected");
    const hostOnly = new Set(fixtures.sessionTools.filter((t) => t.hostOnly).map((t) => t.name));
    const definitionChars = (name) => definitionSize(name, fixtures, variant);
    Object.assign(record, measure(parsed, { hostOnly, definitionChars }), grade(task, { world, start, parsed, log: servers.log }));
    record.claudeVersion = parsed.init?.claude_code_version ?? null;
    record.finalText = scrub(parsed.result?.result ?? "", { cwd, base }).slice(0, MAX_TEXT);
    record.stopReason = parsed.result?.subtype ?? null;
    record.serverCalls = servers.log.filter((l) => l.tool).map((l) => `${l.server}:${l.tool}${l.isError ? "!" : ""}`);
    record.t3cmOps = servers.log.filter((l) => l.op).map((l) => (l.op === "call" ? `${l.args.ns ?? l.args.qualified?.split(".")[0]}.${l.args.name ?? l.args.qualified?.split(".").slice(1).join(".")}` : l.op));
    const problems = [
      proc.timedOut && `timed out after ${timeoutSec}s`,
      !parsed.result && `no result event (exit ${proc.code}): ${scrub(proc.stderr, { cwd, base }).slice(-400)}`,
      notConnected.length && `MCP not connected: ${notConnected.join(", ")}`,
      parsed.result?.is_error && `result error: ${parsed.result.subtype}`,
    ].filter(Boolean);
    record.error = problems.length ? problems.join("; ") : null;
  } catch (e) {
    record.error = `parse failed: ${e.message}`;
  }
  fs.rmSync(base, { recursive: true, force: true });
  if (configDir) {
    const encoded = cwd.replace(/[^A-Za-z0-9-]/g, "-");
    if (encoded.endsWith(`${path.basename(base)}-acme-web`)) fs.rmSync(path.join(configDir, "projects", encoded), { recursive: true, force: true });
  }
  return record;
}

const sizes = new Map();
function definitionSize(name, fixtures, variant) {
  if (sizes.has(`${variant.name}:${name}`)) return sizes.get(`${variant.name}:${name}`);
  let size = null;
  if (name.startsWith(T3)) {
    const t = fixtures.sessionTools.find((x) => x.name === name.slice(T3.length));
    if (t) size = JSON.stringify({ name, description: t.description, input_schema: t.inputSchema }).length;
  } else if (name.startsWith("mcp__t3cm__")) {
    const t = t3cmTools(variant).find((x) => `mcp__t3cm__${x.name}` === name);
    if (t) size = JSON.stringify({ name, description: t.description, input_schema: t.inputSchema }).length;
  }
  sizes.set(`${variant.name}:${name}`, size);
  return size;
}
