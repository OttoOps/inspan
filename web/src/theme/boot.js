(() => {
  const root = document.documentElement;
  let theme = "";
  let density = "";
  let skin = "";
  let labels = "";
  try {
    theme = localStorage.getItem("t3board.theme") || "";
    density = localStorage.getItem("t3board.density") || "";
    skin = localStorage.getItem("t3board.layout") || "";
    labels = localStorage.getItem("t3board.labels") || "";
  } catch {
    theme = "";
  }
  if (skin !== "workspace" && skin !== "dispatch") {
    const meta = document.querySelector('meta[name="inspan-layout"]');
    skin = meta && meta.getAttribute("content") === "workspace" ? "workspace" : "dispatch";
  }
  const os = !window.matchMedia || window.matchMedia("(prefers-color-scheme: dark)").matches;
  const dark = theme !== "light" && (theme !== "system" || os);
  root.setAttribute("data-theme", dark ? "dark" : "light");
  root.setAttribute("data-layout", skin);
  if (density === "compact") root.setAttribute("data-density", "compact");
  if (labels === "on") root.setAttribute("data-labels", "on");
  const color = skin === "workspace" ? (dark ? "#0d1117" : "#ffffff") : dark ? "#131c2b" : "#182232";
  const tag = document.querySelector('meta[name="theme-color"]');
  if (tag) tag.setAttribute("content", color);
})();
