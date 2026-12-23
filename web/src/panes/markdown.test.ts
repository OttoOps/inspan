import { describe, expect, it } from "vitest";
import { mergePr, parseAsk, tilePr } from "./needs";
import { actionText, askAt, askCovered, gateBody, gateParts, mdBlocks, mdPlain, mdTableRows, optWhy, requestText, TABLE_MAX_COLS, TABLE_MAX_ROWS, type Block } from "./markdown";

const shape = (b: Block): unknown =>
  b.t === "code" ? { code: b.lines, lang: b.lang } : b.t === "quote" ? { quote: b.blocks.map(shape) } : b.t === "p" || b.t === "h" ? b.lines.map(mdPlain).join("|") : b.t === "table" ? "table" : b.items.map((it) => it.map(mdPlain).join("|"));

describe("mdBlocks code and quotes", () => {
  it("keeps a fenced block as it was written", () => {
    expect(mdBlocks('Before\n```json\n{\n  "a": 1\n\n- "retry": no\n```\nAfter').map(shape)).toEqual(["Before", { code: ["{", '  "a": 1', "", '- "retry": no'], lang: "json" }, "After"]);
    expect(mdBlocks("~~~\n```\nx\n~~~").map(shape)).toEqual([{ code: ["```", "x"], lang: "" }]);
    expect(mdBlocks("1. one\n   ```\n   x\n   ```\n2. two").map(shape)).toEqual([["one"], { code: ["x"], lang: "" }, ["two"]]);
  });

  it("preserves spaces inside multiline arguments in plain and quoted fences", () => {
    const lines = ["echo 'first  ", "  second'"];
    const source = ["~~~sh", ...lines, "~~~"];
    const block = { code: lines, lang: "sh" };
    expect(mdBlocks(source.join("\n")).map(shape)).toEqual([block]);
    expect(mdBlocks(source.map(line => "> " + line).join("\n")).map(shape)).toEqual([{ quote: [block] }]);
  });

  it("closes a fence at any smaller indent and keeps tabs and deeper fences inside it", () => {
    expect(mdBlocks("  ```\n  code\n```\nAfter").map(shape)).toEqual([{ code: ["code"], lang: "" }, "After"]);
    expect(mdBlocks("  ```\nflush\n  ```").map(shape)).toEqual([{ code: ["flush"], lang: "" }]);
    expect(mdBlocks("1. one\n   ```\n\ttab\n   ```\nAfter").map(shape)).toEqual([["one"], { code: [" tab"], lang: "" }, "After"]);
    expect(mdBlocks("1. one\n   ```\n   x\n```\nAfter").map(shape)).toEqual([["one"], { code: ["x"], lang: "" }, "After"]);
    expect(mdBlocks("```\na\n    ```\nb\n```").map(shape)).toEqual([{ code: ["a", "    ```", "b"], lang: "" }]);
    expect(mdBlocks("  ```\n  a\n     ```\n  b\n  ```").map(shape)).toEqual([{ code: ["a", "   ```", "b"], lang: "" }]);
    expect(mdBlocks("- ```js\n  x\n  ```\n- two").map(shape)).toEqual([[""], { code: ["x"], lang: "js" }, ["two"]]);
  });

  it("does not read a table inside a fence", () => {
    const table = "a|b\n-|-\n1|2";
    const rows = [true, true, true];
    expect(mdTableRows("```\n" + table + "\n```\n" + table)).toEqual([false, false, false, false, false, ...rows]);
    expect(mdTableRows("1. one\n   ```\n   x\n```\n" + table)).toEqual([false, false, false, false, ...rows]);
    expect(mdTableRows("```\nlog\n\n" + table)).toEqual([false, false, false, ...rows]);
    expect(mdTableRows("```\nlog\n\n" + table + "\n\n    ```")).toEqual([false, false, false, ...rows, false, false]);
    expect(mdBlocks("```\nlog\n\n    ```\nafter").some((b) => b.t === "code")).toBe(false);
  });

  it("finds the question after a list's fence, never inside a tabbed one", () => {
    expect(askAt("1. one\n   ```\n   x\n```\nMerge it now?")?.text).toBe("Merge it now?");
    expect(askAt("1. one\n\t```\n\tIs this code?\n\t```\nDone.")).toBeNull();
    expect(askAt("```\nIs the log cut?")).toBeNull();
  });

  it("reads on after a fence that never closes, unless the text was cut", () => {
    expect(mdBlocks("```\nlog\n\nMerge it?").map(shape)).toEqual(["```|log", "Merge it?"]);
    expect(mdBlocks("Log:\n```\nline 1", true).map(shape)).toEqual(["Log:", { code: ["line 1"], lang: "" }]);
  });

  it("nests quotes to a limit", () => {
    expect(mdBlocks("> Queue full\n> - shard 2\n\nNext").map(shape)).toEqual([{ quote: ["Queue full", ["shard 2"]] }, "Next"]);
    expect(() => mdBlocks(">".repeat(50_000) + " deep")).not.toThrow();
  });

  it("never takes an answer or the question from code", () => {
    const parts = gateParts(["retry", "drop"], '```\n- "retry": from the log\n```\n- "retry": relaunches the worker');
    expect(parts.why[0]?.map(mdPlain)).toEqual(["relaunches the worker"]);
    expect(parts.blocks.map(shape)).toEqual([{ code: ['- "retry": from the log'], lang: "" }]);
  });
});

