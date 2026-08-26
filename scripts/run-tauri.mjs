import { spawn } from "node:child_process";
import path from "node:path";
import os from "node:os";
import { fileURLToPath } from "node:url";

const cargoBin = path.join(os.homedir(), ".cargo", "bin");
const pathKey = process.platform === "win32" ? "Path" : "PATH";
const current = process.env[pathKey] ?? process.env.PATH ?? "";
if (!current.toLowerCase().includes(cargoBin.toLowerCase())) {
  process.env[pathKey] = `${cargoBin}${path.delimiter}${current}`;
  process.env.PATH = process.env[pathKey];
}

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tauriCli = path.join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
const args = process.argv.slice(2);
// Cargo flags must go after `--`. Tauri CLI no longer accepts --no-default-features itself.
if (args[0] === "dev" && !args.includes("--no-default-features")) {
  if (!args.includes("--")) args.push("--");
  args.push("--no-default-features");
}
if (args[0] === "build" && !args.includes("--features")) {
  args.push("--features", "custom-protocol");
}

const child = spawn(process.execPath, [tauriCli, ...args], {
  stdio: "inherit",
  env: process.env,
});

child.on("exit", (code, signal) => {
  if (signal) process.kill(process.pid, signal);
  process.exit(code ?? 1);
});
