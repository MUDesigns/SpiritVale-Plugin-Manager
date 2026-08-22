# User-like smoke checklist

Run from `SpiritVale-Plugin-Manager`:

```bash
npm run smoke:userlike
# or after artifacts exist:
npm run smoke:userlike -- --skip-build
```

## Automated by the script

- Build each plugin zip (`dist-release/*.zip`)
- `tauri build` → `spiritvale-plugin-manager.exe` + NSIS installer
- Fresh `SPIRITVALE_PM_APPDATA` with library zips + extracted `plugins/{id}` + `registry.json`
- Launch built exe against that AppData

## Manual checks against the launched build

- [ ] Npcap gate shows installed + WinPcap-compatible (or download CTA)
- [ ] Library lists the three imported plugins; Enable/Disable loads overlay webviews
- [ ] Catalog browse + SHA install (staging or fixture)
- [ ] Deep link `spiritvale://install/{id}`
- [ ] HUD hides when SpiritVale is alt-tabbed; manager UI stays usable
- [ ] Config panel receives mouse when click-through is disabled
- [ ] Steam Play launches SpiritVale
- [ ] Self-update dry-run against staging `/api/app`