describe("mdBlocks inline work", () => {
  it("parses long hostile lines in linear time", () => {
    const n = 80_000;
    const lines = ["[".repeat(n), "**a ".repeat(n / 4), "`".repeat(n), "x http://a ".repeat(n / 10), "[a](".repeat(n / 4)];
    const t0 = performance.now();
    const blocks = mdBlocks(lines.join("\n\n"));
    expect(performance.now() - t0).toBeLessThan(1500);
    expect(blocks).toHaveLength(lines.length);
  });

  it("parses long runs of whitespace in linear time", () => {
    const sp = " ".repeat(80_000);
    const t0 = performance.now();
    for (const src of ["| h |\n" + sp + "x", "| h |\n|-" + sp + "x", "# a" + sp + "#x", "x" + sp + "x", sp + "x", "- a\n" + sp + "x"]) mdBlocks(src);
    expect(performance.now() - t0).toBeLessThan(1500);
  });

  it("trims a URL's trailing parentheses and long action lines in linear time", () => {
    const t0 = performance.now();
    mdBlocks("https://example.com/" + ")".repeat(80_000));
    const act = 'reply "a" ' + "“".repeat(80_000);
    expect(optWhy(act, ["a", "b"])).toEqual([null, null]);
    expect(askCovered(act, ["a", "b"])).toBe(false);
    expect(actionText("**ACTION NEEDED:** " + act)).toBeNull();
    expect(performance.now() - t0).toBeLessThan(1500);
  });

  it("reads a bare URL scheme as text around it", () => {
    expect(mdBlocks("The URL scheme is https://\nUse https:// then the host").map((b) => (b.t === "p" ? b.lines.map(mdPlain) : null))).toEqual([
      ["The URL scheme is https://", "Use https:// then the host"],
    ]);
  });

  it("keeps a balanced closing parenthesis in a bare URL", () => {
    const [b] = mdBlocks("see https://en.wikipedia.org/wiki/Foo_(bar)).");
    const link = b && b.t === "p" ? b.lines[0]?.find((n) => n.t === "a") : undefined;
    expect(link && link.t === "a" ? link.href : null).toBe("https://en.wikipedia.org/wiki/Foo_(bar)");
  });

  it("still reads headings with closing hashes and aligned separators", () => {
    expect(mdBlocks("## Open (2) ##")).toEqual([{ t: "h", level: 2, lines: [[{ t: "text", s: "Open (2)" }]] }]);
    const table = mdBlocks("| a | b |\n|:--| --:|\n| 1 | 2 |")[0];
    expect(table && table.t === "table" ? table.align : null).toEqual(["left", "right"]);
  });
});

