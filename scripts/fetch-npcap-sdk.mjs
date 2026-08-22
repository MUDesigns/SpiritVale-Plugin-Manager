/**
 * Download Npcap SDK into tools/npcap-sdk for linking the Rust pcap crate.
 * Run from repo root: node scripts/fetch-npcap-sdk.mjs
 */
import { createWriteStream, existsSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { pipeline } from "node:stream/promises";
import { execFileSync } from "node:child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const root = join(__dirname, "..");
const dest = join(root, "tools", "npcap-sdk");
const marker = join(dest, "Lib", "x64", "wpcap.lib");
const url = "https://npcap.com/dist/npcap-sdk-1.15.zip";

if (existsSync(marker)) {
  console.log("Npcap SDK already present at", dest);
  process.exit(0);
}

mkdirSync(dest, { recursive: true });
const zipPath = join(root, "tools", "npcap-sdk.zip");
console.log("Downloading", url);
const res = await fetch(url);
if (!res.ok) throw new Error(`Download failed: ${res.status}`);
await pipeline(res.body, createWriteStream(zipPath));
console.log("Extracting…");
execFileSync(
  "powershell",
  [
    "-NoProfile",
    "-Command",
    `Expand-Archive -LiteralPath '${zipPath}' -DestinationPath '${dest}' -Force`,
  ],
  { stdio: "inherit" },
);
if (!existsSync(marker)) {
  throw new Error(`Extracted SDK missing ${marker}`);
}
console.log("OK:", marker);
