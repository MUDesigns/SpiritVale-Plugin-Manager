/**
 * User-like smoke path:
 * 1) Build plugin release zips
 * 2) Build Plugin Manager (tauri build)
 * 3) Install zips into a fresh SPIRITVALE_PM_APPDATA tree the same way Import would
 * 4) Print checklist + launch the built exe (non-interactive)
 */
import { spawn } from "node:child_process";
import {
  copyFile,
  mkdir,
  readdir,
  rm,
  writeFile,
} from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { existsSync } from "node:fs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const managerRoot = path.resolve(__dirname, "..");
const projectsRoot = path.resolve(managerRoot, "..");

const PLUGIN_REPOS = [
  "SpiritVale-Plugin-CooldownManager",
  "SpiritVale-Plugin-PlayerNameplate",
  "SpiritVale-Plugin-DpsMeter",
];

function run(cmd, args, cwd, env = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, {
      cwd,
      stdio: "inherit",
      shell: process.platform === "win32",
      env: { ...process.env, ...env },
    });
    child.on("exit", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${cmd} ${args.join(" ")} exited ${code}`));
    });
  });
}

async function packPlugins() {
  for (const repo of PLUGIN_REPOS) {
    const root = path.join(projectsRoot, repo);
    console.log(`\n== Building plugin ${repo} ==`);
    await run("npm", ["install"], root);
    await run("npm", ["run", "build"], root);
    await run("npm", ["run", "pack"], root);
  }
}

async function findPluginZips() {
  const zips = [];
  for (const repo of PLUGIN_REPOS) {
    const releaseDir = path.join(projectsRoot, repo, "dist-release");
    if (!existsSync(releaseDir)) continue;
    for (const name of await readdir(releaseDir)) {
      if (name.endsWith(".zip")) {
        zips.push(path.join(releaseDir, name));
      }
    }
  }
  return zips;
}

async function buildManager() {
  console.log("\n== Building Plugin Manager (tauri build) ==");
  await run("npm", ["install"], managerRoot);
  await run("npm", ["run", "tauri", "--", "build"], managerRoot);
}

function findBuiltExe() {
  const candidates = [
    path.join(
      managerRoot,
      "src-tauri",
      "target",
      "release",
      "SpiritVale Plugin Manager.exe",
    ),
    path.join(
      managerRoot,
      "src-tauri",
      "target",
      "release",
      "spiritvale-plugin-manager.exe",
    ),
  ];
  for (const c of candidates) {
    if (existsSync(c)) return c;
  }
  return null;
}

async function installZipsLikeUser(appData, zips) {
  const library = path.join(appData, "library");
  const plugins = path.join(appData, "plugins");
  await mkdir(library, { recursive: true });
  await mkdir(plugins, { recursive: true });

  const registry = { mods: [] };
  for (const zipPath of zips) {
    const base = path.basename(zipPath);
    const id = base.replace(/\.zip$/i, "").toLowerCase();
    const destZip = path.join(library, base);
    await copyFile(zipPath, destZip);

    const extractTo = path.join(plugins, id);
    await rm(extractTo, { recursive: true, force: true });
    await mkdir(extractTo, { recursive: true });

    // Expand zip; archive root is usually {catalogId}/...
    await run(
      "powershell",
      [
        "-NoProfile",
        "-Command",
        `Expand-Archive -LiteralPath '${zipPath.replace(/'/g, "''")}' -DestinationPath '${extractTo.replace(/'/g, "''")}' -Force`,
      ],
      managerRoot,
    );

    // If Expand created plugins/{id}/{id}/manifest.json, hoist one level.
    const nested = path.join(extractTo, id);
    const nestedManifest = path.join(nested, "manifest.json");
    const directManifest = path.join(extractTo, "manifest.json");
    if (existsSync(nestedManifest) && !existsSync(directManifest)) {
      const entries = await readdir(nested);
      for (const entry of entries) {
        await run(
          "powershell",
          [
            "-NoProfile",
            "-Command",
            `Move-Item -LiteralPath '${path.join(nested, entry).replace(/'/g, "''")}' -Destination '${extractTo.replace(/'/g, "''")}' -Force`,
          ],
          managerRoot,
        );
      }
      await rm(nested, { recursive: true, force: true });
    }

    if (!existsSync(path.join(extractTo, "manifest.json"))) {
      throw new Error(`Install failed for ${base}: missing manifest.json under ${extractTo}`);
    }

    registry.mods.push({
      id,
      name: id,
      zipFile: base,
      installedAt: new Date().toISOString(),
      installedPaths: [`${id}/manifest.json`],
      installRoot: `plugins/${id}`,
    });
  }

  await writeFile(
    path.join(appData, "registry.json"),
    `${JSON.stringify(registry, null, 2)}\n`,
    "utf8",
  );
  await writeFile(
    path.join(appData, "settings.json"),
    `${JSON.stringify(
      {
        gamePath: "",
        catalogUrl: "https://www.spiritvalemods.com",
        libraryPath: library,
        onboardingComplete: true,
        acknowledgedAnnouncementId: "",
      },
      null,
      2,
    )}\n`,
    "utf8",
  );
}

async function main() {
  const skipBuild = process.argv.includes("--skip-build");
  const appData = path.join(
    os.tmpdir(),
    `spiritvale-pm-smoke-${Date.now()}`,
  );

  if (!skipBuild) {
    await packPlugins();
    await buildManager();
  }

  const zips = await findPluginZips();
  if (zips.length === 0) {
    throw new Error("No plugin zips found under dist-release/. Build plugins first.");
  }
  console.log(`\nFound ${zips.length} plugin zip(s):`);
  for (const z of zips) console.log(`  - ${z}`);

  await installZipsLikeUser(appData, zips);
  console.log(`\nTest AppData: ${appData}`);

  const exe = findBuiltExe();
  console.log("\n== Smoke checklist ==");
  console.log("[ ] Npcap gate / WinPcap-compatible status");
  console.log("[ ] Import zip / catalog SHA install");
  console.log("[ ] Deep link spiritvale://install/{id}");
  console.log("[ ] HUD show/hide on SpiritVale focus");
  console.log("[ ] Config clicks (click-through off)");
  console.log("[ ] Steam Play");
  console.log("[ ] Self-update dry-run against /api/app");
  console.log(`\nInstalled plugins into ${path.join(appData, "plugins")}`);

  if (!exe) {
    console.log("Built exe not found — run without --skip-build or build manually.");
    process.exitCode = 1;
    return;
  }

  console.log(`\nLaunching: ${exe}`);
  console.log(`SPIRITVALE_PM_APPDATA=${appData}`);
  const child = spawn(exe, [], {
    detached: true,
    stdio: "ignore",
    env: { ...process.env, SPIRITVALE_PM_APPDATA: appData },
  });
  child.unref();
  console.log("Plugin Manager launched with test AppData.");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
