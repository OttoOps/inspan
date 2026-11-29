import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const sha = (text) => crypto.createHash("sha256").update(text).digest("hex").slice(0, 16);

function treeText(dir) {
  return fs
    .readdirSync(dir, { recursive: true })
    .map(String)
    .sort()
    .filter((rel) => fs.statSync(path.join(dir, rel)).isFile())
    .map((rel) => `${rel}\0${fs.readFileSync(path.join(dir, rel), "utf8")}`)
    .join("\0");
}

export function fingerprints({ variant, tasksText, fixturesDir }) {
  return { variant: sha(JSON.stringify(variant)), tasks: sha(tasksText), fixtures: sha(treeText(fixturesDir)) };
}

export function changedInputs(old, now) {
  const keys = ["variant", "model", "effort"].filter((k) => old[k] !== now[k]);
  keys.push(...Object.keys(now.inputs).filter((k) => old.inputs?.[k] !== now.inputs[k]).map((k) => `${k} inputs`));
  return keys;
}
