# SpiritVale Plugin Manager

Tauri 2 desktop app that installs overlay **web packs**, owns Npcap capture/decode, and loads enabled plugins into transparent always-on-top webviews.

## AppData layout

`%APPDATA%\SpiritValePluginManager\` (override with `SPIRITVALE_PM_APPDATA`):

```
library\          # imported plugin zips
plugins\{id}\     # extracted web packs (manifest.json + index.html + assets)
config\           # manager/plugin config files
registry.json
settings.json
```

## Develop

```bash
npm install
npm run tauri -- dev
```

## User-like build / smoke

```bash
npm run smoke:userlike
```

Builds plugin zips, runs `tauri build`, installs zips into a temp AppData tree, prints the smoke checklist, and launches the built exe.

Skip rebuilds with `npm run smoke:userlike -- --skip-build` after artifacts exist.

## Write a plugin

Guides and copy-paste examples: [SpiritVale-Plugin-Devkit](https://github.com/MUDesigns/SpiritVale-Plugin-Devkit).

## Related repos

- `SpiritVale-Plugin-SDK`
- `SpiritVale-Plugin-Devkit`
- `SpiritVale-Plugin-CooldownManager`
- `SpiritVale-Plugin-PlayerNameplate`
- `SpiritVale-Plugin-DpsMeter`
- `SpiritVale-Plugin-DiscordRpc`
