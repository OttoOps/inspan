import { describe, expect, it } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card, exceptionCard, newIssue } from "../test/fixtures";
import { pr, ticket, worker } from "../test/tickets";
import { plainFields } from "../store/plainFields";
import { mdInline, mdLine, mdPlain } from "./markdown";
import { refIndex, resolveTok } from "./refs";

const LATER = Date.parse("2026-12-02T00:00:00Z");

function board() {
  return boardState({
    tree: [
      ticket(12, {
        link: "https://app.t3.codes/threads/p/th-12",
        status: "running",
        pr: pr(81, { head: "d4db97c0ffee1234" } as never),
        workers: [worker("w-12", { label: "#12 PR 2/4", link: "https://app.t3.codes/threads/p/w-12", status: "running", pr: pr(81) })],
      }),
      ticket(13, { repo: "acme/gizmo", issue: "acme/gizmo#13", label: "gizmo#13", pr: pr(81, { url: "https://github.com/acme/gizmo/pull/81" }) }),
    ],
    settled: { tickets: [ticket(5, { done: true }) as JsonValue], asks: [] },
    cards: [card({ id: "b7", ticket: "th-12", at: "2026-12-01T10:00:00Z" })],
    newIssues: [newIssue("n1", "acme/widgets", 30)],
  });
}

const tok = (kind: string, id: string, cut = "") => ({ kind, id, cut });

