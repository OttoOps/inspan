#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";

import { capture } from "./lib/capture.mjs";
import { loadFixtures } from "./lib/mcp-server.mjs";
import { compare, leaderboard, markdown, staticCost, summarize } from "./lib/report.mjs";
import { changedInputs, fingerprints } from "./lib/inputs.mjs";
import { runOne, substitute } from "./lib/session.mjs";
import { World } from "./lib/world.mjs";

process.removeAllListeners("warning");
process.on("warning", (w) => {
  if (w.name !== "ExperimentalWarning") console.warn(w);
});

const HERE = path.dirname(new URL(import.meta.url).pathname);
const USAGE = `Usage: node run.mjs <command> [options]

  run        Run tasks as fresh Claude Code sessions and write results to --out.
               --variant <file>     (variants/baseline.json)  --tasks <file> (tasks.json)
               --task <id>...       --category <name>...      --runs <n> (3)
               --model <id> (claude-opus-5-5)  --effort <level> (xhigh)
               --concurrency <n> (3)  --timeout <s> (600)  --budget <usd per run> (3)
               --out <dir> (results/<variant>)  --claude <path>  --config-dir <dir>
               --work <dir> (system temp)
             A rerun into the same --out skips the (task, run) pairs it already has.
  summarize  <out dir>               Rewrite summary.md and summary.json from results.jsonl.
  compare    <base dir> <cand dir>   Print the per-category and per-task deltas.
  leaderboard <dir>...               Print one row per results folder, for a hill climb's table.
  static     [--variant <file>]      Print a variant's static cost.
  check      Validate tasks, variant and fixtures without calling a model.
  capture    Refresh fixtures/ and variants/baseline.json from a live T3 Code session.
               --transcripts <dir> (Claude Code projects dir)  --days <n> (7)
`;

const readJson = (file) => JSON.parse(fs.readFileSync(file, "utf8"));
const readRecords = (dir) => {
  const file = path.join(dir, "results.jsonl");
  return fs.existsSync(file) ? fs.readFileSync(file, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l)) : [];
};

function loadVariant(file) {
  const v = readJson(file);
  for (const key of ["name", "instructions", "searchDescription", "executeDescription"]) {
    if (typeof v[key] !== "string" || !v[key]) throw new Error(`${file}: ${key} must be a non-empty string`);
  }
  return v;
}

function writeSummary(dir, variant) {
  const records = readRecords(dir);
  const meta = readJson(path.join(dir, "meta.json"));
  const summary = summarize(records, { variant, meta });
  fs.writeFileSync(path.join(dir, "summary.json"), `${JSON.stringify(summary, null, 1)}\n`);
  fs.writeFileSync(path.join(dir, "summary.md"), markdown(summary));
  return summary;
}

function check(tasks, variant, fixtures) {
  const world = new World({ cwd: "/home/user/src/acme/acme-web" });
  const kinds = new Set(["text", "links", "launched", "sentToAll", "updated", "direct", "delegated", "noT3", "upstream"]);
  const problems = [];
  const ids = new Set();
  for (const t of tasks) {
    if (ids.has(t.id)) problems.push(`duplicate task ${t.id}`);
    ids.add(t.id);
    try {
      substitute(t.prompt, world);
    } catch (e) {
      problems.push(`${t.id}: ${e.message}`);
    }
    for (const c of t.checks) if (!kinds.has(c.kind)) problems.push(`${t.id}: unknown check ${c.kind}`);
  }
  const cats = new Set(tasks.map((t) => t.category));
  for (const c of ["multi", "single", "host", "none", "upstream"]) if (!cats.has(c)) problems.push(`no task in category ${c}`);
  if (tasks.filter((t) => t.category === "multi").length < 4) problems.push("fewer than 4 multi-call tasks");
  const names = new Set(fixtures.sessionTools.map((t) => t.name));
  for (const t of variant.hiddenTools ?? []) if (!names.has(t.replace(/^mcp__t3-code__/, ""))) problems.push(`hidden tool ${t} is not a T3 session tool`);
  return problems;
}

