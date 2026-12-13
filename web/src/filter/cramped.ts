function spills(box: Element): boolean {
  const { left, right } = box.getBoundingClientRect();
  return [...box.children].some((el) => {
    if (!el.getClientRects().length) return false;
    const r = el.getBoundingClientRect();
    return r.left < left - 1 || r.right > right + 1;
  });
}

export function cramped(root: ParentNode): boolean {
  return [...root.querySelectorAll(".fb-ctls, .fb-facets")].some(spills);
}