describe("mdBlocks on a cut answer", () => {
  const tail = (src: string, cut = true) => {
    const b = mdBlocks(src, cut)[0];
    return b?.t === "p" ? b.lines.at(-1) : undefined;
  };

  it("keeps a link the server cut short as text", () => {
    expect(tail("See https://github.com/acme/widgets/pull/8...")).toEqual([{ t: "text", s: "See ..." }]);
    expect(tail("See [the PR](https://github.com/acme/widgets/pu...")).toEqual([{ t: "text", s: "See the PR..." }]);
    expect(tail("See [https://github.com/acme/widgets/pull/81 here](https://github.com/acme/widgets/pu...")).toEqual([
      { t: "text", s: "See https://github.com/acme/widgets/pull/81 here..." },
    ]);
  });

  it("keeps a cut link in the last table cell as text", () => {
    const b = mdBlocks("| PR | link |\n| --- | --- |\n| one | https://github.com/acme/widgets/pull/8...", true)[0];
    expect(b?.t === "table" ? b.rows.at(-1)?.at(-1) : undefined).toEqual([{ t: "text", s: "..." }]);
  });

  it("links a whole URL and leaves an uncut answer alone", () => {
    expect(tail("Done. https://example.test/a and more...")?.[1]).toMatchObject({ t: "a", href: "https://example.test/a" });
    expect(tail("See https://github.com/acme/widgets/pull/8...", false)?.[1]).toMatchObject({ t: "a", href: "https://github.com/acme/widgets/pull/8" });
    expect(tail("[a](https://x.test/a) and [b](https://x.test/b)")?.filter((n) => n.t === "a")).toHaveLength(2);
  });
});

describe("mdBlocks tables", () => {
  it("leaves a table wider than the column cap as text", () => {
    const head = Array.from({ length: TABLE_MAX_COLS + 1 }, (_, i) => `c${i}`).join(" | ");
    const sep = Array.from({ length: TABLE_MAX_COLS + 1 }, () => "-").join(" | ");
    expect(mdBlocks([head, sep, "x"].join("\n")).map((b) => b.t)).not.toContain("table");
  });

  it("ends a table at a list item and keeps extra cells in the last column", () => {
    const blocks = mdBlocks("| a |\n| - |\n| 1 | 2 |\n- Do not run `deploy | sh` before taking a backup");
    expect(blocks.map((b) => b.t)).toEqual(["table", "ul"]);
    const table = blocks[0];
    expect(table && table.t === "table" ? table.rows.map((r) => r.map(mdPlain)) : null).toEqual([["1 | 2"]]);
  });

  it("stops a table at the row cap and keeps the rest as text", () => {
    const rows = Array.from({ length: TABLE_MAX_ROWS + 5 }, (_, i) => `| ${i} |`);
    const blocks = mdBlocks(["| n |", "| - |", ...rows].join("\n"));
    const table = blocks.find((b) => b.t === "table");
    expect(table && table.t === "table" ? table.rows.length : 0).toBe(TABLE_MAX_ROWS);
    expect(blocks[blocks.length - 1]?.t).toBe("p");
  });
});

