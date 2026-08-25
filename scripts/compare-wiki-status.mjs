import { readFile, readdir } from "node:fs/promises";
import path from "node:path";

const cdpPath =
  "C:/Users/matt0/.cursor/browser-logs/cdp-response-Runtime.evaluate-2026-08-24T12-05-21-808Z.json";
const cdp = JSON.parse(await readFile(cdpPath, "utf8"));
const rows = cdp.result.value;
const catalog = JSON.parse(
  await readFile("src-tauri/resources/status-catalog.json", "utf8"),
);
const compact = (s) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
const catByCompact = new Map();
for (const r of catalog) catByCompact.set(compact(r.id), r);
const sprites = (await readdir("src-tauri/resources/sprites"))
  .filter((f) => f.toLowerCase().endsWith(".png"))
  .map((f) => path.parse(f).name);
const spriteSet = new Set(sprites.map((s) => s.toLowerCase()));

function parse(file, slug) {
  const cs = compact(slug);
  const parts = file.split("_");
  for (let i = 1; i < parts.length; i++) {
    const id = parts.slice(0, i).join("_");
    if (compact(id) === cs) return { id, sprite: parts.slice(i).join("_") };
  }
  return { id: file, sprite: null };
}

const wikiIds = [];
const missingCatalog = [];
const missingSprite = [];
for (const r of rows) {
  const p = parse(r.file, r.slug);
  wikiIds.push({ ...p, full: r.full, slug: r.slug, alt: r.alt });
  const cat = catByCompact.get(compact(p.id));
  const packed = p.sprite && spriteSet.has(p.sprite.toLowerCase());
  const catPacked = cat?.spriteId && spriteSet.has(String(cat.spriteId).toLowerCase());
  if (!cat) missingCatalog.push({ wikiId: p.id, sprite: p.sprite, slug: r.slug, alt: r.alt, url: r.full });
  else if (!packed && !catPacked) {
    missingSprite.push({
      wikiId: p.id,
      catId: cat.id,
      wikiSprite: p.sprite,
      catSprite: cat.spriteId,
      url: r.full,
    });
  }
}
console.log("wikiIcons", rows.length, "catalog", catalog.length);
console.log("wikiId not in catalog", missingCatalog.length);
for (const x of missingCatalog) console.log("  NOCAT", x.wikiId, x.sprite, (x.alt || "").slice(0, 50));
console.log("in catalog but no packed sprite", missingSprite.length);
for (const x of missingSprite) {
  console.log("  NOSPRITE", x.wikiId, "wiki=", x.wikiSprite, "cat=", x.catSprite);
}
const catMissingWiki = catalog.filter(
  (c) => !wikiIds.some((w) => compact(w.id) === compact(c.id)),
);
console.log("catalog not on wiki page", catMissingWiki.length);
for (const c of catMissingWiki) console.log("  NOWIKI", c.id, c.displayName, c.spriteId);
await import("node:fs").then((fs) =>
  fs.writeFileSync(
    "scripts/wiki-status-map.json",
    JSON.stringify(wikiIds, null, 2),
  ),
);
