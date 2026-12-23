export const ROW_STOPS = [
  "article.nc:not([data-stale])",
  ".phone-pane .nc-item > .nc-jump",
  ".ini-inv-row[data-inv]",
  "tr[data-init]",
  ".ix-row[data-key]",
  ".ix-hd",
  ".ix-quiet > button",
  ".pr-row[data-key]",
  ".pr-hd",
  ".ni-hd",
  ".ni-row[data-key]:not([data-gone])",
  ".st-row[data-key]:not([data-left])",
  ".fq-row[data-key]",
  ".fq-outside > details > summary",
  ".af-row[data-key]",
  ".fin-row[data-key]",
].join(", ");

export const ROW_OPENERS: ReadonlyArray<readonly [string, string]> = [
  [".ix-row", ".ix-t"],
  [".pr-row", ".pr-t"],
  ["tr[data-init]", ".ini-go"],
  [".ini-inv-row", ".ini-inv-go"],
  [".ni-row", ".ni-t"],
  [".st-row", ".st-title"],
  [".fq-row", ".fq-t"],
  [".fin-row", "button.fin-t"],
  [".af-row", "button.af-who"],
];

const PANE_ORDER = ["needs", "initiatives", "issues", "prs", "newIssues", "flow", "graph", "runs", "routing", "activity", "finished"];

function shown(el: Element): boolean {
  return el.closest("[hidden], [inert], details:not([open]) > :not(summary)") === null && el.getAttribute("aria-hidden") !== "true";
}

function rendered(el: HTMLElement): boolean {
  return shown(el) && getComputedStyle(el).visibility !== "hidden";
}

export function paneBodies(root: ParentNode): HTMLElement[] {
  const bodies = [...root.querySelectorAll<HTMLElement>("[data-pane] .pane-body")].filter(rendered);
  const rank = (el: HTMLElement) => {
    const i = PANE_ORDER.indexOf(el.closest<HTMLElement>("[data-pane]")?.dataset.pane ?? "");
    return i < 0 ? PANE_ORDER.length : i;
  };
  return bodies.sort((a, b) => rank(a) - rank(b));
}

export function stopsIn(body: ParentNode): HTMLElement[] {
  return [...body.querySelectorAll<HTMLElement>(ROW_STOPS)].filter(shown);
}

const HEADS = ".ix-hd, .pr-hd, .ni-hd";

export function firstRow(body: ParentNode): HTMLElement | undefined {
  const all = stopsIn(body);
  return all.find((s) => !s.matches(HEADS)) ?? all[0];
}

export function stopOf(el: Element | null): HTMLElement | null {
  const details = el?.closest<HTMLElement>("tr.ini-details[data-key]");
  if (!details) return el?.closest<HTMLElement>(ROW_STOPS) ?? null;
  const owner = details.previousElementSibling;
  return owner instanceof HTMLTableRowElement && owner.dataset.init === details.dataset.key ? owner : null;
}

function currentBody(root: ParentNode, active: Element | null): HTMLElement | null {
  const bodies = paneBodies(root);
  const holder = active ? bodies.find((b) => (b.closest("[data-pane]") ?? b).contains(active)) : undefined;
  if (holder && stopsIn(holder).length) return holder;
  return bodies.find((b) => stopsIn(b).length > 0) ?? null;
}

export function startsInView(el: HTMLElement | null | undefined): boolean {
  const body = el?.closest<HTMLElement>(".pane-body");
  if (!el || !body) return false;
  const top = el.getBoundingClientRect().top;
  const b = body.getBoundingClientRect();
  return top >= b.top && top < b.bottom;
}

export function focusStop(el: HTMLElement, opts?: FocusOptions): void {
  if (el.tabIndex < 0 && !el.hasAttribute("tabindex")) el.tabIndex = -1;
  el.focus(opts);
  if (!opts?.preventScroll) el.scrollIntoView?.({ block: "nearest" });
}

export function moveRow(root: ParentNode, active: Element | null, delta: 1 | -1): HTMLElement | null {
  const body = currentBody(root, active);
  if (!body) return null;
  const all = stopsIn(body);
  const here = active && body.contains(active) ? stopOf(active) : null;
  const i = here ? all.indexOf(here) : -1;
  const next = i < 0 ? all[0] : all[Math.max(0, Math.min(all.length - 1, i + delta))];
  if (next) focusStop(next);
  return next ?? null;
}

export function edgeRow(root: ParentNode, active: Element | null, end: "first" | "last"): HTMLElement | null {
  const body = currentBody(root, active);
  if (!body) return null;
  const all = stopsIn(body);
  const to = end === "first" ? all[0] : all[all.length - 1];
  if (to) focusStop(to);
  return to ?? null;
}

export function backToList(root: ParentNode, field: HTMLElement): HTMLElement | null {
  const row = stopOf(field);
  if (row) {
    focusStop(row);
    return row;
  }
  const pane = field.closest<HTMLElement>("[data-pane]");
  const body = pane?.querySelector<HTMLElement>(".pane-body") ?? currentBody(root, null);
  const to = body ? firstRow(body) : undefined;
  if (to) focusStop(to);
  return to ?? null;
}

export function openerOf(row: HTMLElement): HTMLElement | null {
  for (const [rowSel, openSel] of ROW_OPENERS) {
    if (row.matches(rowSel)) return row.querySelector<HTMLElement>(openSel);
  }
  return null;
}