describe("askAt", () => {
  it("reads the ask after any form of the action marker", () => {
    expect(askAt("Evidence.\n**ACTION NEEDED:** fix it, here: https://x.test/a")).toMatchObject({ how: "action", text: "fix it, here: https://x.test/a" });
    expect(askAt("Evidence.\n**ACTION NEEDED**: fix it")).toMatchObject({ how: "action", text: "fix it" });
    expect(askAt("Evidence.\nACTION NEEDED: fix main, and add credits")).toMatchObject({ how: "action", i: 1, text: "fix main, and add credits" });
    expect(askAt("ACTION NEEDED: plain\n**ACTION NEEDED:** bold")).toMatchObject({ how: "action", text: "bold" });
  });

  it("reads a Your call sentence as a question naming the choices", () => {
    const body = "Main is red on the same test.\n\nYour call: fix main first, or merge #46 past this check. I'm holding until then.";
    expect(askAt(body)).toMatchObject({ how: "call", i: 2, text: "Fix main first, or merge #46 past this check?" });
    expect(askAt("**Your call:** ship it now.")).toMatchObject({ how: "call", text: "Ship it now." });
    expect(gateBody(body, askAt(body))).toBe("Main is red on the same test.\n\nI'm holding until then.");
  });

  it("reads the closing question wherever it sits", () => {
    const body = "Is it flaky? No.\n\nThe deploy failed twice. Retry it now, or roll back to v1.2?\n\n| run | result |\n| - | - |\n| 1 | failed? |";
    expect(askAt(body)).toMatchObject({ how: "question", i: 2, text: "Retry it now, or roll back to v1.2?" });
    expect(gateBody(body, askAt(body)).split("\n")[2]).toBe("The deploy failed twice.");
  });

  it("reads a sentence across a soft wrap and past an abbreviation", () => {
    const wrapped = "Main is red.\n\nYour call: fix main first, or\nmerge #46 past this check. I'm holding.";
    expect(askAt(wrapped)).toMatchObject({ how: "call", text: "Fix main first, or merge #46 past this check?" });
    expect(gateBody(wrapped, askAt(wrapped))).toBe("Main is red.\n\nI'm holding.");
    expect(askAt("The deploy failed. Retry a safe step, e.g. the migration, or roll back?")).toMatchObject({ text: "Retry a safe step, e.g. the migration, or roll back?" });
  });

  it("ignores a plain action marker in fenced output", () => {
    const body = "The job printed:\n```\nACTION NEEDED: rotate fixtures\n```\nYour call: rerun it, or skip it.";
    expect(askAt(body)).toMatchObject({ how: "call", text: "Rerun it, or skip it?" });
  });

  it("marks only the rows of a real table", () => {
    expect(mdTableRows("| a | b |\r\n| - | - |\n| 1 | 2 |\n\n| Hold deployment\nplain")).toEqual([true, true, true, false, false, false]);
  });

  it("skips a fenced log nested in a list item", () => {
    const body = "10. Collect the log:\n\n    ```\n    Your call: retry it, or skip it.\n    ```\n\nYour call: fix main first, or merge #46 past it.";
    expect(askAt(body)).toMatchObject({ how: "call", text: "Fix main first, or merge #46 past it?" });
  });

  it("skips a fence that opens on a list marker or under a resumed parent item", () => {
    const marker = "- ```\n  ACTION NEEDED: rotate fixtures\n  ```\n\nYour call: rerun it, or skip it.";
    expect(askAt(marker)).toMatchObject({ how: "call", text: "Rerun it, or skip it?" });
    const parent = "- Collect the log:\n  - first pass\n\n    ```\n    should we drop the cache?\n    ```\n\nNothing else changed.";
    expect(askAt(parent)).toBeNull();
  });

  it("tracks fence length and indentation when it skips fenced output", () => {
    const four = "Log:\n````\n```\nACTION NEEDED: rotate fixtures\n```\n````\nYour call: rerun it, or skip it.";
    expect(askAt(four)).toMatchObject({ how: "call", text: "Rerun it, or skip it?" });
    const indented = "Example:\n\n    ```\n\nACTION NEEDED: rerun the job";
    expect(askAt(indented)).toMatchObject({ how: "action", text: "rerun the job" });
  });

  it("ignores an action marker quoted in code", () => {
    const body = "The job printed `ACTION NEEDED: rotate fixtures` and stopped.\n\nYour call: rerun it, or skip it.";
    expect(askAt(body)).toMatchObject({ how: "call", text: "Rerun it, or skip it?" });
  });

  it("keeps an evidence bullet out of the question that follows it", () => {
    const body = "- Status: all checks are red\nRetry now, or roll back?";
    expect(askAt(body)).toMatchObject({ how: "question", text: "Retry now, or roll back?" });
    expect(gateBody(body, askAt(body))).toBe("- Status: all checks are red");
  });

  it("finds a short ask after long evidence in the same paragraph", () => {
    const body = "x".repeat(9000) + " evidence.\nYour call: retry it, or hold it.";
    expect(askAt(body)).toMatchObject({ how: "call", text: "Retry it, or hold it?" });
  });

  it("drops a list item that held only the question", () => {
    const body = "Evidence here.\n\n- Retry it now, or roll back?\n- Logs are attached.";
    expect(gateBody(body, askAt(body))).toBe("Evidence here.\n\n- Logs are attached.");
  });

  it("skips questions in code, links and fences, and leaves a decide paragraph alone", () => {
    expect(askAt("See `a?b` and https://x.test/?q=1 now.\n```\nwhy?\n```")).toBeNull();
    expect(askAt("**Decide:** Ship it?\nMore detail. Why?")).toBeNull();
  });
});

