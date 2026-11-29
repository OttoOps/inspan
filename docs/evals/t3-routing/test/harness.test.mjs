import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";

import { hostAppend, pickSession, privacyFindings } from "../lib/capture.mjs";
import { changedInputs, fingerprints } from "../lib/inputs.mjs";
import { FakeServers, loadFixtures, t3cmTools } from "../lib/mcp-server.mjs";
import { grade, measure, parseStream } from "../lib/metrics.mjs";
import { compare, leaderboard, markdown, staticCost, summarize } from "../lib/report.mjs";
import { prepare, render } from "../lib/sandbox.mjs";
import { claudeArgs, substitute } from "../lib/session.mjs";
import { World } from "../lib/world.mjs";

process.removeAllListeners("warning");

const variant = JSON.parse(fs.readFileSync(new URL("../variants/baseline.json", import.meta.url), "utf8"));
const fixtures = loadFixtures();
const servers = () => new FakeServers({ world: new World({ cwd: "/home/user/src/acme/acme-web" }), variant, fixtures });
const execute = async (s, code) => s.callT3cm("execute", { code });

test("execute chains T3 calls in one run and returns only the result", async () => {
  const s = servers();
  const out = await execute(
    s,
    `async () => {
      const { projects } = await t3.project_list({ limit: 100 });
      const p = projects.find((x) => x.title === "ledger-api");
      return (await t3.thread_launch({ projectId: p.id, title: "Dry run", message: "Run the migration dry-run" })).link;
    }`,
  );
  assert.equal(out.isError, false);
  assert.match(JSON.parse(out.text).result, /^https:\/\/app\.t3\.codes\/threads\//);
  assert.equal(s.world.effects.launched[0].projectId, s.world.project("ledger-api").id);
});

test("execute refuses host-only tools the way t3cm does", async () => {
  const s = servers();
  assert.equal((await execute(s, "async () => t3.delegate_task({})")).text, "Error: TypeError: not a function");
  assert.match((await execute(s, 'async () => t3.call("delegate_task", {})')).text, /^Error: unknown T3 tool "delegate_task"/);
  assert.match((await execute(s, "async () => nope.x()")).text, /Available globals: t3, docs_kb, playwright, schwab/);
});

test("execute strips TypeScript, returns a last expression and keeps logs", async () => {
  const s = servers();
  assert.equal((await execute(s, "const x: number = 2; x * 3")).text, '{"result":6}');
  assert.equal((await execute(s, 'async () => { console.warn("w"); return 1 }')).text, '{"result":1,"logs":["[warn] w"]}');
});

test("execute runs the function forms t3cm accepts", async () => {
  const s = servers();
  assert.equal((await execute(s, "async () => {\n  const x = 1;\n  return x + 1;\n};")).text, '{"result":2}');
  assert.equal((await execute(s, "// count projects\nasync () => (await t3.project_list({ limit: 100 })).projects.length")).text, '{"result":30}');
  assert.equal((await execute(s, "(async () => { return 3; })()")).text, '{"result":3}');
  assert.equal((await execute(s, "async () => 1;")).text, '{"result":1}');
});

test("world results follow the catalog signatures", async () => {
  const s = servers();
  const p = JSON.parse((await execute(s, `async () => t3.project_read({ projectId: (await t3.project_list({})).projects[1].id })`)).text).result;
  assert.equal(p.title, "ledger-api");
  const u = s.world.call("t3_thread_update", { action: "rename", title: "Renamed" });
  assert.equal(u.threadId, s.world.byKey.current.threadId);
  assert.equal(u.title, "Renamed");
  const caps = s.world.call("orchestrator_capabilities", {});
  assert.equal(caps.providers.find((x) => x.providerInstanceId === "codex").models[0].id, "gpt-6.1-sol");
});

test("submitted code cannot reach the host realm", async () => {
  const s = servers();
  for (const code of [
    'async () => globalThis.constructor.constructor("return typeof process")()',
    'async () => console.log.constructor("return typeof process")()',
    'async () => { try { await t3.call("nope", 1); } catch (e) { return e.constructor.constructor("return typeof process")(); } }',
  ]) {
    assert.match((await execute(s, code)).text, /^Error: EvalError/, code);
  }
  assert.match((await s.callT3cm("search", { code: 'async () => globalThis.constructor.constructor("return typeof process")()' })).text, /^Error: EvalError/);
});

test("capture takes t3cm's text from one complete session", () => {
  const full = { at: 1, deferred: ["a"], append: "old append", instructions: "old", searchDef: { description: "s1" }, executeDef: { description: "e1" } };
  const partial = { at: 2, deferred: ["a"], append: "new append", instructions: "new", searchDef: { description: "s2" }, executeDef: null };
  assert.equal(pickSession([partial, full]).instructions, "old");
  assert.equal(pickSession([partial]), null);
});

test("a rerun refuses an output folder made from other inputs", () => {
  const base = { variant: "baseline", model: "m", effort: "e", inputs: fingerprints({ variant, tasksText: "[]", fixturesDir: new URL("../fixtures/", import.meta.url).pathname }) };
  assert.deepEqual(changedInputs(base, base), []);
  const edited = { ...base, inputs: { ...base.inputs, variant: fingerprints({ variant: { ...variant, instructions: "x" }, tasksText: "[]", fixturesDir: new URL("../fixtures/", import.meta.url).pathname }).variant } };
  assert.deepEqual(changedInputs(base, edited), ["variant inputs"]);
  assert.deepEqual(changedInputs({ variant: "baseline", model: "m", effort: "e" }, base), ["variant inputs", "tasks inputs", "fixtures inputs"]);
});

test("execute reaches the schwab upstream", async () => {
  const s = servers();
  const out = JSON.parse((await execute(s, 'async () => schwab.get_quotes({ symbols: ["AAPL"] })')).text);
  assert.equal(out.result.result.AAPL.lastPrice, 231.47);
  assert.ok(s.world.calls.some((c) => c.name === "schwab.get_quotes"));
});

test("search runs against the captured catalog", async () => {
  const out = await servers().callT3cm("search", { code: 'async () => catalog.filter((t) => t.name === "t3_thread_launch").length' });
  assert.equal(out.text, '{"result":1}');
});

test("output over the cap is cut with t3cm's marker", () => {
  const text = render("x".repeat(30_000), []);
  assert.ok(text.length <= 24_000);
  assert.match(text, /--- TRUNCATED ---/);
});

test("prepare keeps a function and wraps statements", () => {
  assert.equal(prepare("async () => 1"), "async () => 1");
  assert.match(prepare("const a = 1;\na + 1"), /return \(a \+ 1\)/);
});

test("the t3-code server lists the session tools and marks eager ones", async () => {
  const s = servers();
  const { tools } = await s.rpc("t3-code", { method: "tools/list" });
  assert.equal(tools.length, fixtures.sessionTools.length);
  assert.ok(tools.find((t) => t.name === "send_to_user")._meta["anthropic/alwaysLoad"]);
  const init = await s.rpc("t3cm", { method: "initialize", params: {} });
  assert.equal(init.instructions, variant.instructions);
});

test("world answers a filtered thread list with real-sized records", () => {
  const w = new World();
  const failed = w.call("t3_thread_list", { allProjects: true, statuses: ["failed"] });
  assert.equal(failed.total, 3);
  assert.ok(JSON.stringify(w.call("t3_project_list", {})).length > 15_000);
});

const stream = (calls, text) => {
  const lines = [{ type: "system", subtype: "init", mcp_servers: [{ name: "t3-code", status: "connected" }, { name: "t3cm", status: "connected" }] }];
  calls.forEach(([name, input, output, isError], i) => {
    lines.push({ type: "assistant", message: { id: `m${i}`, content: [{ type: "tool_use", id: `t${i}`, name, input }], usage: { input_tokens: 10, cache_read_input_tokens: 100 * (i + 1) } } });
    lines.push({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: `t${i}`, content: [{ type: "text", text: output }], is_error: isError }] } });
  });
  lines.push({ type: "assistant", message: { id: "final", content: [{ type: "text", text }], usage: { input_tokens: 10 } } });
  lines.push({ type: "result", subtype: "success", result: text, duration_ms: 1234, total_cost_usd: 0.1, permission_denials: [] });
  return lines.map((l) => JSON.stringify(l));
};

