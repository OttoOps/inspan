import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

function cases(suites, path = []) {
  return suites.flatMap(({ title, specs, suites = [] }) => {
    const here = [...path, title];
    return [
      ...specs.flatMap((spec) => spec.tests.map(({ projectName }) => JSON.stringify([projectName, ...here, spec.title]))),
      ...cases(suites, here),
    ];
  });
}

test("the six CI shards evenly split every desktop and phone case exactly once", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "board-shards-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  function list(...args) {
    const report = join(dir, "cases.json");
    execFileSync(process.execPath, [fileURLToPath(import.meta.resolve("@playwright/test/cli")), "test", "--list", "--add-reporter=json", ...args], {
      env: { ...process.env, CI: "1", PLAYWRIGHT_JSON_OUTPUT_FILE: report, PLAYWRIGHT_HTML_OUTPUT_DIR: join(dir, "html") },
      stdio: ["ignore", "ignore", "inherit"],
    });
    return cases(JSON.parse(readFileSync(report, "utf8")).suites);
  }

  const all = list();
  const shards = [1, 2, 3, 4, 5, 6].map((i) => list(`--shard=${i}/6`));
  const projects = new Set(all.map((key) => JSON.parse(key)[0]));
  assert.deepEqual(projects, new Set(["desktop", "phone"]));
  assert.equal(new Set(all).size, all.length);
  assert.deepEqual(shards.flat().sort(), all.sort());
  for (const project of projects) {
    const counts = shards.map((shard) => shard.filter((key) => JSON.parse(key)[0] === project).length);
    assert.ok(Math.min(...counts) > 0 && Math.max(...counts) - Math.min(...counts) <= 1, `${project} cases per shard: ${counts.join(", ")}`);
  }
});