async function run(values) {
  const variantFile = path.resolve(values.variant ?? path.join(HERE, "variants/baseline.json"));
  const variant = loadVariant(variantFile);
  const fixtures = loadFixtures();
  const tasksText = fs.readFileSync(path.resolve(values.tasks ?? path.join(HERE, "tasks.json")), "utf8");
  let tasks = JSON.parse(tasksText);
  const problems = check(tasks, variant, fixtures);
  if (problems.length) throw new Error(problems.join("\n"));
  if (values.task?.length) tasks = tasks.filter((t) => values.task.includes(t.id));
  if (values.category?.length) tasks = tasks.filter((t) => values.category.includes(t.category));
  if (!tasks.length) throw new Error("no task matches --task/--category");
  const out = path.resolve(values.out ?? path.join(HERE, "results", variant.name));
  const transcriptsDir = path.join(out, "transcripts");
  const runs = Number(values.runs ?? 3);
  const claude = values.claude ?? execFileSync("bash", ["-lc", "command -v claude"], { encoding: "utf8" }).trim();
  const configDir = values["config-dir"] ?? process.env.CLAUDE_CONFIG_DIR ?? null;
  const model = values.model ?? "claude-opus-5-5";
  const effort = values.effort ?? "xhigh";
  const version = execFileSync(claude, ["--version"], { encoding: "utf8" }).trim();
  const metaFile = path.join(out, "meta.json");
  const inputs = fingerprints({ variant, tasksText, fixturesDir: path.join(HERE, "fixtures") });
  const meta = { variant: variant.name, variantFile: path.relative(HERE, variantFile), model, effort, claudeVersion: version, date: new Date().toISOString().slice(0, 10), inputs };
  if (fs.existsSync(metaFile)) {
    const changed = changedInputs(readJson(metaFile), meta);
    if (changed.length) throw new Error(`${out} holds a run with other ${changed.join(", ")}; use another --out`);
  }
  fs.mkdirSync(transcriptsDir, { recursive: true });
  fs.writeFileSync(metaFile, `${JSON.stringify(meta, null, 1)}\n`);
  const done = new Set(readRecords(out).filter((r) => !r.error).map((r) => `${r.task}#${r.run}`));
  const queue = tasks.flatMap((task) => Array.from({ length: runs }, (_, i) => ({ task, index: i + 1 }))).filter((j) => !done.has(`${j.task.id}#${j.index}`));
  const resultsFile = path.join(out, "results.jsonl");
  if (fs.existsSync(resultsFile)) {
    const kept = readRecords(out).filter((r) => !r.error);
    fs.writeFileSync(resultsFile, kept.map((r) => `${JSON.stringify(r)}\n`).join(""));
  }
  console.log(`${queue.length} sessions to run (${done.size} already done) -> ${out}`);
  const workDir = path.resolve(values.work ?? os.tmpdir());
  let next = 0;
  let spent = 0;
  const worker = async () => {
    while (next < queue.length) {
      const job = queue[next++];
      const record = await runOne({
        task: job.task,
        variant,
        fixtures,
        model,
        effort,
        index: job.index,
        transcriptsDir,
        timeoutSec: Number(values.timeout ?? 600),
        budgetUsd: Number(values.budget ?? 3),
        claude,
        configDir,
        workDir,
      });
      spent += record.costUsd ?? 0;
      fs.appendFileSync(resultsFile, `${JSON.stringify(record)}\n`);
      const status = record.error ? `ERROR ${record.error}` : record.success ? "pass" : `fail ${JSON.stringify(record.checks)}`;
      console.log(`${job.task.id}#${job.index}: ${status}, ${record.toolCalls ?? "?"} calls, ${((record.wallMs ?? 0) / 1000).toFixed(1)}s, $${(record.costUsd ?? 0).toFixed(3)} [${(record.sequence ?? []).join(" > ")}] (spent $${spent.toFixed(2)})`);
    }
  };
  await Promise.all(Array.from({ length: Number(values.concurrency ?? 3) }, worker));
  const summary = writeSummary(out, variant);
  console.log(`\nDone: ${summary.overall.success}/${summary.overall.runs - summary.overall.errored} passed, ${summary.overall.errored} errored, $${summary.totalCostUsd.toFixed(2)} total. See ${path.join(out, "summary.md")}`);
}

async function main() {
  const [command, ...rest] = process.argv.slice(2);
  const { values, positionals } = parseArgs({
    args: rest,
    allowPositionals: true,
    options: {
      variant: { type: "string" },
      tasks: { type: "string" },
      task: { type: "string", multiple: true },
      category: { type: "string", multiple: true },
      runs: { type: "string" },
      model: { type: "string" },
      effort: { type: "string" },
      concurrency: { type: "string" },
      timeout: { type: "string" },
      budget: { type: "string" },
      out: { type: "string" },
      claude: { type: "string" },
      "config-dir": { type: "string" },
      work: { type: "string" },
      transcripts: { type: "string" },
      days: { type: "string" },
    },
  });
  if (command === "run") return run(values);
  if (command === "summarize") {
    const dir = path.resolve(positionals[0]);
    const meta = readJson(path.join(dir, "meta.json"));
    const summary = writeSummary(dir, loadVariant(path.join(HERE, meta.variantFile)));
    return console.log(markdown(summary));
  }
  if (command === "compare") {
    const [a, b] = positionals.map((d) => readJson(path.join(path.resolve(d), "summary.json")));
    return console.log(compare(a, b));
  }
  if (command === "leaderboard") {
    return console.log(leaderboard(positionals.map((d) => readJson(path.join(path.resolve(d), "summary.json")))));
  }
  if (command === "static") {
    return console.log(JSON.stringify(staticCost(loadVariant(path.resolve(values.variant ?? path.join(HERE, "variants/baseline.json")))), null, 1));
  }
  if (command === "check") {
    const variant = loadVariant(path.resolve(values.variant ?? path.join(HERE, "variants/baseline.json")));
    const problems = check(readJson(path.resolve(values.tasks ?? path.join(HERE, "tasks.json"))), variant, loadFixtures());
    if (problems.length) {
      console.error(problems.join("\n"));
      process.exit(1);
    }
    return console.log("ok");
  }
  if (command === "capture") {
    const root = values.transcripts ?? path.join(process.env.CLAUDE_CONFIG_DIR ?? path.join(os.homedir(), ".claude"), "projects");
    return console.log(JSON.stringify(await capture({ dir: HERE, transcripts: root, days: Number(values.days ?? 7) })));
  }
  console.log(USAGE);
  process.exit(command ? 1 : 0);
}

main().catch((e) => {
  console.error(e.message);
  process.exit(1);
});
