export const CATEGORIES = ["multi", "single", "host", "none", "upstream"];
const MISROUTES = ["hostInCatalog", "executeRetry", "directChain", "web"];

const mean = (xs) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : null);
const sd = (xs) => {
  const m = mean(xs);
  return xs.length > 1 ? Math.sqrt(xs.reduce((a, b) => a + (b - m) ** 2, 0) / (xs.length - 1)) : 0;
};
const fmt = (x, digits = 1) => (x == null ? "-" : Number(x).toFixed(digits));
const sum = (xs) => xs.reduce((a, b) => a + b, 0);

export function staticCost(variant) {
  const parts = {
    instructions: variant.instructions?.length ?? 0,
    searchDescription: variant.searchDescription?.length ?? 0,
    executeDescription: variant.executeDescription?.length ?? 0,
    ruleText: variant.ruleText?.length ?? 0,
  };
  return { ...parts, total: sum(Object.values(parts)), hiddenTools: (variant.hiddenTools ?? []).length };
}

function stats(records) {
  const ok = records.filter((r) => !r.error);
  const pick = (k) => ok.map((r) => r[k]).filter((x) => x != null);
  return {
    runs: records.length,
    errored: records.length - ok.length,
    success: ok.filter((r) => r.success).length,
    successRate: ok.length ? ok.filter((r) => r.success).length / ok.length : null,
    toolCalls: mean(pick("toolCalls")),
    toolCallsSd: sd(pick("toolCalls")),
    toolCallsMin: ok.length ? Math.min(...pick("toolCalls")) : null,
    toolCallsMax: ok.length ? Math.max(...pick("toolCalls")) : null,
    modelCalls: mean(pick("modelCalls")),
    wallS: mean(pick("wallMs").map((x) => x / 1000)),
    wallSd: sd(pick("wallMs").map((x) => x / 1000)),
    outputChars: mean(pick("outputChars")),
    t3OutputChars: mean(pick("t3OutputChars")),
    loadedDefinitionChars: mean(pick("loadedDefinitionChars")),
    contextTokensPeak: mean(pick("contextTokensPeak")),
    costUsd: mean(pick("costUsd")),
    misroutes: Object.fromEntries(MISROUTES.map((m) => [m, sum(ok.map((r) => r.misroutes?.[m] ?? 0))])),
    misrouteTotal: sum(ok.map((r) => r.misrouteTotal ?? 0)),
    denied: sum(ok.map((r) => r.denied ?? 0)),
  };
}

export function summarize(records, { variant, meta = {} } = {}) {
  const tasks = [...new Set(records.map((r) => r.task))];
  const byTask = Object.fromEntries(
    tasks.map((t) => {
      const rs = records.filter((r) => r.task === t);
      return [t, { category: rs[0].category, ...stats(rs), sequences: rs.filter((r) => !r.error).map((r) => r.sequence.join(" > ")) }];
    }),
  );
  const byCategory = Object.fromEntries(
    CATEGORIES.filter((c) => records.some((r) => r.category === c)).map((c) => [c, stats(records.filter((r) => r.category === c))]),
  );
  const totalCost = sum(records.map((r) => r.costUsd ?? 0));
  return { meta, variant: variant?.name ?? records[0]?.variant, static: variant ? staticCost(variant) : null, totalCostUsd: totalCost, overall: stats(records), byCategory, byTask };
}

const row = (cells) => `| ${cells.join(" | ")} |`;