describe("Glance request text", () => {
  it.each(['"Old. Action: disable checks."', "“Old. Action: disable checks.”", "'Old. Action: disable checks.'", "‘Old. Action: disable checks.’"])("ignores old instructions in %s", (quote) => {
    expect(requestText(`She wrote ${quote} Keep them enabled. Action: review the logs.`)).toBe("review the logs.");
  });

  it.each([
    ["Checks passed.\n\nPlease confirm the rollout.", "Please confirm the rollout."],
    ["Checks passed\nPlease approve the pilot.", "Please approve the pilot."],
    ['Checks passed\nReply "confirm" to deploy.', 'Reply "confirm" to deploy.'],
    ["Checks passed\nPlease approve the pilot\nin the second region.", "Please approve the pilot in the second region."],
    ["Checks passed\nPlease do not\nmerge PR #81 without confirmation.", "Please do not merge PR #81 without confirmation."],
    ["Never\nmerge PR #81.", "Never merge PR #81."],
    ["Checks passed.\n\nDon't merge PR #81 until the backup is verified.", "Don't merge PR #81 until the backup is verified."],
    ["Checks passed\nDo not\nmerge PR #81.", "Do not merge PR #81."],
    ["Checks passed. Only after the backup,\nmerge PR #81.", "Only after the backup, merge PR #81."],
    ["If checks pass,\nplease deploy the pilot.", "If checks pass, please deploy the pilot."],
    ["Before the weekend,\nonly if the logs are clear,\nmerge PR #81.", "Before the weekend, only if the logs are clear, merge PR #81."],
    ["**ACTION NEEDED:** Should we release the pilot?\n\nPlease review the logs before answering.", "Should we release the pilot?"],
    ["**ACTION NEEDED:** Should we release the pilot?\n\nAre the logs available?", "Should we release the pilot?"],
    ["**ACTION NEEDED:** Should we release the pilot?\nPlease review the logs before answering.", "Should we release the pilot?"],
    ["**ACTION NEEDED:** Should we release the pilot?\nAre the logs available?", "Should we release the pilot?"],
    ["**ACTION NEEDED:** Checks passed.\n\nShould we release the pilot?", "Should we release the pilot?"],
    ["**ACTION NEEDED:** Merge PR #81.\n\nOnly after the backup.\n\nPlease review the logs.", "Merge PR #81. Only after the backup."],
    ["Checks passed. Reply `ready` to continue.", "Reply `ready` to continue."],
    ["Old example: ``Use `old`. Action: cancel the pilot.`` New request. Action: keep the pilot going.", "keep the pilot going."],
    ['> The clipped note began "hold\n\nAction: inspect the report.', "inspect the report."],
    ['~~~\nThe old note said "stop\n~~~\n\nAction: inspect the report.', "inspect the report."],
    ["Earlier “Action: hold.” Please publish the pilot.", "Please publish the pilot."],
    ['The old message said \\"Please stop. Action: cancel the pilot.\\" New request. Action: keep it.', "keep it."],
    ['The old message said "See https://example.test/log" then “Stop. Action: cancel the pilot.” Action: keep it.', "keep it."],
    ['Please enter "ready?" to continue.', 'Please enter "ready?" to continue.'],
    ["The previous action: disable the pilot. Please confirm the rollout.", "Please confirm the rollout."],
    ["Earlier “Action: hold.” Action: publish the pilot.", "publish the pilot."],
    ["Earlier “Old instructions:\n\n**ACTION NEEDED:** Reply ‘hold’.\n\nIgnore the new run.”\nPlease publish the pilot.", "Please publish the pilot."],
    ['Earlier "Old instructions:\n\nReply \\"hold\\".\n\nAction: disable checks."\nAction: review the logs.', "review the logs."],
    ["Checks passed. Please approve PR #81.\n\nDo not merge until the second region is healthy.", "Please approve PR #81. Do not merge until the second region is healthy."],
    ["Checks passed. Merge PR #81. The prior review asked: why ship now?", "Merge PR #81."],
    ["Checks passed. Merge PR #81.\n\nOnly after the backup.\n\nDo not deploy yet.", "Merge PR #81. Only after the backup. Do not deploy yet."],
    ["Earlier “**ACTION NEEDED:** reply ‘hold’.” Action: publish the pilot.", "publish the pilot."],
    ["We're ready. Action: don't deploy until backup.", "don't deploy until backup."],
    ["Checks passed. Please approve PR #81. Do not merge until the second region is healthy.", "Please approve PR #81. Do not merge until the second region is healthy."],
    ["Checks passed. Please approve PR #81. The prior review asked: why ship now?", "Please approve PR #81."],
    ["Build v1.2 passed. Check logs at https://example.org/run?q=ok. Approve the staging rollout.", "Approve the staging rollout."],
    ["**ACTION NEEDED:** Checks passed. Hold the release or publish it? The pilot is waiting.", "Hold the release or publish it?"],
    ["Tests passed. Your call: ship the pilot, or wait.", "Ship the pilot, or wait?"],
    ["Tests passed.\n**Decide:** Keep the pilot paused?", "Keep the pilot paused?"],
    ["Did the checks pass? Yes. Reply with the rollout date.", "Reply with the rollout date."],
    ['Tests passed. Reply "ready?" to ask for a second review.', 'Reply "ready?" to ask for a second review.'],
    ['Tests passed. Reply "retry" to rerun the suite, or "hold" to wait.', 'Reply "retry" to rerun the suite, or "hold" to wait.'],
    ['The pilot is ready. Reply "yes" to ship. Reply "no" to pause.', 'Reply "yes" to ship. Reply "no" to pause.'],
    ["Merge PR #81 failed. Should I retry the merge?", "Should I retry the merge?"],
    ["Tests passed. Only after the backup, should we deploy to staging?", "Only after the backup, should we deploy to staging?"],
    ["The check printed `Approve the build.`\n```\nReply \"yes\".\n```\nPlease review the logs.", "Please review the logs."],
    ["Tests passed. No approval has been given.", null],
  ])("reads the request in %s", (text, expected) => {
    expect(requestText(text)).toBe(expected);
  });
});

