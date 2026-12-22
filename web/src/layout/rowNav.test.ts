import { afterEach, describe, expect, it } from "vitest";
import { fireEvent, renderHook } from "@testing-library/react";
import { firstRow, moveRow, openerOf, paneBodies, stopsIn } from "./rowNav";
import { useRowNav } from "./useRowNav";

function mount(html: string): HTMLElement {
  const root = document.createElement("div");
  root.innerHTML = html;
  document.body.append(root);
  return root;
}

const BOARD = `
  <section data-pane="prs"><div class="pane-body">
    <div class="pr-list">
      <div role="listitem" class="pr-group"><button class="pr-hd">Sync</button>
        <div role="list"><div role="listitem" class="pr-row" data-key="p1"><button class="pr-t">PR 1</button></div></div>
      </div>
    </div>
  </div></section>
  <section data-pane="needs"><div class="pane-body">
    <div class="nc-list">
      <div class="nc-item" data-key="a"><article class="nc" tabindex="-1">A</article></div>
      <div class="nc-item" data-key="b"><article class="nc" tabindex="-1">B</article></div>
    </div>
  </div></section>
  <section data-pane="issues"><header><button class="pane-btn">Maximize</button></header><div class="pane-body">
    <div class="ix-list">
      <div role="listitem" class="ix-group"><button class="ix-hd">Sync engine</button>
        <div role="list">
          <div role="listitem" class="ix-row" data-key="t1"><button class="ix-t">One</button></div>
          <div role="listitem" class="ix-row" data-key="t2" hidden><button class="ix-t">Two</button></div>
          <div role="listitem" class="ix-row" data-key="t3"><button class="ix-t">Three</button></div>
        </div>
      </div>
    </div>
  </div></section>
  <section data-pane="initiatives"><div class="pane-body" hidden>
    <table><tbody><tr data-init="i1"><td><button class="ini-go">›</button></td></tr></tbody></table>
  </div></section>`;

afterEach(() => {
  document.body.innerHTML = "";
});

