import { render } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { errorMessage } from "../api/errors";
import type { BoardState } from "../api/generated/BoardState";
import { BoardStoreProvider } from "../store/react";
import { createBoardStore } from "../store/store";
import { plainFields, rawLabel } from "../store/plainFields";
import { fakeApi } from "../shell/harness";
import { CORPUS, leaks, MARKUP } from "../test/corpus";
import { fakeEventSources } from "../test/fakeEventSource";
import { boardLayouts, card } from "../test/fixtures";
import { feedHead, updatePreview } from "./activity";
import { taskTitle } from "./glanceBrief";
import { mdBlocks, mdLine, mdPlain, plainWithUrls, type Inline, unslant } from "./markdown";
import { Markdown } from "./Markdown";
import { answerText, optText, parseAsk, plain, safeUrl, tidy } from "./needs";
import { statusReason } from "../voice/dictation";
import { testLine as keyTest, keyLine } from "../settings/typesafeKey";
import { testLine, workerLine } from "../settings/unridden";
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

describe.each(CORPUS)("Markdown corpus for an approval and settings: $name", ({ source, plain: expected }) => {
  it("keeps every URL in view, wherever the text is cut", () => {
    for (let n = 1; n <= source.length; n += 1) {
      for (const text of [source.slice(0, n), `${source.slice(0, n)}...`]) {
        const said = plainWithUrls(text);
        for (const [, dest = ""] of text.matchAll(/\]\(<?((?:https?|javascript|data|file|vbscript):[^\s)<>*]+)/gi)) expect(said, text).toContain(dest);
      }
    }
  });

  it("reads as plain text in settings and dictation", () => {
    const line = (l: { text: string }) => l.text;
    expect(line(workerLine({ state: "unavailable", reason: source } as never, null))).toContain(expected.replace(/\.+$/, ""));
    expect(line(testLine({ ok: false, code: "x", message: source } as never))).toBe(`${expected} (x)`);
    expect(line(keyTest({ ok: false, code: "x", message: source } as never))).toBe(`${expected} (x)`);
    expect(line(keyLine({ state: "unreadable", problem: source } as never))).toContain(expected);
    expect(statusReason({ available: false, reason: source })).toBe(expected);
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
      expect(leaksIn(taskTitle(plain(text)))).toEqual([]);
      for (const keep of [true, false]) {
        const ask = parseAsk(card({ text }), keep);
        for (const part of [ask.ask, ask.detail]) expect((keep ? said : leaksIn)(part ?? "")).toEqual([]);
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
    ["tokens with brackets", `[[ticket:${"a[b]".repeat(20_000)}...`],
    ["script links", "](javascript:".repeat(6_000)],
    ["autolinks", "<https://".repeat(3_000)],
    ["italic links", "_[a](https://b.example/_) ".repeat(3_000)],
    ["italic open links", "*a](https://b.example/(".repeat(3_500)],
  ])("reads %s in linear time", (_, text) => {
    const from = performance.now();
    plain(text);
    plainWithUrls(text);
    tidy(text);
    updatePreview(text, false);
    parseAsk(card({ text }));
    expect(performance.now() - from).toBeLessThan(4_000);
  });
});

