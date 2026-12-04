const { chromium } = require(process.argv[2] + "/node_modules/playwright");
const fs = require("fs");
const out = process.argv[3];
const msgs = JSON.parse(fs.readFileSync(__dirname + "/msgs.json", "utf8"));
const shots = [
  ["before-prose", 47795, "prose", 1440, 1000, "dark", false],
  ["before-prose-full", 47795, "prose", 1440, 1000, "dark", true],
  ["after-prose", 47796, "prose", 1440, 1000, "dark", false],
  ["after-template", 47796, "template", 1440, 1000, "dark", false],
  ["after-template-full", 47796, "template", 1440, 1000, "dark", true],
  ["after-template-full-light", 47796, "template", 1440, 1000, "light", true],
  ["after-template-phone", 47796, "template", 390, 844, "dark", false],
];
(async () => {
  const browser = await chromium.launch();
  for (const [name, port, kind, w, hgt, scheme, full] of shots) {
    const page = await browser.newPage({ viewport: { width: w, height: hgt }, colorScheme: scheme, deviceScaleFactor: 2 });
    await page.route(/\/api\/msg\//, (r) => r.fulfill({ status: 200, json: { body: msgs[kind] } }));
    await page.route(/\/api\/cards\/[^/]+\/context$/, (r) => r.fulfill({ status: 200, json: { id: "b6", thread: "thread-e3a060d6c67e", message: msgs[kind] } }));
    await page.route((u) => !u.href.startsWith("http://127.0.0.1"), (r) => r.abort());
    await page.goto(`http://127.0.0.1:${port}/`);
    if (scheme === "light") await page.evaluate(() => document.documentElement.setAttribute("data-theme", "light"));
    const btn = page.locator('#cards [data-key="b6"] [data-part="fullbtn"]');
    await btn.waitFor({ state: "attached" });
    await btn.evaluate((b) => b.click());
    await page.waitForTimeout(600);
    if (full) await page.addStyleTag({ content: "dialog.cc-dlg { max-height: none !important; position: absolute; top: 16px; }" });
    const dlg = page.locator("#cc-dlg");
    await dlg.screenshot({ path: `${out}/${name}.png` });
    await page.close();
  }
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