describe("board reference tokens", () => {
  it("parses tokens in markdown and keeps their ids in plain text", () => {
    const line = mdInline("See [[ticket:widgets#12]] and `[[pr:widgets#81]]`, not [[nope]] or `x [[card:b7]]`.");
    expect(line.filter((n) => n.t === "tok")).toEqual([
      { t: "tok", kind: "ticket", id: "widgets#12", cut: "" },
      { t: "tok", kind: "pr", id: "widgets#81", cut: "" },
    ]);
    expect(mdPlain(line)).toBe("See widgets#12 and widgets#81, not [[nope]] or x [[card:b7]].");
    expect(mdInline("ends [[pr:widgets#8...", false, true).at(-1)).toEqual({ t: "tok", kind: "pr", id: "widgets#8", cut: "..." });
    expect(mdLine("a [[issue:acme/widgets#30]] b")).toEqual([
      { t: "text", s: "a " },
      { t: "tok", kind: "issue", id: "acme/widgets#30", cut: "" },
      { t: "text", s: " b" },
    ]);
  });

  it("resolves a ticket by issue, short ref or label, settled ones included", () => {
    const ix = refIndex(board());
    for (const id of ["acme/widgets#12", "widgets#12", "WIDGETS#12"]) expect(resolveTok(ix, tok("ticket", id), LATER)).toMatchObject({ kind: "ticket", label: "widgets#12", mk: "need", cards: [{ id: "b7" }] });
    expect(resolveTok(ix, tok("ticket", "widgets#5"), LATER)).toMatchObject({ kind: "ticket", settled: true, mk: "done", word: "settled" });
    expect(resolveTok(ix, tok("ticket", "widgets#99"), LATER)).toBeNull();
    for (const [label, said] of [["widgets: Fix `plain()`", "widgets: Fix plain()"], ["widgets: Fix `__init__`", "widgets: Fix __init__"]] as const) {
      const dispatched = plainFields(boardState({ tree: [ticket(14, { issue: null, label })] }));
      const [ref] = mdLine(`[[ticket:${label}]]`);
      expect(ref?.t === "tok" && resolveTok(refIndex(dispatched), ref, LATER)).toMatchObject({ kind: "ticket", label: said });
    }
  });

  it("shows an exception on the requesting ticket reference", () => {
    const ask = exceptionCard("th-12");
    const ix = refIndex({ ...board(), cards: [ask] });
    expect(resolveTok(ix, tok("ticket", "widgets#12"), LATER)).toMatchObject({ kind: "ticket", mk: "need", cards: [ask] });
  });

  it("holds the worker and its parent ticket for the same decision", () => {
    const ask = exceptionCard("w-12");
    ask.exception!.ticket = "th-12";
    const ix = refIndex({ ...board(), cards: [ask] });
    expect(resolveTok(ix, tok("worker", "#12 PR 2/4"), LATER)).toMatchObject({ mk: "need" });
    expect(resolveTok(ix, tok("ticket", "widgets#12"), LATER)).toMatchObject({ mk: "need", cards: [ask] });
  });

  it("resolves a worker by its label and by the ticket's ref", () => {
    const ix = refIndex(board());
    expect(resolveTok(ix, tok("worker", "#12 PR 2/4"), LATER)).toMatchObject({ kind: "worker", label: "#12 PR 2/4", link: "https://app.t3.codes/threads/p/w-12" });
    expect(resolveTok(ix, tok("worker", "widgets#12 PR 2/4"), LATER)).toMatchObject({ kind: "worker" });
  });

  it("resolves an issue to its ticket, or to a known issue", () => {
    const ix = refIndex(board());
    expect(resolveTok(ix, tok("issue", "acme/widgets#12"), LATER)).toMatchObject({ kind: "ticket", label: "widgets#12" });
    expect(resolveTok(ix, tok("issue", "acme/widgets#30"), LATER)).toEqual({ kind: "issue", ref: "acme/widgets#30", url: "https://github.com/acme/widgets/issues/30", label: "widgets#30" });
    expect(resolveTok(ix, tok("issue", "acme/widgets#31"), LATER)).toBeNull();
  });

  it("resolves a pull request only when its number names one", () => {
    const ix = refIndex(board());
    expect(resolveTok(ix, tok("pr", "#81"), LATER)).toBeNull();
    expect(resolveTok(ix, tok("pr", "widgets#81"), LATER)).toMatchObject({ kind: "pr", chip: { pr: { url: "https://github.com/acme/widgets/pull/81" } } });
    expect(resolveTok(ix, tok("pr", "acme/gizmo PR #81"), LATER)).toMatchObject({ kind: "pr", chip: { pr: { url: "https://github.com/acme/gizmo/pull/81" } } });
    expect(resolveTok(ix, tok("pr", "widgets#8", "..."), LATER)).toBeNull();
  });

  it("resolves a card only when it was there before the message", () => {
    const ix = refIndex(board());
    expect(resolveTok(ix, tok("card", "b7"), LATER)).toMatchObject({ kind: "card", c: { id: "b7" } });
    expect(resolveTok(ix, tok("card", "b7"), Date.parse("2026-12-01T09:00:00Z"))).toBeNull();
    expect(resolveTok(ix, tok("card", "b7"), Number.NaN)).toBeNull();
  });

  it("resolves a commit to the pull request it heads", () => {
    const ix = refIndex(board());
    expect(resolveTok(ix, tok("commit", "d4db97c"), LATER)).toEqual({
      kind: "commit",
      sha: "d4db97c0ffee1234",
      label: "d4db97c",
      what: "head of PR #81",
      url: "https://github.com/acme/widgets/commit/d4db97c0ffee1234",
    });
    expect(resolveTok(ix, tok("commit", "abcdef0"), LATER)).toBeNull();
    expect(resolveTok(ix, tok("nope", "x"), LATER)).toBeNull();
  });

  it("resolves a pull request and its head from the loose PRs", () => {
    const ix = refIndex({ ...board(), loosePrs: [{ ...pr(90, { head: "e5ec08d1" } as never), thread: "th-90" } as JsonValue] });
    expect(resolveTok(ix, tok("pr", "widgets#90"), LATER)).toMatchObject({ kind: "pr", chip: { pr: { number: 90 } } });
    expect(resolveTok(ix, tok("commit", "e5ec08d"), LATER)).toMatchObject({ kind: "commit", what: "head of PR #90" });
  });

  it("links only a GitHub ticket to GitHub", () => {
    const ix = refIndex(boardState({ tree: [ticket(7, { tracker: "gitlab", repo: "acme/widgets", issue: "gitlab.example/acme/widgets#7", label: "widgets#7" })] }));
    expect(resolveTok(ix, tok("ticket", "widgets#7"), LATER)).toMatchObject({ kind: "ticket", gh: null });
    expect(resolveTok(refIndex(board()), tok("ticket", "widgets#12"), LATER)).toMatchObject({ gh: "https://github.com/acme/widgets/issues/12" });
  });
});
