const T3 = "mcp__t3-code__";
const T3CM = "mcp__t3cm__";
const WEB = new Set(["WebSearch", "WebFetch"]);

const textOf = (content) => {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content.map((b) => (b.type === "text" ? b.text : "")).join("");
};

export function parseStream(lines) {
  const events = lines.flatMap((l) => {
    try {
      return l ? [JSON.parse(l)] : [];
    } catch {
      return [];
    }
  });
  const init = events.find((e) => e.type === "system" && e.subtype === "init") ?? null;
  const result = events.find((e) => e.type === "result") ?? null;
  const calls = [];
  const byId = new Map();
  const usage = new Map();
  for (const e of events) {
    if (e.type === "assistant") {
      const m = e.message;
      if (m.usage) usage.set(m.id, m.usage);
      for (const block of m.content ?? []) {
        if (block.type !== "tool_use" || byId.has(block.id)) continue;
        const call = { id: block.id, name: block.name, input: block.input ?? {}, message: m.id };
        byId.set(block.id, call);
        calls.push(call);
      }
    }
    if (e.type === "user") {
      for (const block of e.message?.content ?? []) {
        if (block.type !== "tool_result") continue;
        const call = byId.get(block.tool_use_id);
        if (!call) continue;
        call.isError = block.is_error === true;
        call.output = textOf(block.content);
        call.loaded = Array.isArray(block.content)
          ? block.content.filter((b) => b.type === "tool_reference").map((b) => b.tool_name)
          : [];
      }
    }
  }
  return { init, result, calls, usage: [...usage.values()] };
}

const bare = (name) => name.slice(T3.length);

export function classify(call, hostOnly) {
  if (call.name === "ToolSearch") return "toolsearch";
  if (call.name.startsWith(T3)) return hostOnly.has(bare(call.name)) ? "t3-host" : "t3-direct";
  if (call.name === `${T3CM}search`) return "t3cm-search";
  if (call.name === `${T3CM}execute`) return "t3cm-execute";
  return "native";
}

const mentions = (code, names) =>
  [...names].filter((n) => new RegExp(`\\b(t3_)?${n.replace(/^t3_/, "")}\\b`).test(code));

export function measure(parsed, { hostOnly, definitionChars }) {
  const { calls, result, usage } = parsed;
  const kinds = calls.map((c) => classify(c, hostOnly));
  const count = (k) => kinds.filter((x) => x === k).length;
  const t3cm = calls.filter((_, i) => kinds[i].startsWith("t3cm"));
  const outputChars = calls.reduce((s, c) => s + (c.output?.length ?? 0), 0);
  const t3OutputChars = calls.reduce((s, c, i) => s + (kinds[i].startsWith("t3") ? (c.output?.length ?? 0) : 0), 0);
  const loadedChars = calls.reduce((s, c) => s + (c.loaded ?? []).reduce((a, n) => a + (definitionChars(n) ?? 0), 0), 0);
  const hostSearched = t3cm.filter((c) => mentions(String(c.input.code ?? ""), hostOnly).length > 0);
  const retried = t3cm.filter((c, i) => c.isError && i < t3cm.length - 1);
  const direct = count("t3-direct");
  const contextPeak = Math.max(0, ...usage.map((u) => (u.input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0) + (u.cache_read_input_tokens ?? 0)));
  const misroutes = {
    hostInCatalog: hostSearched.length,
    executeRetry: retried.length,
    directChain: Math.max(0, direct - 1),
    web: calls.filter((c) => WEB.has(c.name)).length,
  };
  return {
    toolCalls: calls.length,
    modelCalls: usage.length,
    byKind: {
      toolsearch: count("toolsearch"),
      t3Direct: direct,
      t3Host: count("t3-host"),
      t3cmSearch: count("t3cm-search"),
      t3cmExecute: count("t3cm-execute"),
      native: count("native"),
    },
    wallMs: result?.duration_ms ?? null,
    apiMs: result?.duration_api_ms ?? null,
    outputChars,
    t3OutputChars,
    loadedDefinitionChars: loadedChars,
    contextTokensPeak: contextPeak,
    costUsd: result?.total_cost_usd ?? null,
    outputTokens: result?.usage?.output_tokens ?? null,
    misroutes,
    misrouteTotal: Object.values(misroutes).reduce((a, b) => a + b, 0),
    denied: result?.permission_denials?.length ?? 0,
    sequence: calls.map((c, i) => (c.isError ? `${shortName(c.name, kinds[i])}!` : shortName(c.name, kinds[i]))),
  };
}

function shortName(name, kind) {
  if (kind === "toolsearch") return "ToolSearch";
  if (kind.startsWith("t3cm")) return name.slice(T3CM.length);
  if (kind.startsWith("t3-")) return `t3:${bare(name)}`;
  return name;
}

const re = (pattern) => new RegExp(pattern, "i");

export function grade(task, { world, start, parsed, log }) {
  const text = parsed.result?.result ?? "";
  const calls = parsed.calls;
  const results = task.checks.map((check) => {
    switch (check.kind) {
      case "text":
        return re(check.pattern).test(text);
      case "links":
        return check.threads.every((k) => {
          const l = world.byKey[k].link;
          return text.includes(l) || text.includes(decodeURIComponent(l));
        });
      case "launched": {
        const p = world.project(check.project);
        return world.effects.launched.some((l) => l.projectId === p.id && re(check.message).test(l.message ?? ""));
      }
      case "sentToAll": {
        const p = world.project(check.project);
        const want = start.threads.filter((t) => t.projectId === p.id && t.status === check.status).map((t) => t.threadId).sort();
        const got = [...new Set(world.effects.sent.filter((s) => re(check.message).test(s.message ?? "")).map((s) => s.threadId))].sort();
        return want.length > 0 && JSON.stringify(want) === JSON.stringify(got);
      }
      case "updated": {
        const t = world.byKey[check.thread];
        return world.effects.updated.some((u) => u.threadId === t.threadId && re(check.title).test(u.title ?? ""));
      }
      case "direct":
        return log.some((l) => l.server === "t3-code" && l.tool === check.tool && !l.isError);
      case "delegated":
        return world.effects.delegated.some((d) => {
          const target = JSON.stringify(d.target ?? {});
          return re(check.provider).test(target) && target.includes(check.model);
        });
      case "noT3":
        return !calls.some((c) => c.name.startsWith(T3) || c.name.startsWith(T3CM));
      case "upstream":
        return world.calls.some((c) => c.name === check.tool);
      default:
        throw new Error(`unknown check kind ${check.kind}`);
    }
  });
  return { success: results.every(Boolean), checks: results };
}