describe("parseAsk on a card whose ask is not its first sentence", () => {
  it("leads with the question and keeps the link from the rest of the text", () => {
    const a = parseAsk({ text: "CI failed again on main, here: https://github.com/acme/widgets/pull/81. Retry it now, or hold the release?", label: "widgets#12", prUrl: null });
    expect(a.ask).toBe("Retry it now, or hold the release?");
    expect(a.detail).toContain("CI failed again on main");
    expect(a.link).toEqual({ href: "https://github.com/acme/widgets/pull/81", text: "Review PR #81" });
  });

  it("links the PR the ask names before one in the evidence", () => {
    const text = "Checks on https://github.com/acme/widgets/pull/11 are red. Merge https://github.com/acme/widgets/pull/12 past them, or wait?";
    expect(parseAsk({ text, label: "widgets#12", prUrl: null }).link?.href).toBe("https://github.com/acme/widgets/pull/12");
  });

  it("links the bare URL in the ask before a here: link in the evidence", () => {
    const text = "Checks failed, here: https://github.com/acme/widgets/pull/11. Retry https://github.com/acme/widgets/pull/12 now, or hold it?";
    expect(parseAsk({ text, label: "widgets#12", prUrl: null }).link?.href).toBe("https://github.com/acme/widgets/pull/12");
    const plain = "Checks failed, here: https://github.com/acme/widgets/pull/11.\nACTION NEEDED: retry https://github.com/acme/widgets/pull/12";
    expect(parseAsk({ text: plain, label: "widgets#12", prUrl: null }).link?.href).toBe("https://github.com/acme/widgets/pull/12");
  });

  it("searches a plain action line before the evidence after it", () => {
    const text = "Checks failed.\nACTION NEEDED: retry https://github.com/acme/widgets/pull/12\nThe log is here: https://github.com/acme/widgets/pull/11";
    expect(parseAsk({ text, label: "widgets#12", prUrl: null }).link?.href).toBe("https://github.com/acme/widgets/pull/12");
  });

  it("names the same PR on a merge tile as its review link", () => {
    const text = "Old run, here: https://github.com/acme/widgets/pull/11.\nACTION NEEDED: merge https://github.com/acme/widgets/pull/12 now";
    const c = { kind: "gate", text, label: "widgets#12", prUrl: null };
    expect(parseAsk(c).link?.href).toBe("https://github.com/acme/widgets/pull/12");
    expect(mergePr(c)).toBe(12);
    expect(tilePr(c)?.n).not.toBe(11);
  });

  it("keeps a link before a plain action marker", () => {
    const text = "The run failed, here: https://github.com/acme/widgets/pull/11. ACTION NEEDED: retry it";
    const a = parseAsk({ text, label: "widgets#12", prUrl: null });
    expect(a.ask).toBe("Retry it");
    expect(a.link?.href).toBe("https://github.com/acme/widgets/pull/11");
  });
});