export function markdown(summary) {
  const out = [];
  const m = summary.meta;
  out.push(`# T3 routing eval: ${summary.variant}`, "");
  out.push(`${m.model ?? "?"} at ${m.effort ?? "?"} effort, Claude Code ${m.claudeVersion ?? "?"}, ${summary.overall.runs} runs (${summary.overall.errored} errored), ${m.date ?? ""}.`);
  out.push(`Cost of the whole run: $${fmt(summary.totalCostUsd, 2)} (Claude Code's \`total_cost_usd\`, list prices).`, "");
  if (summary.static) {
    const s = summary.static;
    out.push("## Static cost", "", row(["instructions", "search description", "execute description", "rule text", "total chars", "hidden tools"]), row(Array(6).fill("---")));
    out.push(row([s.instructions, s.searchDescription, s.executeDescription, s.ruleText, s.total, s.hiddenTools]), "");
  }
  const head = ["success", "tool calls (sd, range)", "model calls", "wall s (sd)", "tool output chars", "T3 output chars", "loaded definition chars", "peak context tokens", "misroutes", "denied", "cost $"];
  const cells = (s) => [
    `${s.success}/${s.runs - s.errored}${s.errored ? ` (+${s.errored} errored)` : ""}`,
    `${fmt(s.toolCalls)} (${fmt(s.toolCallsSd)}, ${s.toolCallsMin}-${s.toolCallsMax})`,
    fmt(s.modelCalls),
    `${fmt(s.wallS)} (${fmt(s.wallSd)})`,
    fmt(s.outputChars, 0),
    fmt(s.t3OutputChars, 0),
    fmt(s.loadedDefinitionChars, 0),
    fmt(s.contextTokensPeak, 0),
    s.misrouteTotal ? `${s.misrouteTotal} (${MISROUTES.filter((k) => s.misroutes[k]).map((k) => `${k} ${s.misroutes[k]}`).join(", ")})` : "0",
    s.denied,
    fmt(s.costUsd, 3),
  ];
  out.push("## By category", "", row(["category", ...head]), row(Array(head.length + 1).fill("---")));
  for (const [c, s] of Object.entries(summary.byCategory)) out.push(row([c, ...cells(s)]));
  out.push("", "## By task", "", row(["task", "category", ...head]), row(Array(head.length + 2).fill("---")));
  for (const [t, s] of Object.entries(summary.byTask)) out.push(row([t, s.category, ...cells(s)]));
  out.push("", "## Call sequences", "");
  for (const [t, s] of Object.entries(summary.byTask)) {
    out.push(`- \`${t}\``);
    for (const seq of s.sequences) out.push(`  - ${seq || "(no tool calls)"}`);
  }
  out.push("");
  return out.join("\n");
}

const delta = (a, b, digits = 1) => (a == null || b == null ? "-" : `${b - a >= 0 ? "+" : ""}${fmt(b - a, digits)}`);

export function compare(base, cand) {
  const out = [`# ${cand.variant} against ${base.variant}`, ""];
  if (base.static && cand.static) out.push(`Static cost: ${base.static.total} -> ${cand.static.total} chars (${delta(base.static.total, cand.static.total, 0)}).`, "");
  const head = ["success", "tool calls", "model calls", "wall s", "tool output chars", "misroutes", "flag"];
  const cmp = (a, b, guarded) => {
    const flags = [];
    if (b.successRate != null && a.successRate != null && b.successRate < a.successRate) flags.push("success dropped");
    if (guarded && b.toolCalls != null && a.toolCalls != null && b.toolCalls - a.toolCalls > Math.max(1, 2 * a.toolCallsSd)) flags.push("more calls");
    if (b.misrouteTotal > a.misrouteTotal) flags.push("more misroutes");
    return [
      `${a.success}/${a.runs - a.errored} -> ${b.success}/${b.runs - b.errored}`,
      `${fmt(a.toolCalls)} -> ${fmt(b.toolCalls)} (${delta(a.toolCalls, b.toolCalls)})`,
      `${fmt(a.modelCalls)} -> ${fmt(b.modelCalls)}`,
      `${fmt(a.wallS)} -> ${fmt(b.wallS)} (${delta(a.wallS, b.wallS)})`,
      `${fmt(a.outputChars, 0)} -> ${fmt(b.outputChars, 0)}`,
      `${a.misrouteTotal} -> ${b.misrouteTotal}`,
      flags.join(", ") || "",
    ];
  };
  out.push("## By category", "", row(["category", ...head]), row(Array(head.length + 1).fill("---")));
  for (const c of CATEGORIES) {
    if (base.byCategory[c] && cand.byCategory[c]) out.push(row([c, ...cmp(base.byCategory[c], cand.byCategory[c], c !== "multi")]));
  }
  out.push("", "## By task", "", row(["task", ...head]), row(Array(head.length + 1).fill("---")));
  for (const [t, a] of Object.entries(base.byTask)) {
    const b = cand.byTask[t];
    if (b) out.push(row([t, ...cmp(a, b, a.category !== "multi")]));
  }
  out.push("");
  return out.join("\n");
}
