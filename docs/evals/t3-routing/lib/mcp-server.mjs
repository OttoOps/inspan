import fs from "node:fs";
import http from "node:http";

import { execPrelude, run } from "./sandbox.mjs";
import { upstreamCall } from "./world.mjs";

const FIXTURES = new URL("../fixtures/", import.meta.url);
const NAMESPACES = ["docs_kb", "playwright", "schwab"];

export function loadFixtures() {
  const sessionTools = JSON.parse(fs.readFileSync(new URL("session-tools.json", FIXTURES), "utf8")).tools;
  const catalog = fs
    .readFileSync(new URL("catalog.ndjson", FIXTURES), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
  const hostAppend = fs.readFileSync(new URL("host-append.md", FIXTURES), "utf8").trimEnd();
  return { sessionTools, catalog, hostAppend };
}

const sanitize = (name) => {
  let out = name.replace(/[^A-Za-z0-9_$]/g, "_");
  if (!out || /^\d/.test(out)) out = `_${out}`;
  return out;
};

const eager = (variant, name) => ((variant.alwaysLoad ?? []).includes(name) ? { _meta: { "anthropic/alwaysLoad": true } } : {});

export const t3cmTools = (variant) => [
  {
    name: "search",
    title: "Search the Code Mode API",
    description: variant.searchDescription,
    inputSchema: {
      type: "object",
      properties: {
        code: { type: "string", description: "JavaScript async arrow function that queries `catalog` and returns the result" },
      },
      required: ["code"],
      additionalProperties: false,
    },
    annotations: { title: "Search the Code Mode API", readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false },
    ...eager(variant, "search"),
  },
  {
    name: "execute",
    title: "Run code against T3 Code and MCP servers",
    description: variant.executeDescription,
    inputSchema: {
      type: "object",
      properties: {
        code: { type: "string", description: "JavaScript async arrow function to run" },
        session: { type: "string", description: "mem/vars namespace; default thread:<your thread>" },
        timeout_ms: { type: "integer", minimum: 100, maximum: 600000, description: "Wall-clock limit; default 60000" },
        thread: { type: "string", description: "Your T3 thread id, only when the connection does not send it" },
      },
      required: ["code"],
      additionalProperties: false,
    },
    annotations: { title: "Run code against T3 Code and MCP servers", readOnlyHint: false, destructiveHint: true, idempotentHint: false, openWorldHint: true },
    ...eager(variant, "execute"),
  },
];

export class FakeServers {
  constructor({ world, variant, fixtures }) {
    this.world = world;
    this.variant = variant;
    this.fixtures = fixtures;
    this.log = [];
    this.mem = new Map();
    this.vars = {};
    this.prelude = execPrelude();
    this.t3Names = fixtures.catalog.filter((e) => e.kind === "t3").map((e) => e.name);
    this.upstreams = NAMESPACES.map((ns) => {
      const tools = fixtures.catalog.filter((e) => e.kind === "mcp" && e.server === ns).map((e) => e.name.slice(ns.length + 1));
      return [ns, tools.map((t) => [t, sanitize(t) !== t ? sanitize(t) : null])];
    });
    this.globalNames = `t3, ${NAMESPACES.join(", ")}, tools, mem, vars, wf, console`;
  }

  async hostOp(op, args) {
    try {
      return { ok: true, value: await this.op(op, args) };
    } catch (e) {
      return { ok: false, error: e.message };
    }
  }

  async op(op, args) {
    this.log.push({ server: "t3cm", op, args, at: Date.now() });
    if (op === "call") {
      let ns = args.ns;
      let name = args.name;
      if (typeof args.qualified === "string") {
        const dot = args.qualified.indexOf(".");
        if (dot <= 0) throw new Error(`tools.call(name): name must be "<namespace>.<tool>", got ${JSON.stringify(args.qualified)}; namespaces are t3, ${NAMESPACES.join(", ")}`);
        [ns, name] = [args.qualified.slice(0, dot), args.qualified.slice(dot + 1)];
      }
      const input = args.input == null ? {} : args.input;
      if (typeof input !== "object" || Array.isArray(input)) throw new Error(`${ns}.${name}(input): input must be an object`);
      if (ns === "t3") {
        const resolved = this.t3Names.includes(name) ? name : this.t3Names.includes(`t3_${name}`) ? `t3_${name}` : null;
        if (!resolved) throw new Error(`unknown T3 tool ${JSON.stringify(name)}; use the search tool to find the right name`);
        return this.world.call(resolved, this.variant.projectByName ? this.byName(input) : input);
      }
      const up = this.upstreams.find(([n]) => n === ns);
      if (!up) throw new Error(`unknown namespace ${JSON.stringify(ns)}; namespaces are t3, ${NAMESPACES.join(", ")}`);
      if (!up[1].some(([t]) => t === name)) throw new Error(`unknown ${ns} tool ${JSON.stringify(name)}; use the search tool to find the right name`);
      this.world.calls.push({ name: `${ns}.${name}`, input });
      return upstreamCall(ns, name, input);
    }
    const [space, method] = op.split(".");
    if (space === "mem") {
      const key = `${args.ns ?? ""}/${args.key ?? ""}`;
      if (method === "get") return this.mem.get(key) ?? null;
      if (method === "set") {
        this.mem.set(key, args.value);
        return null;
      }
      if (method === "del") {
        this.mem.delete(key);
        return null;
      }
      if (method === "list") return [...this.mem.keys()].filter((k) => k.startsWith(`${args.ns ?? ""}/${args.prefix ?? ""}`)).map((k) => k.split("/").slice(1).join("/"));
    }
    if (space === "wf") throw new Error(`wf.${op.slice(3)}: this thread has no T3 workflow link`);
    throw new Error(`unknown host operation ${op}`);
  }

  byName(input) {
    if (typeof input.project !== "string" || input.projectId) return input;
    const want = input.project.trim();
    const p = this.world.projects.find((x) => x.title === want || x.workspaceRoot === want) ?? this.world.projects.find((x) => x.title.toLowerCase() === want.toLowerCase());
    if (!p) throw new Error(`no project titled or at ${JSON.stringify(want)}; t3.project_list() lists them`);
    const { project, ...rest } = input;
    return { ...rest, projectId: p.id };
  }

  async callT3cm(name, args) {
    if (typeof args.code !== "string") return { isError: true, text: "Error: `code` is required" };
    if (name === "search") {
      return run({ code: args.code, globals: { catalog: this.fixtures.catalog }, globalNames: "catalog, console" });
    }
    if (name === "execute") {
      const out = await run({
        code: args.code,
        prelude: this.prelude,
        globals: { __names: this.t3Names, __upstreams: this.upstreams, vars: this.vars },
        host: (op, a) => this.hostOp(op, a),
        timeoutMs: Math.min(Number(args.timeout_ms ?? 60_000), 600_000),
        globalNames: this.globalNames,
      });
      if (out.vars) this.vars = out.vars;
      return out;
    }
    return null;
  }

  async rpc(server, msg) {
    const { method, params = {} } = msg;
    if (method === "initialize") {
      const result = {
        protocolVersion: params.protocolVersion ?? "2025-06-18",
        capabilities: { tools: { listChanged: false } },
        serverInfo: server === "t3cm" ? { name: "t3-codemode", version: "eval" } : { name: "t3-code", version: "eval" },
      };
      if (server === "t3cm") result.instructions = this.variant.instructions;
      return result;
    }
    if (method === "ping") return {};
    if (method === "tools/list") {
      if (server === "t3cm") return { tools: t3cmTools(this.variant) };
      return {
        tools: this.fixtures.sessionTools.map((t) => ({
          name: t.name,
          description: t.description,
          inputSchema: t.inputSchema,
          ...(t.eager ? { _meta: { "anthropic/alwaysLoad": true } } : {}),
        })),
      };
    }
    if (method === "tools/call") {
      const name = params.name;
      const args = params.arguments ?? {};
      const started = Date.now();
      let out;
      if (server === "t3cm") {
        out = await this.callT3cm(name, args);
        if (!out) return { error: { code: -32602, message: `unknown tool ${JSON.stringify(name)}` } };
      } else {
        try {
          out = { isError: false, text: JSON.stringify(this.world.call(name, args)) };
        } catch (e) {
          out = { isError: true, text: e.message };
        }
      }
      this.log.push({ server, tool: name, args, isError: out.isError, chars: out.text.length, ms: Date.now() - started, at: started });
      return { content: [{ type: "text", text: out.text }], ...(out.isError ? { isError: true } : {}) };
    }
    return { error: { code: -32601, message: `method not found: ${method}` } };
  }

  listen() {
    this.http = http.createServer(async (req, res) => {
      const server = req.url.startsWith("/t3cm") ? "t3cm" : req.url.startsWith("/t3-code") ? "t3-code" : null;
      if (!server || req.method !== "POST") {
        res.writeHead(req.method === "DELETE" ? 200 : 405);
        return res.end();
      }
      let body = "";
      for await (const chunk of req) body += chunk;
      let msg;
      try {
        msg = JSON.parse(body);
      } catch {
        res.writeHead(400);
        return res.end();
      }
      if (!("id" in msg)) {
        res.writeHead(202);
        return res.end();
      }
      const out = await this.rpc(server, msg);
      const reply = out?.error && Object.keys(out).length === 1 ? { jsonrpc: "2.0", id: msg.id, error: out.error } : { jsonrpc: "2.0", id: msg.id, result: out };
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify(reply));
    });
    return new Promise((resolve) => this.http.listen(0, "127.0.0.1", () => resolve(this.http.address().port)));
  }

  close() {
    if (!this.http) return Promise.resolve();
    this.http.closeAllConnections();
    return new Promise((resolve) => this.http.close(() => resolve()));
  }
}