describe("row navigation", () => {
  it("stops at the outside work summary and only visits its rows when expanded", () => {
    const root = mount(`
      <section data-pane="flow"><div class="pane-body">
        <ul>
          <li class="fq-row" data-key="alpha">Primary</li>
          <li class="fq-outside"><details>
            <summary>Outside work</summary>
            <ul><li class="fq-row" data-key="beta">External</li></ul>
          </details></li>
        </ul>
      </div></section>
    `);
    const first = root.querySelector(".fq-row");
    const summary = root.querySelector("summary")!;
    expect(moveRow(root, first, 1)).toBe(summary);
    expect(moveRow(root, summary, 1)).toBe(summary);
    summary.click();
    expect(moveRow(root, summary, 1)?.dataset.key).toBe("beta");
  });

  it("orders panes Needs you first and skips hidden bodies", () => {
    const root = mount(BOARD);
    expect(paneBodies(root).map((b) => b.closest<HTMLElement>("[data-pane]")?.dataset.pane)).toEqual(["needs", "issues", "prs"]);
  });

  it("skips a pane the dock hides behind a maximized one", () => {
    const root = mount(BOARD);
    root.querySelector<HTMLElement>('[data-pane="needs"]')?.style.setProperty("visibility", "hidden");
    root.querySelector<HTMLElement>(".pr-hd")?.focus();
    expect(moveRow(root, document.activeElement, 1)?.dataset.key).toBe("p1");
    expect(moveRow(root, document.body, 1)?.textContent).toBe("Sync engine");
  });

  it("starts in Needs you when nothing has focus", () => {
    const root = mount(BOARD);
    const el = moveRow(root, document.body, 1);
    expect(el?.textContent).toBe("A");
    expect(document.activeElement).toBe(el);
  });

  it("walks one list, stopping on group headers and skipping hidden rows", () => {
    const root = mount(BOARD);
    const body = root.querySelector<HTMLElement>('[data-pane="issues"] .pane-body');
    expect(body && stopsIn(body).map((s) => s.dataset.key ?? s.textContent)).toEqual(["Sync engine", "t1", "t3"]);
    const head = root.querySelector<HTMLElement>(".ix-hd");
    head?.focus();
    expect(moveRow(root, document.activeElement, 1)?.dataset.key).toBe("t1");
    expect(moveRow(root, document.activeElement, 1)?.dataset.key).toBe("t3");
    expect(moveRow(root, document.activeElement, 1)?.dataset.key).toBe("t3");
    expect(moveRow(root, document.activeElement, -1)?.dataset.key).toBe("t1");
  });

  it("stops on New issues group headers and finds the first row past them", () => {
    const root = mount(`
      <section data-pane="newIssues"><div class="pane-body"><div role="list" class="ni-list">
        <div role="listitem" class="ni-hd">acme/widgets</div>
        <div role="listitem" class="ni-row" data-key="n1"><button class="ni-t">One</button></div>
        <div role="listitem" class="ni-row" data-key="n2" data-gone=""></div>
        <div role="listitem" class="ni-hd">acme/gizmo</div>
        <div role="listitem" class="ni-row" data-key="n3"><button class="ni-t">Three</button></div>
      </div></div></section>`);
    const body = root.querySelector<HTMLElement>(".pane-body")!;
    expect(stopsIn(body).map((s) => s.dataset.key ?? s.textContent)).toEqual(["acme/widgets", "n1", "acme/gizmo", "n3"]);
    expect(firstRow(body)?.dataset.key).toBe("n1");
    root.querySelector<HTMLElement>(".ni-t")?.focus();
    expect(moveRow(root, document.activeElement, -1)?.textContent).toBe("acme/widgets");
    expect(document.activeElement).toHaveClass("ni-hd");
    expect(moveRow(root, document.activeElement, 1)?.dataset.key).toBe("n1");
    expect(moveRow(root, document.activeElement, 1)?.textContent).toBe("acme/gizmo");
  });

  it("enters the list of the pane whose header has focus", () => {
    const root = mount(BOARD);
    root.querySelector<HTMLElement>('[data-pane="issues"] .pane-btn')?.focus();
    expect(moveRow(root, document.activeElement, 1)?.textContent).toBe("Sync engine");
  });

  it("moves from a control inside a row to the next row", () => {
    const root = mount(BOARD);
    root.querySelector<HTMLElement>('[data-key="t1"] .ix-t')?.focus();
    expect(moveRow(root, document.activeElement, 1)?.dataset.key).toBe("t3");
  });

  it("moves from project details relative to the owner without adding another stop", () => {
    const root = mount(`
      <section data-pane="initiatives"><div class="pane-body"><table><tbody>
        <tr data-init="first"><td>First</td></tr>
        <tr data-init="a"><td>A</td></tr>
        <tr data-init="b"><td>B</td></tr>
        <tr class="ini-details" data-key="b"><td><button>Collapse</button></td></tr>
        <tr data-init="c"><td>C</td></tr>
      </tbody></table></div></section>`);
    const button = root.querySelector("button")!;
    expect(stopsIn(root).map(el => el.dataset.init)).toEqual(["first", "a", "b", "c"]);
    expect(moveRow(root, button, 1)?.dataset.init).toBe("c");
    expect(moveRow(root, button, -1)?.dataset.init).toBe("a");
  });

  it("makes a row focusable and finds its opener", () => {
    const root = mount(BOARD);
    root.querySelector<HTMLElement>(".pr-hd")?.focus();
    const row = moveRow(root, document.activeElement, 1);
    expect(row?.tabIndex).toBe(-1);
    expect(row && openerOf(row)?.className).toBe("pr-t");
  });
});

describe("useRowNav", () => {
  it("moves with j and k, opens a row with Enter and a card with Space", () => {
    const root = mount(BOARD);
    const cards: string[] = [];
    const opened: string[] = [];
    root.querySelector(".pr-t")?.addEventListener("click", () => opened.push("pr"));
    const { unmount } = renderHook(() => useRowNav((id) => cards.push(id)));
    root.querySelectorAll<HTMLElement>("article.nc").forEach((el, i) => (el.dataset.card = `c${i}`));
    fireEvent.keyDown(document.body, { key: "j" });
    expect(document.activeElement?.textContent).toBe("A");
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: "j" });
    expect(document.activeElement?.textContent).toBe("B");
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: " " });
    expect(cards).toEqual(["c1"]);
    root.querySelector<HTMLElement>(".pr-hd")?.focus();
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: "j" });
    fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Enter" });
    expect(opened).toEqual(["pr"]);
    unmount();
  });

  it("stays off while typing or with a modifier", () => {
    const root = mount(`${BOARD}<input id="q">`);
    renderHook(() => useRowNav(() => {}));
    const q = root.querySelector<HTMLInputElement>("#q");
    q?.focus();
    fireEvent.keyDown(q as HTMLInputElement, { key: "j" });
    expect(document.activeElement).toBe(q);
    fireEvent.keyDown(document.body, { key: "j", ctrlKey: true });
    expect(document.activeElement).toBe(q);
  });
});