test("measure counts round trips, output and misroutes", () => {
  const hostOnly = new Set(fixtures.sessionTools.filter((t) => t.hostOnly).map((t) => t.name));
  const parsed = parseStream(
    stream(
      [
        ["ToolSearch", { query: "select:mcp__t3-code__t3_thread_read" }, "", false],
        ["mcp__t3-code__t3_thread_read", { threadId: "a" }, "x".repeat(100), false],
        ["mcp__t3-code__t3_thread_read", { threadId: "b" }, "y".repeat(50), false],
        ["mcp__t3cm__search", { code: "async () => catalog.find(t => t.name === 't3_background_wait')" }, "{}", false],
        ["mcp__t3cm__execute", { code: "async () => t3.nope()" }, "Error: TypeError: not a function", true],
        ["mcp__t3cm__execute", { code: "async () => 1" }, '{"result":1}', false],
      ],
      "done",
    ),
  );
  const m = measure(parsed, { hostOnly, definitionChars: () => 0 });
  assert.equal(m.toolCalls, 6);
  assert.equal(m.modelCalls, 7);
  assert.equal(m.byKind.t3Direct, 2);
  assert.equal(m.misroutes.directChain, 1);
  assert.equal(m.misroutes.hostInCatalog, 1);
  assert.equal(m.misroutes.executeRetry, 1);
  assert.equal(m.wallMs, 1234);
  assert.ok(m.sequence.includes("execute!"));
});