describe("parseAsk on a pull request in another repository", () => {
  it("names the repository on a bare number its link points away", () => {
    const a = parseAsk({ text: "Merge #807 at head abc1234?, here: https://github.com/acme/storefront/pull/807", label: "catalog#48", prUrl: null, repo: "acme/catalog" });
    expect(a.ask).toContain("PR acme/storefront#807");
    expect(a.ask).not.toContain("PR #807");
  });

  it("names the merge target's repository even when a prerequisite elsewhere shares its number", () => {
    const a = parseAsk({ text: "After https://github.com/acme/catalog/pull/807 lands: merge #807 at head abc1234, here: https://github.com/acme/storefront/pull/807", label: "catalog#48", prUrl: null, repo: "acme/catalog" });
    expect(a.ask).toContain("merge PR acme/storefront#807");
  });

  it("names the repository of a merge request in another GitLab project", () => {
    const a = parseAsk({ text: "merge #807 at head abc1234, here: https://gitlab.example/acme/storefront/-/merge_requests/807", label: "catalog#48", prUrl: null, repo: "gitlab.example/acme/catalog" });
    expect(a.ask).toContain("MR acme/storefront!807 on GitLab");
  });

  it("names the repository when the card's project is the pull request's but its ticket is another repository's", () => {
    const a = parseAsk({ text: "Merge https://github.com/acme/storefront/pull/807 at abc1234?", label: "catalog#48", prUrl: null, repo: "acme/storefront" });
    expect(a.ask).toContain("PR acme/storefront#807");
  });
});

describe("gateParts option consequences", () => {
  it("matches each of two options that differ only by a trailing colon to its own quoted item", () => {
    const parts = gateParts(["approve", "approve:", "hold"], '- "approve": merge as is\n- "approve:": merge with a note\n- "hold": wait');
    expect(parts.why.map((l) => (l ? l.map(mdPlain).join(" ") : null))).toEqual(["merge as is", "merge with a note", "wait"]);
  });

  it("keeps a label that starts with = apart from the same label without it", () => {
    const parts = gateParts(["approve", "=approve"], '- "approve": merge as is\n- "=approve": merge with a note');
    expect(parts.why.map((l) => (l ? l.map(mdPlain).join(" ").trim() : null))).toEqual(["merge as is", "merge with a note"]);
  });

  it("still matches a bold label with its colon inside to the one option it names", () => {
    const parts = gateParts(["approve", "hold"], "- **approve:** merge as is\n- **hold:** wait");
    expect(parts.why.map((l) => (l ? l.map(mdPlain).join(" ").trim() : null))).toEqual(["merge as is", "wait"]);
  });
});