describe("Markdown an approval must not hide", () => {
  it.each([
    ["Run [a [b](https://hidden.example) c](https://outer.example)", "Run a b c (https://outer.example) (https://hidden.example)"],
    ["Run [a](https://acme.example/x b) and [c](https://acme.example/x/b)", "Run a b and c (https://acme.example/x/b) (https://acme.example/x)"],
    ["Run [a](<https://acme.example/a) now", "Run a now (https://acme.example/a)"],
    ["Run [a](<https://acme.example/a) and x > 0", "Run a and x > 0 (https://acme.example/a)"],
    ["Run [a](<https://acme.example/a) > [b](https://acme.example/b)", "Run a > b (https://acme.example/b) (https://acme.example/a)"],
    ["Open [the page](data:text/html,<b>hi</b>) now", "Open the page now (data:text/html,<b>hi</b>)"],
    ["Check `https://acme.example/b`, then approve", "Check https://acme.example/b, then approve"],
    ["Check **https://acme.example/b**, _https://acme.example/c_.", "Check https://acme.example/b, https://acme.example/c."],
    ["Check [**https://acme.example/a**], **https://acme.example/a**'s and **https://acme.example/a**.**", "Check [https://acme.example/a], https://acme.example/a's and https://acme.example/a."],
    ["Run [a](https://acme.example/a?) and [b](https://acme.example/a", "Run a (https://acme.example/a?) and b (https://acme.example/a)"],
    ["Run [a](https://acme.example/a) and [b](https://acme.example/a**...)", "Run a (https://acme.example/a) and b (https://acme.example/a**...)"],
    ["Wait for [[ticket:widgets: Fix [a](https://acme.example/a) https://acme.example/b]]", "Wait for widgets: Fix a https://acme.example/b (https://acme.example/a)"],
    ["Run _[a](https://acme.example/x_y_)_ and *[b](https://acme.example/z*)*", "Run a (https://acme.example/x_y_) and b (https://acme.example/z*)"],
    ["Run _[a](https://acme.example/x_...", "Run a... (https://acme.example/x_...)"],
    ["Check https://acme.example/run...", "Check ... (https://acme.example/run...)"],
    ["Run [https://acme.example/a](https://acme.example/b) now", "Run https://acme.example/a (https://acme.example/b) now"],
    ["Run `[a](https://acme.example/a)` now", "Run [a](https://acme.example/a) now"],
    ["Run check](https://acme.example/run) now", "Run check now (https://acme.example/run)"],
    ["Run [check](https://acme.example/a b) now", "Run check b now (https://acme.example/a)"],
    ["Run [check](https://acme.example/run.sh...", "Run check... (https://acme.example/run.sh...)"],
    ["Open [the page](data:text/html,<b>hi</b>) now", "Open the page now (data:text/html,<b>hi</b>)"],
    ["Run [check](javascript:alert(1) now", "Run check now (javascript:alert(1))"],
    ["Wait for [[ticket:widgets: Fix https://acme.example/run...]] now", "Wait for widgets: Fix ... now (https://acme.example/run...)"],
    ["Run _[a]( https://acme.example/x_ )_ now", "Run a (https://acme.example/x_) now"],
    ["Run _[a](https://acme.example/x_ \"t\")_ now", "Run a (https://acme.example/x_) now"],
    ["Run *[a](<https://acme.example/x*> 'a*b*')* now", "Run a (https://acme.example/x*) now"],
    ["Run **[a](https://acme.example/a**b \"t\")** now", "Run a (https://acme.example/a**b) now"],
    ["Run **see <https://acme.example/a**b> now** or _see <https://acme.example/x_> now_", "Run see https://acme.example/a**b now or see https://acme.example/x_ now"],
    ["Run [a](<https://acme.example/run>...", "Run a... (https://acme.example/run...)"],
    ["Wait for [[ticket:widgets: Fix [](https://acme.example/a) https://acme.example/b]] now", "Wait for widgets: Fix https://acme.example/a https://acme.example/b now"],
    ["Wait for [[ticket:widgets: Fix [](javascript:alert(1))]] now", "Wait for widgets: Fix now (javascript:alert(1))"],
    ["Run **[the `a**b` check](https://acme.example/a**b)** now", "Run the a**b check (https://acme.example/a**b) now"],
  ])("%s", (source, said) => {
    expect(plainWithUrls(source)).toBe(said);
  });
});

it.each([
  ["Run __[now](https://acme.example/__init__)__ here", "Run **[now](https://acme.example/__init__)** here"],
  ["Run _[now]( https://acme.example/x_ )_ here", "Run [now]( https://acme.example/x_ ) here"],
  ["Run _see <https://acme.example/x_> now_ here", "Run see <https://acme.example/x_> now here"],
  ["Run `a](https://acme.example/` _now_ `b`", "Run `a](https://acme.example/` now `b`"],
  ["Run [[ticket:widgets: Fix `npm]] _now_ `b`", "Run [[ticket:widgets: Fix `npm]] now `b`"],
])("tidies emphasis around a URL and leaves the URL alone, case %#", (source, said) => {
  expect(unslant(source)).toBe(said);
});

it.each([
  ["See [the\nguide](https://acme.example) now", "See the\nguide now"],
  [`See [${"a".repeat(300)} [b] ${"a".repeat(300)}](https://acme.example) now`, `See ${"a".repeat(300)} [b] ${"a".repeat(300)} now`],
  ["Wait for [[ticket:widgets: Fix [a](https://acme.example)] first", "Wait for widgets: Fix a first"],
  [`See [${"a".repeat(505)}](https://acme.example) now`, `See ${"a".repeat(505)} now`],
  ["un**believ**able", "unbelievable"],
  ["Run _the `a](https://acme.example/` check_ now", "Run the a](https://acme.example/ check now"],
  ["Pass **the `**kwargs` here** now", "Pass the **kwargs here now"],
  ["Wait for [[ticket:widgets: Fix `npm]] and _then_ run `make`", "Wait for widgets: Fix npm and then run make"],
  ["Wait for [[ticket:widgets: Fix `npm] and _then_ run `make`", "Wait for widgets: Fix npm and then run make"],
  ["Wait for *[[worker:widgets: Fix a* b]]* now", "Wait for widgets: Fix a* b now"],
  ["Wait for _[[ticket:widgets: Fix a_ b..._", "Wait for widgets: Fix a_ b..."],
  ["Check __[[ticket:widgets: Fix a__ b…", "Check widgets: Fix a__ b…"],
  ["Wait for _see [[pr:widgets#81_ now", "Wait for see widgets#81 now"],
])("reads a broken label or token, case %#", (source, said) => {
  expect(plain(source)).toBe(said);
});

