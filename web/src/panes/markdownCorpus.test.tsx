import { render } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it } from "vitest";
import { errorMessage } from "../api/errors";
import type { BoardState } from "../api/generated/BoardState";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { plainFields, rawLabel } from "../store/plainFields";
import { fakeApi } from "../shell/harness";
import { CORPUS, leaks, MARKUP } from "../test/corpus";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, card } from "../test/fixtures";
import { updatePreview } from "./activity";
import { taskTitle } from "./glanceBrief";
import { mdBlocks, mdLine, mdPlain, type Inline } from "./markdown";
import { Markdown } from "./Markdown";
import { optText, parseAsk, plain, safeUrl, tidy } from "./needs";
import { RefText } from "./RefChip";

const flat = (line: Inline[]): Inline[] => line.flatMap((n) => ("kids" in n ? [n, ...flat(n.kids)] : [n]));
const CUT = /(?:\.\.\.|…)$/;
const squash = (s: string) => s.replace(/…|\.\.\./g, "").replace(/\s+/g, " ").trim().toLowerCase();

function mounted(ui: ReactNode) {
  const layouts = { list: async () => boardLayouts(), saveBucket: async () => { throw new Error("unused"); }, savePreset: async () => { throw new Error("unused"); }, remove: async () => { throw new Error("unused"); } };
  const store = createBoardStore({ api: fakeApi(), layouts, eventSource: fakeEventSources().factory, loopback: true });
  return render(<BoardStoreProvider store={store}>{ui}</BoardStoreProvider>).container;
}

describe.each(CORPUS)("Markdown corpus: $name", ({ source, plain: expected, links, refs }) => {
  it("reads as plain text", () => {
    expect(plain(source)).toBe(expected);
    expect(optText(source)).toBe(expected);
    expect(errorMessage(400, { error: source })).toBe(expected);
    expect(plainFields({ title: source, nested: [{ why: source }] })).toEqual({ title: expected, nested: [{ why: expected }] });
  });

  it("strips a label and keeps the raw one for the service", () => {
    const [ticket] = plainFields([{ label: `widgets: ${source}`, ticketLabel: source }]);
    expect(ticket).toMatchObject({ label: plain(`widgets: ${source}`), ticketLabel: expected });
    expect(rawLabel(ticket!)).toBe(`widgets: ${source}`);
  });

  it("renders inline with only the links and references it names", () => {
    const line = mdLine(source);
    expect(mdPlain(line)).toBe(expected);
    const nodes = flat(line);
    expect(nodes.flatMap((n) => (n.t === "a" && safeUrl(n.href) ? [n.href] : []))).toEqual(links);
    expect(nodes.flatMap((n) => (n.t === "tok" && !n.broken ? [n.id] : []))).toEqual(refs);
    const box = mounted(<RefText text={source} />);
    expect(box.textContent).toBe(expected);
    expect([...box.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual(links);
  });

  it("keeps its links and words in a full message", () => {
    const box = mounted(<Markdown blocks={mdBlocks(source, CUT.test(source))} />);
    expect(box.textContent).toBe(expected);
    expect([...box.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toEqual(links);
  });

  it.skipIf(/https?:/.test(expected))("stays clean when the board tidies it first", () => {
    expect(squash(plain(tidy(source)))).toBe(squash(expected));
    expect(squash(plain(tidy(`**ACTION NEEDED:** ${source}`)))).toBe(squash(expected));
  });
});

describe.each(MARKUP)("Markdown corpus cuts: $name", ({ source, links }) => {
  const said = (text: string) => leaks(mounted(<p title={plain(text)}><RefText text={text} /></p>));

  it("shows no raw Markdown wherever the server cut it", () => {
    for (let n = 1; n < source.length; n += source.length > 120 ? 7 : 1) {
      for (const dots of ["...", "…"]) {
        const text = source.slice(0, n).trimEnd() + dots;
        expect(leaksIn(plain(text)), text).toEqual([]);
        const hrefs = flat(mdLine(text)).flatMap((x) => (x.t === "a" && safeUrl(x.href) ? [x.href] : []));
        expect(hrefs.every((h) => links.includes(h)), `${text} links to ${hrefs.join(" ")}`).toBe(true);
      }
    }
  });

  it("shows no raw Markdown in previews, asks and headlines", () => {
    expect(said(source)).toEqual([]);
    const long = `${"The export job is ready. ".repeat(6)}${source}`;
    for (const text of [source, ...(CUT.test(source) ? [] : [`${source} ${long}`]), long]) {
      expect(said(updatePreview(text, false))).toEqual([]);
      expect(leaksIn(taskTitle(text))).toEqual([]);
      for (const keep of [true, false]) {
        const ask = parseAsk(card({ text }), keep);
        for (const part of [ask.ask, ask.detail]) expect(said(part ?? "")).toEqual([]);
        if (!keep) for (const part of [ask.ask, ask.detail]) expect(leaksIn(part ?? "")).toEqual([]);
      }
    }
  });
});

function leaksIn(text: string): string[] {
  const p = document.createElement("p");
  p.textContent = text;
  const root = document.createElement("div");
  root.append(p);
  return leaks(root);
}

describe("Markdown corpus on hostile text", () => {
  it.each([
    ["brackets", "[".repeat(80_000)],
    ["open links", "[a](".repeat(20_000)],
    ["cut links", `${"[a](https://b.example/(".repeat(4_000)}...`],
    ["stars", "*a ".repeat(27_000)],
    ["bold", "**a".repeat(27_000)],
    ["underscores", "_a ".repeat(27_000)],
    ["double underscores", " __a".repeat(20_000)],
    ["backticks", "`".repeat(80_000)],
    ["code", "`a ".repeat(27_000)],
    ["tokens", "[[pr:a".repeat(13_000)],
    ["script links", "](javascript:".repeat(6_000)],
    ["autolinks", "<https://".repeat(9_000)],
  ])("reads %s in linear time", (_, text) => {
    const from = performance.now();
    plain(text);
    tidy(text);
    updatePreview(text, false);
    parseAsk(card({ text }));
    expect(performance.now() - from).toBeLessThan(4_000);
  });
});

it("leaves an approval's scope and the board's ids alone", () => {
  const scope = { kind: "process", action: "Run `rm -rf build`", target: "[x](https://acme.example)", reason: "**now**" };
  const state = { cards: [{ ...card(), exception: { scope } }] } as unknown as BoardState;
  expect(plainFields(structuredClone(state))).toEqual(state);
});
