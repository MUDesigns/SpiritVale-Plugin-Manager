import { readFile, readdir } from "node:fs/promises";
import path from "node:path";

const root = path.resolve("X:/projects/SpiritVale-Plugin-Manager");
const catalog = JSON.parse(
  await readFile(path.join(root, "src-tauri/resources/status-catalog.json"), "utf8"),
);
const spriteDir = path.join(root, "src-tauri/resources/sprites");
const files = (await readdir(spriteDir)).filter((f) => f.toLowerCase().endsWith(".png"));
const stems = new Set(files.map((f) => path.parse(f).name.toLowerCase()));
const compact = (s) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

function packed(id) {
  if (!id) return false;
  const key = id.toLowerCase();
  return stems.has(key) || stems.has(compact(id));
}

const missingSpriteId = [];
const missingFile = [];
const ok = [];
for (const row of catalog) {
  if (!row.spriteId) {
    missingSpriteId.push(row);
    continue;
  }
  if (!packed(row.spriteId)) {
    missingFile.push(row);
    continue;
  }
  ok.push(row);
}

console.log(`catalog=${catalog.length} packedPngs=${files.length}`);
console.log(`ok=${ok.length} nullSpriteId=${missingSpriteId.length} spriteIdNotPacked=${missingFile.length}`);
console.log("\n--- null spriteId ---");
for (const r of missingSpriteId) console.log(`${r.id}\t${r.displayName}`);
console.log("\n--- spriteId not packed ---");
for (const r of missingFile) console.log(`${r.id}\t${r.displayName}\t${r.spriteId}`);