it("reads a model setting's reply as plain text", async () => {
  const reply = vi.fn(async () => ({ capabilitiesError: "T3 is **down**", projectsError: "Read [the log](https://acme.example)" }));
  const names = ["putModel", "clearModel", "putRepoModel", "clearRepoModel", "putProjectModel", "clearProjectModel"] as const;
  const layouts = { list: async () => boardLayouts(), saveBucket: vi.fn(), savePreset: vi.fn(), remove: vi.fn() };
  const store = createBoardStore({ api: fakeApi(Object.fromEntries(names.map((n) => [n, reply]))), layouts, eventSource: fakeEventSources().factory, loopback: true });
  for (const n of names) expect(await (store.settings[n] as () => Promise<unknown>)(), n).toEqual({ capabilitiesError: "T3 is down", projectsError: "Read the log" });
});

it("leaves an approval's scope, a split plan and the board's ids alone", () => {
  const scope = { kind: "process", action: "Run `rm -rf build`", target: "[x](https://acme.example)", reason: "**now**" };
  const state = { cards: [{ ...card(), exception: { scope }, plan: { prs: [{ title: "Fix [the export](https://acme.example)", worker: { warning: "Use `high`" } }] } }] } as unknown as BoardState;
  expect(plainFields(structuredClone(state))).toEqual(state);
});

it.each([
  ["See <https://ci.example/runs/abcdef123456> now", "https://ci.example/runs/abcdef123456"],
  ["See https://ci.example/runs/abcdef123456, then merge", "https://ci.example/runs/abcdef123456"],
  ["See [](https://ci.example/runs/abcdef123456)", "https://ci.example/runs/abcdef123456"],
  ["See https://ci.example/runs/1234567890?at=abcdef123456.", "https://ci.example/runs/1234567890?at=abcdef123456"],
  ["https://ci.example/runs/abcdef123456 failed", "https://ci.example/runs/abcdef123456"],
])("links a shortened line to the whole URL, case %#", (source, href) => {
  const hrefs = (text: string) => [...mounted(<RefText text={text} />).querySelectorAll("a")].map((a) => a.getAttribute("href"));
  expect(hrefs(feedHead(source, ""))).toEqual([href]);
  expect(hrefs(updatePreview(feedHead(`${source} ${"The export job is ready. ".repeat(8)}`, ""), true))).toEqual([href]);
  expect(hrefs(parseAsk(card({ text: source, label: null }), true).ask)).toEqual([href]);
});

it("still shortens a commit hash and names a pull request next to a URL", () => {
  expect(tidy("Pushed abcdef1234567 to https://github.com/acme/widgets/pull/81 and https://ci.example/abcdef1234567")).toBe("Pushed abcdef1 to #81 and https://ci.example/abcdef1234567");
});

it.each([
  [["[Deploy](https://a.example)", "[Deploy](https://b.example)", "Hold"], ["Deploy (https://a.example)", "Deploy (https://b.example)", "Hold"]],
  [["[Deploy](https://a.example)", "deploy"], ["Deploy (https://a.example)", "deploy"]],
  [["**Deploy**", "Deploy"], ["**Deploy**", "Deploy"]],
  [["[Deploy](https://a.example)", "Deploy (https://a.example)", "[Deploy](https://b.example)"], ["[Deploy](https://a.example)", "Deploy (https://a.example)", "Deploy (https://b.example)"]],
  [["**Ship** it", "Hold"], ["Ship it", "Hold"]],
])("keeps answers apart when their words match, case %#", (options, shown) => {
  expect(options.map((o) => optText(o, options))).toEqual(shown);
  expect(new Set(shown.map((s) => s.toLowerCase())).size).toBe(options.length);
  expect(options.map((o) => answerText({ options }, o))).toEqual(shown);
  expect(answerText({ options }, "my **own** words")).toBe("my **own** words");
});