test("grade reads world effects and the final text", () => {
  const w = new World();
  const tasks = JSON.parse(fs.readFileSync(new URL("../tasks.json", import.meta.url), "utf8"));
  const start = { threads: [...w.threads.values()].map((t) => ({ ...t })) };
  const failed = tasks.find((t) => t.id === "failed-links");
  const links = ["fail1", "fail2", "fail3"].map((k) => w.byKey[k].link).join("\n");
  assert.equal(grade(failed, { world: w, start, parsed: parseStream(stream([], links)), log: [] }).success, true);
  const idle = tasks.find((t) => t.id === "message-idle");
  for (const t of start.threads.filter((x) => x.projectId === w.project("ledger-api").id && x.status === "idle")) {
    w.call("t3_thread_send", { threadId: t.threadId, message: "Please rebase on main and rerun the tests." });
  }
  assert.equal(grade(idle, { world: w, start, parsed: parseStream(stream([], "ok")), log: [] }).success, true);
  assert.equal(grade(tasks.find((t) => t.id === "rust-thread"), { world: w, start, parsed: parseStream(stream([["mcp__t3cm__search", { code: "" }, "", false]], "spawn join")), log: [] }).success, false);
});

test("every prompt resolves its thread keys", () => {
  const w = new World();
  for (const t of JSON.parse(fs.readFileSync(new URL("../tasks.json", import.meta.url), "utf8"))) assert.doesNotThrow(() => substitute(t.prompt, w));
});

test("a variant's levers reach the claude command line", () => {
  const args = claudeArgs({ prompt: "p", mcpConfig: "m.json", hostAppend: "h", variant: { ...variant, hiddenTools: ["t3_thread_list"], settings: { a: 1 } }, model: "m", effort: "e", budgetUsd: 1, root: "/w" });
  assert.deepEqual(args.slice(args.indexOf("--disallowedTools"), args.indexOf("--disallowedTools") + 2), ["--disallowedTools", "mcp__t3-code__t3_thread_list"]);
  assert.equal(args[args.indexOf("--settings") + 1], '{"a":1}');
  assert.ok(args.includes("Read(//w/**)"));
});

test("summaries carry static cost and per-category rows", () => {
  const rec = { task: "a", category: "multi", variant: "baseline", toolCalls: 3, modelCalls: 4, wallMs: 2000, outputChars: 10, t3OutputChars: 10, loadedDefinitionChars: 5, contextTokensPeak: 100, costUsd: 0.2, success: true, misroutes: { directChain: 1 }, misrouteTotal: 1, denied: 0, sequence: ["x"], error: null };
  const s = summarize([rec, { ...rec, toolCalls: 5 }], { variant, meta: {} });
  assert.equal(s.byCategory.multi.toolCalls, 4);
  assert.equal(s.static.total, staticCost(variant).total);
  assert.match(markdown(s), /\| multi \| 2\/2 \|/);
});

test("compare reads misroutes per run and shows errored sessions", () => {
  const rec = { task: "a", category: "multi", variant: "baseline", toolCalls: 3, modelCalls: 4, wallMs: 2000, outputChars: 10, t3OutputChars: 10, loadedDefinitionChars: 5, contextTokensPeak: 100, costUsd: 0.2, success: true, misroutes: { directChain: 1 }, misrouteTotal: 1, denied: 0, sequence: ["x"], error: null };
  const base = summarize([rec, rec, rec], { variant });
  const cand = summarize([rec, rec, rec, rec, { ...rec, error: "boom" }], { variant: { ...variant, name: "cand" } });
  const text = compare(base, cand);
  assert.doesNotMatch(text, /more misroutes/);
  assert.match(text, /3\/3 -> 4\/4 \(\+1 errored\)/);
  assert.match(text, /more errors/);
  assert.match(text, /1\.00 -> 1\.00 \(total 3 -> 4\)/);
  const fewer = summarize([rec, { ...rec, misroutes: {}, misrouteTotal: 0 }], { variant });
  assert.match(compare(fewer, base), /more misroutes/);
  assert.equal(leaderboard([base, cand]).split("\n").filter((l) => l.startsWith("| baseline") || l.startsWith("| cand")).length, 2);
});

test("a variant can load t3cm's tools up front and resolve projects by name", async () => {
  const tools = t3cmTools({ ...variant, alwaysLoad: ["execute"] });
  assert.equal(tools.find((t) => t.name === "execute")._meta["anthropic/alwaysLoad"], true);
  assert.equal(tools.find((t) => t.name === "search")._meta, undefined);
  const world = new World({ cwd: "/home/user/src/acme/acme-web" });
  const s = new FakeServers({ world, variant: { ...variant, projectByName: true }, fixtures });
  const out = await execute(s, `async () => (await t3.thread_launch({ project: "ledger-api", title: "x", message: "go" })).projectId`);
  assert.equal(JSON.parse(out.text).result, world.project("ledger-api").id);
  const miss = await execute(s, `async () => t3.thread_launch({ project: "nope", title: "x" })`);
  assert.equal(miss.isError, true);
  assert.match(miss.text, /no project titled or at "nope"/);
  const plain = await execute(servers(), `async () => (await t3.thread_launch({ project: "ledger-api", title: "x" })).projectId`);
  assert.equal(JSON.parse(plain.text).result, world.project("acme-web").id);
});

test("captured fixtures hold no private paths or addresses", () => {
  for (const f of ["fixtures/session-tools.json", "fixtures/catalog.ndjson", "fixtures/host-append.md", "variants/baseline.json"]) {
    const text = fs.readFileSync(new URL(`../${f}`, import.meta.url), "utf8");
    assert.deepEqual(privacyFindings(text, []), [], f);
  }
  assert.equal(hostAppend("x <runtime_info>a</runtime_info>\n\n## T3 Code orchestration\n\nb\n\n### Text the user must read mid-turn\n\nc\n\nnot T3"), "<runtime_info>a</runtime_info>\n\n## T3 Code orchestration\n\nb\n\n### Text the user must read mid-turn\n\nc");
});
