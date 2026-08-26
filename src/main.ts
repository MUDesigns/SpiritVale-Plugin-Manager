import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { getCurrent, onOpenUrl } from "@tauri-apps/plugin-deep-link";

export type Settings = {
  gamePath: string;
  catalogUrl?: string;
  libraryPath?: string;
  onboardingComplete?: boolean;
  acknowledgedAnnouncementId?: string;
  preferredCaptureDevice?: string;
  hotkeys?: HotkeyBindings;
  closeToTaskbar?: boolean;
};

export type HotkeyBindings = {
  unlockHuds: string;
  resetHudPositions: string;
  reloadPlugins: string;
  hideHuds: string;
  resetEncounter: string;
};

const DEFAULT_HOTKEYS: HotkeyBindings = {
  unlockHuds: "F2",
  resetHudPositions: "F3",
  reloadPlugins: "F4",
  hideHuds: "Ctrl+H",
  resetEncounter: "Ctrl+R",
};

const EYE_ICON = `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="2"/></svg>`;
const EYE_SLASH_ICON = `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 3l18 18M10.6 10.6a2 2 0 1 0 2.8 2.8M9.9 5.1A10.5 10.5 0 0 1 12 5c6.5 0 10 7 10 7a18.2 18.2 0 0 1-2.2 3.1M6.1 6.1C3.7 7.8 2 12 2 12s3.5 7 10 7a10.7 10.7 0 0 0 4.2-.8"/></svg>`;

type HotkeyId = keyof HotkeyBindings;

export type CaptureDeviceInfo = {
  name: string;
  description: string;
};

export type ModInfo = {
  id: string;
  name: string;
  zipFile: string;
  zipPath: string;
  sizeBytes: number;
  installed: boolean;
  installedAt: string | null;
  installedPaths: string[];
  catalogId?: string | null;
  catalogName?: string | null;
  catalogVersion?: string | null;
    catalogUpdateAvailable?: boolean;
    hudHidden?: boolean;
  };

export type CatalogCheckResult = {
  checked: number;
  updates: number;
  message: string;
};

export type AppUpdateInfo = {
  currentVersion: string;
  latestVersion: string | null;
  updateAvailable: boolean;
  changelog: string | null;
  installerUrl: string | null;
  installerFilename: string | null;
  portableUrl: string | null;
};

export type NpcapStatus = {
  installed: boolean;
  winpcapCompatible: boolean;
  message: string;
  downloadUrl: string;
};

export type CaptureStatus = {
  running: boolean;
  device: string | null;
  udpPackets: number;
  message: string;
  gameFocused: boolean;
};

export type ConfigFileInfo = {
  name: string;
  sizeBytes: number;
};

type BusyKind = "install" | "uninstall" | "remove" | "general";

/** Bump this when a new mandatory notice should re-show for everyone. */
const ANNOUNCEMENT_ID = "mods-overlays-policy-2026-08";
const ANNOUNCEMENT_DISCORD_URL =
  "https://discord.com/channels/1257586742865956875/1375332037325492264/1540099251546357801";

const els = {
  gamePath: () => document.querySelector<HTMLInputElement>("#game-path")!,
  modSearch: () => document.querySelector<HTMLInputElement>("#mod-search")!,
  modList: () => document.querySelector<HTMLElement>("#mod-list")!,
  modEmpty: () => document.querySelector<HTMLElement>("#mod-empty")!,
  bulkBar: () => document.querySelector<HTMLElement>("#bulk-bar")!,
  bulkCount: () => document.querySelector<HTMLElement>("#bulk-count")!,
  selectAll: () => document.querySelector<HTMLInputElement>("#select-all")!,
  modCount: () => document.querySelector<HTMLElement>("#mod-count span:last-child")!,
  installedCount: () =>
    document.querySelector<HTMLElement>("#installed-count span:last-child")!,
  playButton: () => document.querySelector<HTMLButtonElement>("#btn-play")!,
  playLabel: () => document.querySelector<HTMLElement>("#btn-play .play-label")!,
  gameBanner: () => document.querySelector<HTMLElement>("#game-running-banner")!,
  status: () => document.querySelector<HTMLElement>("#status-message")!,
  template: () => document.querySelector<HTMLTemplateElement>("#mod-card-template")!,
  overlay: () => document.querySelector<HTMLElement>("#loading-overlay")!,
  loadingMessage: () => document.querySelector<HTMLElement>("#loading-message")!,
  npcapInstalled: () => document.querySelector<HTMLElement>("#npcap-installed")!,
  npcapCompatible: () => document.querySelector<HTMLElement>("#npcap-compatible")!,
  npcapMessage: () => document.querySelector<HTMLElement>("#npcap-message")!,
  captureRunning: () => document.querySelector<HTMLElement>("#capture-running")!,
  captureAdapter: () => document.querySelector<HTMLSelectElement>("#capture-adapter")!,
  capturePackets: () => document.querySelector<HTMLElement>("#capture-packets")!,
  captureGameFocused: () => document.querySelector<HTMLElement>("#capture-game-focused")!,
  captureMessage: () => document.querySelector<HTMLElement>("#capture-message")!,
  captureStart: () => document.querySelector<HTMLButtonElement>("#btn-capture-start")!,
  captureStop: () => document.querySelector<HTMLButtonElement>("#btn-capture-stop")!,
  captureRefreshAdapters: () =>
    document.querySelector<HTMLButtonElement>("#btn-capture-refresh-adapters")!,
  modSettingsDialog: () => document.querySelector<HTMLElement>("#mod-settings-dialog")!,
  modSettingsName: () => document.querySelector<HTMLElement>("#mod-settings-name")!,
  checkUpdatesBtn: () => document.querySelector<HTMLButtonElement>("#btn-check-updates")!,
  updateAllBtn: () => document.querySelector<HTMLButtonElement>("#btn-update-all")!,
  announcementDialog: () => document.querySelector<HTMLElement>("#announcement-dialog")!,
  libraryPath: () => document.querySelector<HTMLInputElement>("#library-path")!,
  appAboutVersion: () => document.querySelector<HTMLElement>("#app-about-version")!,
  setupWizard: () => document.querySelector<HTMLElement>("#setup-wizard")!,
  wizardStepLabel: () => document.querySelector<HTMLElement>("#setup-wizard-step")!,
  wizardTitle: () => document.querySelector<HTMLElement>("#setup-wizard-title")!,
  wizardCopy: () => document.querySelector<HTMLElement>("#setup-wizard-copy")!,
  wizardError: () => document.querySelector<HTMLElement>("#wizard-error")!,
  wizardGamePath: () => document.querySelector<HTMLInputElement>("#wizard-game-path")!,
  wizardGameStatus: () => document.querySelector<HTMLElement>("#wizard-game-status")!,
  wizardNpcapInstalled: () => document.querySelector<HTMLElement>("#wizard-npcap-installed")!,
  wizardNpcapCompatible: () => document.querySelector<HTMLElement>("#wizard-npcap-compatible")!,
  wizardNpcapMessage: () => document.querySelector<HTMLElement>("#wizard-npcap-message")!,
  wizardLibraryPath: () => document.querySelector<HTMLInputElement>("#wizard-library-path")!,
  wizardBack: () => document.querySelector<HTMLButtonElement>("#btn-wizard-back")!,
  wizardNext: () => document.querySelector<HTMLButtonElement>("#btn-wizard-next")!,
  appUpdateBanner: () => document.querySelector<HTMLElement>("#app-update-banner")!,
  appUpdateText: () => document.querySelector<HTMLElement>("#app-update-text")!,
  configFileList: () => document.querySelector<HTMLElement>("#config-file-list")!,
  configFileEmpty: () => document.querySelector<HTMLElement>("#config-file-empty")!,
  configEditor: () => document.querySelector<HTMLTextAreaElement>("#config-editor")!,
  configEditorLabel: () => document.querySelector<HTMLElement>("#config-editor-label")!,
  configSaveBtn: () => document.querySelector<HTMLButtonElement>("#btn-config-save")!,
};

let busy = false;
let activeModId: string | null = null;
let gameRunning = false;
let allMods: ModInfo[] = [];
let npcapStatus: NpcapStatus | null = null;
let captureStatus: CaptureStatus | null = null;
let preferredCaptureDevice = "";
let captureDevices: CaptureDeviceInfo[] = [];
let suppressAdapterChange = false;
const selectedIds = new Set<string>();
const GAME_POLL_MS = 2000;
const CAPTURE_POLL_MS = 1500;
let catalogChecking = false;
let capturePollTimer = 0;
let hudsUnlocked = false;
let settingsCatalogUrl = "";
let settingsLibraryPath = "";
let onboardingComplete = false;
let acknowledgedAnnouncementId = "";
let wizardStep = 0;
let wizardLibraryPath = "";
let configFiles: ConfigFileInfo[] = [];
let activeConfigName: string | null = null;
let configDirty = false;
let configBaseline = "";
let hotkeys: HotkeyBindings = { ...DEFAULT_HOTKEYS };
let capturingHotkey: HotkeyId | null = null;
let closeToTaskbar = true;

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function setStatus(message: string, kind: "info" | "ok" | "error" = "info") {
  const el = els.status();
  el.textContent = message;
  el.classList.remove("ok", "error");
  if (kind === "ok") el.classList.add("ok");
  if (kind === "error") el.classList.add("error");
}

const MANAGER_TABS = ["plugins", "capture", "settings"] as const;
type ManagerTab = (typeof MANAGER_TABS)[number];
const MANAGER_TAB_KEY = "sv-manager-tab";

function isManagerTab(value: string | null | undefined): value is ManagerTab {
  return MANAGER_TABS.includes(value as ManagerTab);
}

function storedManagerTab(value: string | null): ManagerTab | null {
  if (isManagerTab(value)) return value;
  if (value === "game") return "settings";
  return null;
}

function setManagerTab(tab: ManagerTab) {
  if (tab !== "settings") stopHotkeyCapture();
  for (const id of MANAGER_TABS) {
    const selected = id === tab;
    const btn = document.querySelector<HTMLButtonElement>(`#tab-btn-${id}`);
    const panel = document.querySelector<HTMLElement>(`#tab-${id}`);
    if (btn) {
      btn.setAttribute("aria-selected", selected ? "true" : "false");
      btn.tabIndex = selected ? 0 : -1;
    }
    if (panel) {
      panel.hidden = !selected;
      panel.classList.toggle("is-active", selected);
    }
  }
  try {
    localStorage.setItem(MANAGER_TAB_KEY, tab);
  } catch {
    /* ignore */
  }
  if (tab === "settings") {
    setHotkeyError(null);
    syncHotkeyUi();
    void refreshLibraryPathField();
  }
}

function initManagerTabs() {
  let initial: ManagerTab = "plugins";
  try {
    const stored = storedManagerTab(localStorage.getItem(MANAGER_TAB_KEY));
    if (stored) initial = stored;
  } catch {
    /* ignore */
  }
  setManagerTab(initial);

  const tablist = document.querySelector<HTMLElement>(".tab-bar");
  tablist?.addEventListener("click", (event) => {
    const btn = (event.target as HTMLElement | null)?.closest<HTMLButtonElement>("[data-tab]");
    if (btn?.dataset.tab && isManagerTab(btn.dataset.tab)) setManagerTab(btn.dataset.tab);
  });
  tablist?.addEventListener("keydown", (event) => {
    const current = (event.target as HTMLElement | null)?.closest<HTMLButtonElement>("[data-tab]");
    if (!current?.dataset.tab || !isManagerTab(current.dataset.tab)) return;
    const index = MANAGER_TABS.indexOf(current.dataset.tab);
    let next = index;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") {
      next = (index + 1) % MANAGER_TABS.length;
    } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
      next = (index - 1 + MANAGER_TABS.length) % MANAGER_TABS.length;
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = MANAGER_TABS.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    const id = MANAGER_TABS[next];
    if (!id) return;
    setManagerTab(id);
    document.querySelector<HTMLButtonElement>(`#tab-btn-${id}`)?.focus();
  });
}

function normalizeHotkeys(value?: Partial<HotkeyBindings> | null): HotkeyBindings {
  return {
    unlockHuds: value?.unlockHuds?.trim() || DEFAULT_HOTKEYS.unlockHuds,
    resetHudPositions: value?.resetHudPositions?.trim() || DEFAULT_HOTKEYS.resetHudPositions,
    reloadPlugins: value?.reloadPlugins?.trim() || DEFAULT_HOTKEYS.reloadPlugins,
    hideHuds: value?.hideHuds?.trim() || DEFAULT_HOTKEYS.hideHuds,
    resetEncounter: value?.resetEncounter?.trim() || DEFAULT_HOTKEYS.resetEncounter,
  };
}

function codeToHotkeyToken(code: string, key: string): string | null {
  if (/^F([1-9]|1[0-2]|1[3-9]|2[0-4])$/.test(code)) return code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  const mapped: Record<string, string> = {
    Space: "Space",
    Tab: "Tab",
    Enter: "Enter",
    Escape: "Esc",
    Backspace: "Backspace",
    Delete: "Delete",
    Insert: "Insert",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Minus: "-",
    Equal: "=",
    BracketLeft: "[",
    BracketRight: "]",
    Backslash: "\\",
    Semicolon: ";",
    Quote: "'",
    Comma: ",",
    Period: ".",
    Slash: "/",
    Backquote: "`",
    NumpadAdd: "NumpadAdd",
    NumpadSubtract: "NumpadSubtract",
    NumpadMultiply: "NumpadMultiply",
    NumpadDivide: "NumpadDivide",
    NumpadDecimal: "NumpadDecimal",
    NumpadEnter: "NumpadEnter",
  };
  if (mapped[code]) return mapped[code];
  if (/^Numpad[0-9]$/.test(code)) return code;
  if (key.length === 1) return key.toUpperCase();
  return null;
}

function eventToHotkey(e: KeyboardEvent): string | null {
  if (["Control", "Shift", "Alt", "Meta", "OS"].includes(e.key)) return null;
  const token = codeToHotkeyToken(e.code, e.key);
  if (!token) return null;
  const parts: string[] = [];
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  if (e.metaKey) parts.push("Super");
  parts.push(token);
  return parts.join("+");
}

function hotkeyConflict(id: HotkeyId, binding: string): string | null {
  const needle = binding.trim().toLowerCase();
  if (!needle) return "Press a key combination.";
  for (const [otherId, value] of Object.entries(hotkeys) as [HotkeyId, string][]) {
    if (otherId === id) continue;
    if (value.trim().toLowerCase() === needle) return `${binding} is already used.`;
  }
  return null;
}

function setHotkeyError(message: string | null) {
  const el = document.querySelector<HTMLElement>("#hotkey-error");
  if (!el) return;
  el.hidden = !message;
  el.textContent = message ?? "";
}

function syncHotkeyUi() {
  for (const btn of document.querySelectorAll<HTMLButtonElement>("[data-hotkey]")) {
    const id = btn.dataset.hotkey as HotkeyId | undefined;
    if (!id || !(id in hotkeys)) continue;
    btn.classList.toggle("is-listening", capturingHotkey === id);
    btn.textContent = capturingHotkey === id ? "Press keys…" : hotkeys[id];
  }
  const unlock = document.querySelector<HTMLButtonElement>("#btn-unlock-huds");
  if (unlock) unlock.title = `${hotkeys.unlockHuds} — unlock/lock HUD drag`;
  const hide = document.querySelector<HTMLButtonElement>("#btn-hide-huds");
  if (hide) hide.title = `${hotkeys.hideHuds} — hide or show all overlay HUDs`;
  const reset = document.querySelector<HTMLButtonElement>("#btn-reset-huds");
  if (reset) reset.title = `${hotkeys.resetHudPositions} — move HUDs onto this display`;
  const reload = document.querySelector<HTMLButtonElement>("#btn-reload-plugins");
  if (reload) reload.title = `${hotkeys.reloadPlugins} — disable and re-enable installed plugins`;
}

function stopHotkeyCapture() {
  capturingHotkey = null;
  syncHotkeyUi();
}

async function persistHotkeys(next: HotkeyBindings) {
  const previous = { ...hotkeys };
  hotkeys = next;
  syncHotkeyUi();
  try {
    const settings = await invoke<Settings>("save_settings", {
      settings: settingsPayload(),
    });
    hotkeys = normalizeHotkeys(settings.hotkeys);
    syncHotkeyUi();
    setHotkeyError(null);
    setStatus("Hotkeys saved.", "ok");
  } catch (err) {
    hotkeys = previous;
    syncHotkeyUi();
    const text = err instanceof Error ? err.message : String(err);
    setHotkeyError(text);
    setStatus(text, "error");
  }
}

function syncCloseToTaskbarUi() {
  const input = document.querySelector<HTMLInputElement>("#opt-close-to-taskbar");
  if (input) input.checked = closeToTaskbar;
  const closeBtn = document.querySelector<HTMLButtonElement>("#btn-win-close");
  if (closeBtn) {
    closeBtn.title = closeToTaskbar ? "Hide to taskbar" : "Quit";
    closeBtn.setAttribute("aria-label", closeBtn.title);
  }
}

async function persistCloseToTaskbar(next: boolean) {
  closeToTaskbar = next;
  syncCloseToTaskbarUi();
  try {
    const settings = await invoke<Settings>("save_settings", {
      settings: settingsPayload(),
    });
    closeToTaskbar = settings.closeToTaskbar !== false;
    syncCloseToTaskbarUi();
    setStatus(
      closeToTaskbar
        ? "Close will hide Plugin Manager to the taskbar."
        : "Close will quit Plugin Manager.",
      "ok",
    );
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

function startHotkeyCapture(id: HotkeyId) {
  capturingHotkey = id;
  setHotkeyError(null);
  syncHotkeyUi();
}

async function toggleHudUnlock() {
  hudsUnlocked = !hudsUnlocked;
  const btn = document.querySelector<HTMLButtonElement>("#btn-unlock-huds");
  try {
    // ignore=false → overlays receive mouse (can drag / use options)
    await invoke("set_all_plugin_click_through", { ignore: !hudsUnlocked });
    if (btn) {
      btn.textContent = hudsUnlocked ? "Lock HUDs" : "Unlock HUDs";
      btn.classList.toggle("primary", hudsUnlocked);
      btn.classList.toggle("secondary", !hudsUnlocked);
    }
    setStatus(
      hudsUnlocked
        ? "HUDs unlocked — scale, drag the move bar, or open Settings on a plugin row."
        : `HUDs locked — click-through on. Press ${hotkeys.unlockHuds} or Unlock HUDs. ${hotkeys.hideHuds} hides all HUDs. ${hotkeys.resetHudPositions} resets positions. ${hotkeys.reloadPlugins} reloads plugins.`,
      "ok",
    );
  } catch (err) {
    hudsUnlocked = !hudsUnlocked;
    setStatus(err instanceof Error ? err.message : String(err), "error");
  }
}

function markHudsVisible(hidden: boolean): void {
  const btn = document.querySelector<HTMLButtonElement>("#btn-hide-huds");
  if (btn) {
    btn.textContent = hidden ? "Show HUDs" : "Hide HUDs";
    btn.classList.toggle("primary", hidden);
    btn.classList.toggle("secondary", !hidden);
  }
}

async function toggleHudVisibility(): Promise<void> {
  try {
    const hidden = await invoke<boolean>("toggle_plugin_overlays");
    markHudsVisible(hidden);
    setStatus(hidden ? `HUDs hidden — ${hotkeys.hideHuds} to show.` : "HUDs shown.", "ok");
  } catch (err) {
    setStatus(err instanceof Error ? err.message : String(err), "error");
  }
}

function markHudsUnlocked(): void {
  hudsUnlocked = true;
  const btn = document.querySelector<HTMLButtonElement>("#btn-unlock-huds");
  if (btn) {
    btn.textContent = "Lock HUDs";
    btn.classList.add("primary");
    btn.classList.remove("secondary");
  }
}

async function resetHudPositions() {
  try {
    const moved = await invoke<number>("reset_plugin_positions");
    markHudsUnlocked();
    markHudsVisible(false);
    setStatus(
      moved > 0
        ? `Reset ${moved} HUD ${moved === 1 ? "position" : "positions"} onto this display. Drag to place, then Lock HUDs.`
        : "Saved HUD positions cleared. Enable a plugin to show it on this display.",
      "ok",
    );
  } catch (err) {
    setStatus(err instanceof Error ? err.message : String(err), "error");
  }
}

function setCardLoading(modId: string | null, message: string) {
  document.querySelectorAll<HTMLElement>(".mod-row").forEach((card) => {
    const loading = card.querySelector<HTMLElement>(".mod-loading");
    const isTarget = modId !== null && card.dataset.modId === modId;
    card.classList.toggle("is-loading", isTarget);
    if (loading) {
      loading.hidden = !isTarget;
      loading.title = message;
    }
  });
}

function showLoading(message: string, kind: BusyKind, modId: string | null = null) {
  activeModId = modId;
  document.body.classList.add("is-busy");
  els.loadingMessage().textContent = message;
  const overlay = els.overlay();
  if (kind === "install" || kind === "uninstall") {
    overlay.hidden = true;
    setCardLoading(modId, message);
  } else {
    overlay.hidden = false;
    setCardLoading(modId, message);
  }
  els.playButton().disabled = true;
  setStatus(message);
}

function updateBusyProgress(message: string, modId: string | null = null) {
  activeModId = modId;
  els.loadingMessage().textContent = message;
  setCardLoading(modId, message);
  setStatus(message);
}

function hideLoading() {
  activeModId = null;
  document.body.classList.remove("is-busy");
  els.overlay().hidden = true;
  setCardLoading(null, "");
  els.playButton().disabled = gameRunning;
  syncCatalogCheckButton();
  syncCaptureButtons();
}

async function withBusy<T>(
  message: string,
  fn: () => Promise<T>,
  options: { kind?: BusyKind; modId?: string | null } = {},
): Promise<T | undefined> {
  if (busy) return;
  busy = true;
  const kind = options.kind ?? "general";
  showLoading(message, kind, options.modId ?? null);
  try {
    return await fn();
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  } finally {
    busy = false;
    hideLoading();
  }
}

function applyGameRunningUi(running: boolean, announce: boolean) {
  const wasRunning = gameRunning;
  if (wasRunning === running) return;

  gameRunning = running;
  els.gameBanner().hidden = !running;

  const playBtn = els.playButton();
  const playLabel = els.playLabel();
  playBtn.classList.toggle("now-playing", running);
  playBtn.disabled = running || busy;
  playLabel.textContent = running ? "Now Playing" : "Play";
  playBtn.title = running ? "SpiritVale is already running" : "Launch SpiritVale through Steam";

  document.querySelectorAll<HTMLElement>(".mod-row").forEach((card) => {
    const enabledToggle = card.querySelector<HTMLInputElement>(".mod-enabled");
    const removeBtn = card.querySelector<HTMLButtonElement>(".btn-remove");
    if (enabledToggle) enabledToggle.disabled = false;
    if (removeBtn) removeBtn.disabled = false;
  });

  if (!els.modSettingsDialog().hidden) {
    syncConfigDirtyUi();
  }

  if (!announce) return;

  if (running) {
    setStatus("SpiritVale is running. Overlay plugins can still be enabled or disabled.", "ok");
  } else {
    setStatus("SpiritVale closed.", "ok");
  }
}

async function refreshGameRunning(announce: boolean) {
  try {
    const running = await invoke<boolean>("is_game_running");
    applyGameRunningUi(running, announce);
  } catch {
    // Ignore transient probe failures; keep the last known state.
  }
}

function startGameWatch() {
  window.setInterval(() => {
    void refreshGameRunning(true);
  }, GAME_POLL_MS);

  window.addEventListener("focus", () => {
    void refreshGameRunning(true);
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") {
      void refreshGameRunning(true);
    }
  });
}

async function loadSettings() {
  const settings = await invoke<Settings>("get_settings");
  els.gamePath().value = settings.gamePath ?? "";
  settingsCatalogUrl = settings.catalogUrl ?? "";
  settingsLibraryPath = settings.libraryPath ?? "";
  onboardingComplete = !!settings.onboardingComplete;
  acknowledgedAnnouncementId = settings.acknowledgedAnnouncementId ?? "";
  preferredCaptureDevice = settings.preferredCaptureDevice ?? "";
  hotkeys = normalizeHotkeys(settings.hotkeys);
  closeToTaskbar = settings.closeToTaskbar !== false;
  syncCloseToTaskbarUi();
  syncHotkeyUi();
  await refreshLibraryPathField();
}

function settingsPayload(): Settings {
  return {
    gamePath: els.gamePath().value.trim(),
    catalogUrl: settingsCatalogUrl,
    libraryPath: settingsLibraryPath,
    onboardingComplete,
    acknowledgedAnnouncementId,
    preferredCaptureDevice,
    hotkeys: { ...hotkeys },
    closeToTaskbar,
  };
}

async function refreshLibraryPathField() {
  try {
    els.libraryPath().value = await invoke<string>("get_library_path");
  } catch {
    els.libraryPath().value = settingsLibraryPath;
  }
}

async function saveSettings() {
  await withBusy("Saving settings…", async () => {
    const settings = await invoke<Settings>("save_settings", {
      settings: settingsPayload(),
    });
    els.gamePath().value = settings.gamePath;
    settingsCatalogUrl = settings.catalogUrl ?? settingsCatalogUrl;
    settingsLibraryPath = settings.libraryPath ?? settingsLibraryPath;
    hotkeys = normalizeHotkeys(settings.hotkeys);
    closeToTaskbar = settings.closeToTaskbar !== false;
    syncCloseToTaskbarUi();
    syncHotkeyUi();
    setStatus("Game path saved.", "ok");
  });
}

async function detectGame() {
  await withBusy("Detecting game path…", async () => {
    const path = await invoke<string | null>("detect_game_path");
    if (!path) {
      setStatus("Could not find SpiritVale automatically.", "error");
      return;
    }
    els.gamePath().value = path;
    await invoke("save_settings", {
      settings: { ...settingsPayload(), gamePath: path },
    });
    setStatus(`Detected game at ${path}`, "ok");
  });
}

async function browseGame() {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select SpiritVale install folder",
  });
  if (typeof selected === "string") {
    els.gamePath().value = selected;
  }
}

function displayModTitle(mod: ModInfo): string {
  const catalog = mod.catalogName?.trim();
  if (catalog) return catalog;
  return mod.name;
}

function filteredMods(): ModInfo[] {
  const q = els.modSearch().value.trim().toLowerCase();
  if (!q) return allMods;
  return allMods.filter((m) => {
    const title = displayModTitle(m).toLowerCase();
    return (
      title.includes(q) ||
      m.name.toLowerCase().includes(q) ||
      m.zipFile.toLowerCase().includes(q) ||
      m.id.toLowerCase().includes(q)
    );
  });
}

function syncSelectionUi() {
  const visible = filteredMods();
  const visibleIds = visible.map((m) => m.id);
  for (const id of [...selectedIds]) {
    if (!allMods.some((m) => m.id === id)) selectedIds.delete(id);
  }

  const selectedVisible = visibleIds.filter((id) => selectedIds.has(id));
  const count = selectedIds.size;
  els.bulkBar().hidden = count === 0;
  els.bulkCount().textContent = `${count} selected`;

  const selectAll = els.selectAll();
  selectAll.checked = visible.length > 0 && selectedVisible.length === visible.length;
  selectAll.indeterminate =
    selectedVisible.length > 0 && selectedVisible.length < visible.length;
}

function setModSelected(id: string, selected: boolean) {
  if (selected) selectedIds.add(id);
  else selectedIds.delete(id);
  syncSelectionUi();
}

function setActionSlot(button: HTMLButtonElement, visible: boolean, title: string) {
  button.classList.toggle("is-slot-empty", !visible);
  button.title = title;
  button.setAttribute("aria-hidden", visible ? "false" : "true");
  if (visible) {
    button.removeAttribute("tabindex");
    button.setAttribute("aria-label", title);
  } else {
    button.tabIndex = -1;
    button.removeAttribute("aria-label");
  }
}

function renderMods(mods: ModInfo[]) {
  const list = els.modList();
  const empty = els.modEmpty();
  list.innerHTML = "";
  empty.hidden = true;
  empty.innerHTML = "";

  els.modCount().textContent = `${allMods.length} plugin${allMods.length === 1 ? "" : "s"}`;
  const installed = allMods.filter((m) => m.installed).length;
  els.installedCount().textContent = `${installed} enabled`;
  syncUpdateAllButton();

  if (allMods.length === 0) {
    empty.hidden = false;
    empty.innerHTML = `
      <strong>No plugins in library yet</strong>
      Import a .zip, or drop one into your library folder and hit refresh.
      <div class="hint" id="mod-empty-path" style="margin-top:8px;word-break:break-all"></div>`;
    void invoke<string>("get_library_path")
      .then((path) => {
        const hint = document.querySelector("#mod-empty-path");
        if (hint) hint.textContent = path;
      })
      .catch(() => {});
    selectedIds.clear();
    syncSelectionUi();
    syncUpdateAllButton();
    return;
  }

  if (mods.length === 0) {
    empty.hidden = false;
    empty.innerHTML = `
      <strong>No matching plugins</strong>
      Try a different search term.`;
    syncSelectionUi();
    return;
  }

  const template = els.template();
  for (const mod of mods) {
    const node = template.content.cloneNode(true) as DocumentFragment;
    const card = node.querySelector<HTMLElement>(".mod-row")!;
    const name = node.querySelector<HTMLButtonElement>(".mod-name")!;
    const files = node.querySelector<HTMLElement>(".mod-files")!;
    const catalogMeta = node.querySelector<HTMLElement>(".mod-catalog-meta")!;
    const updateBadge = node.querySelector<HTMLElement>(".update-badge")!;
    const size = node.querySelector(".mod-size")!;
    const selectToggle = node.querySelector<HTMLInputElement>(".mod-select")!;
    const enabledToggle = node.querySelector<HTMLInputElement>(".mod-enabled")!;
    const removeBtn = node.querySelector<HTMLButtonElement>(".btn-remove")!;
    const updateBtn = node.querySelector<HTMLButtonElement>(".btn-update")!;
    const settingsBtn = node.querySelector<HTMLButtonElement>(".btn-mod-settings")!;
    const hideBtn = node.querySelector<HTMLButtonElement>(".btn-hud-visibility")!;

    card.dataset.modId = mod.id;
    name.textContent = displayModTitle(mod);
    const catalogPageId = mod.catalogId || undefined;
    name.classList.toggle("is-link", !!catalogPageId);
    name.disabled = !catalogPageId;
    name.title = catalogPageId
      ? "Open on spiritvalemods.com"
      : displayModTitle(mod);
    size.textContent = formatBytes(mod.sizeBytes);
    card.classList.toggle("installed", mod.installed);
    card.classList.toggle("is-selected", selectedIds.has(mod.id));
    card.classList.toggle("is-hud-hidden", !!mod.hudHidden && mod.installed);
    const catalogHosted = !!mod.catalogId;
    const showCatalogUpdate = !!mod.catalogUpdateAvailable;
    const showUpdate = showCatalogUpdate;
    card.classList.toggle("has-catalog-update", showCatalogUpdate);

    if (mod.installed && mod.installedPaths.length > 0) {
      const preview = mod.installedPaths.slice(0, 2).join(", ");
      const more =
        mod.installedPaths.length > 2
          ? ` (+${mod.installedPaths.length - 2} more)`
          : "";
      files.textContent = preview + more;
      files.title = mod.installedPaths.join("\n");
    } else {
      files.textContent = mod.zipFile;
      files.title = mod.zipFile;
    }

    updateBadge.hidden = !showCatalogUpdate;
    setActionSlot(updateBtn, showUpdate, "Update from catalog");
    settingsBtn.title = "Open this plugin's overlay options";
    settingsBtn.setAttribute("aria-label", settingsBtn.title);
    hideBtn.disabled = !mod.installed;
    hideBtn.classList.toggle("is-hidden", !!mod.hudHidden);
    hideBtn.innerHTML = mod.hudHidden ? EYE_SLASH_ICON : EYE_ICON;
    hideBtn.title = !mod.installed
      ? "Enable the plugin first"
      : mod.hudHidden
        ? "Show this HUD"
        : "Hide this HUD";
    hideBtn.setAttribute("aria-label", hideBtn.title);

    if (catalogHosted) {
      const version = mod.catalogVersion ? ` · v${mod.catalogVersion}` : "";
      catalogMeta.hidden = false;
      catalogMeta.textContent = showCatalogUpdate
        ? `Catalog update available${version}`
        : `Catalog${version}`;
    } else {
      catalogMeta.hidden = true;
      catalogMeta.textContent = "";
    }

    selectToggle.checked = selectedIds.has(mod.id);
    enabledToggle.checked = mod.installed;
    enabledToggle.disabled = false;
    removeBtn.disabled = false;
    updateBtn.disabled = false;
    enabledToggle.title = mod.installed ? "Disable plugin" : "Enable plugin";
    if (mod.installed) {
      removeBtn.title = "Remove from library";
    }

    selectToggle.addEventListener("change", () => {
      setModSelected(mod.id, selectToggle.checked);
      card.classList.toggle("is-selected", selectToggle.checked);
    });
    enabledToggle.addEventListener("change", () => {
      void setModEnabled(mod.id, displayModTitle(mod), enabledToggle.checked, enabledToggle);
    });
    removeBtn.addEventListener("click", () => removeMod(mod.id, displayModTitle(mod), mod.installed));
    updateBtn.addEventListener("click", () => {
      void updateCatalogMod(mod);
    });
    settingsBtn.addEventListener("click", () => {
      void openPluginHudSettings(mod);
    });
    hideBtn.addEventListener("click", () => {
      void togglePluginHudHidden(mod);
    });
    name.addEventListener("click", () => {
      void openCatalogModPage(mod);
    });

    list.appendChild(node);
  }

  syncSelectionUi();
  syncCatalogCheckButton();

  if (busy && activeModId) {
    setCardLoading(activeModId, els.loadingMessage().textContent || "Working…");
  }
}

function catalogModsNeedingUpdate(): ModInfo[] {
  return allMods.filter((mod) => !!mod.catalogId && !!mod.catalogUpdateAvailable);
}

function syncUpdateAllButton() {
  const btn = els.updateAllBtn();
  const pending = catalogModsNeedingUpdate();
  btn.hidden = pending.length === 0;
  btn.textContent =
    pending.length > 1 ? `Update All (${pending.length})` : "Update All";
}

function syncCatalogCheckButton() {
  const btn = els.checkUpdatesBtn();
  if (!btn) return;
  btn.disabled = catalogChecking;
  btn.classList.toggle("is-checking", catalogChecking);
}

async function checkAllUpdates() {
  if (catalogChecking) return;
  catalogChecking = true;
  syncCatalogCheckButton();
  setStatus("Checking catalog…");
  try {
    const catalog = await invoke<CatalogCheckResult>("check_catalog_updates");
    await refreshMods();
    setStatus(catalog.message, catalog.updates > 0 ? "error" : "ok");
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  } finally {
    catalogChecking = false;
    syncCatalogCheckButton();
  }
}

const handledManagerInstalls = new Set<string>();

function parseManagerInstallId(raw: string): string | null {
  try {
    const url = new URL(raw.trim());
    if (url.protocol.toLowerCase() !== "spiritvale:") return null;
    const parts = [url.host, ...url.pathname.split("/")].filter(Boolean);
    if (parts[0].toLowerCase() !== "install" || !parts[1]) return null;
    const id = decodeURIComponent(parts[1]).toLowerCase();
    if (!/^[a-z0-9][a-z0-9-]{0,127}$/.test(id)) return null;
    return id;
  } catch {
    return null;
  }
}

async function installFromManagerLink(id: string): Promise<boolean> {
  const imported = await withBusy("Installing catalog plugin…", async () => {
    const imported = await invoke<ModInfo>("install_from_catalog", { id });
    await refreshMods();
    setStatus(`Installed and enabled ${displayModTitle(imported)}.`, "ok");
    return imported;
  });
  return !!imported;
}

async function handleManagerOpenUrls(urls: string[]) {
  const ids = [...new Set(urls.map(parseManagerInstallId).filter((id): id is string => !!id))];
  for (const id of ids) {
    if (handledManagerInstalls.has(id)) continue;
    handledManagerInstalls.add(id);
    const ok = await installFromManagerLink(id);
    if (ok) {
      window.setTimeout(() => handledManagerInstalls.delete(id), 4000);
    } else {
      handledManagerInstalls.delete(id);
    }
  }
}

async function updateCatalogMod(mod: ModInfo) {
  if (!mod.catalogId) {
    setStatus("This plugin is not in the catalog.", "error");
    return;
  }
  const title = displayModTitle(mod);
  const ok = await ask(`Update "${title}" from the catalog? Enabled plugins will be reinstalled.`, {
    title: "Update plugin",
    kind: "info",
  });
  if (!ok) return;
  await withBusy(`Updating ${title}…`, async () => {
    await invoke("update_catalog_mod", { id: mod.id });
    await refreshMods();
    setStatus(`Updated ${title}.`, "ok");
  });
}

async function openCatalogWebsite() {
  try {
    await invoke("open_catalog_website");
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

async function openCatalogModPage(mod: ModInfo) {
  const id = mod.catalogId?.trim();
  if (!id) return;
  try {
    await invoke("open_catalog_mod_page", { id });
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

async function updateAllCatalogMods() {
  const targets = catalogModsNeedingUpdate();
  if (targets.length === 0) {
    setStatus("No catalog updates are available.", "ok");
    return;
  }
  const ok = await ask(
    `Update ${targets.length} plugin${targets.length === 1 ? "" : "s"} from the catalog? Enabled plugins will be reinstalled.`,
    {
      title: "Update all plugins",
      kind: "info",
    },
  );
  if (!ok) return;
  await withBusy("Updating plugins from catalog…", async () => {
    for (let i = 0; i < targets.length; i++) {
      const mod = targets[i];
      updateBusyProgress(
        `Updating ${displayModTitle(mod)} (${i + 1}/${targets.length})…`,
        mod.id,
      );
      await invoke("update_catalog_mod", { id: mod.id });
    }
    await refreshMods();
    setStatus(
      targets.length === 1
        ? `Updated ${displayModTitle(targets[0])}.`
        : `Updated ${targets.length} plugins.`,
      "ok",
    );
  });
}

function renderAppUpdate(info: AppUpdateInfo) {
  const banner = els.appUpdateBanner();
  if (!info.updateAvailable) {
    banner.hidden = true;
    return;
  }
  banner.hidden = false;
  const latest = info.latestVersion ?? "";
  const log = info.changelog ? ` ${info.changelog}` : "";
  els.appUpdateText().textContent = `Version ${latest} is ready.${log}`;
}

async function checkAppUpdateQuiet() {
  try {
    const info = await invoke<AppUpdateInfo>("check_app_update");
    renderAppUpdate(info);
  } catch {
    els.appUpdateBanner().hidden = true;
  }
}

async function installAppUpdate() {
  const go = await ask("Download and run the latest Plugin Manager installer? The app will quit after the installer starts.", {
    title: "Update Plugin Manager",
    kind: "info",
  });
  if (!go) return;
  await withBusy("Downloading Plugin Manager update…", async () => {
    const path = await invoke<string>("install_app_update");
    if (path.toLowerCase().endsWith(".zip")) {
      await invoke("open_path", { path });
      setStatus("No installer was published. Opened the portable zip download.", "ok");
      return;
    }
    setStatus("Installer started. Close this window if it does not exit automatically.", "ok");
    await invoke("quit_app");
  });
}

async function loadModConfigFiles(modId: string) {
  try {
    configFiles = await invoke<ConfigFileInfo[]>("list_mod_config_files", { id: modId });
  } catch (err) {
    configFiles = [];
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }

  activeConfigName = null;
  configBaseline = "";
  configDirty = false;
  const editor = els.configEditor();
  editor.value = "";
  editor.disabled = true;
  renderConfigFileList();
  syncConfigDirtyUi();

  if (configFiles[0]) {
    await selectConfigFile(configFiles[0].name);
  }
}

async function togglePluginHudHidden(mod: ModInfo) {
  if (!mod.installed) {
    setStatus("Enable the plugin first, then hide or show its HUD.", "error");
    return;
  }
  const next = !mod.hudHidden;
  try {
    const hidden = await invoke<boolean>("set_plugin_hud_hidden", {
      id: mod.id,
      hidden: next,
    });
    mod.hudHidden = hidden;
    const card = document.querySelector<HTMLElement>(`.mod-row[data-mod-id="${CSS.escape(mod.id)}"]`);
    if (card) {
      card.classList.toggle("is-hud-hidden", hidden);
      const hideBtn = card.querySelector<HTMLButtonElement>(".btn-hud-visibility");
      if (hideBtn) {
        hideBtn.classList.toggle("is-hidden", hidden);
        hideBtn.innerHTML = hidden ? EYE_SLASH_ICON : EYE_ICON;
        hideBtn.title = hidden ? "Show this HUD" : "Hide this HUD";
        hideBtn.setAttribute("aria-label", hideBtn.title);
      }
    }
    setStatus(
      hidden
        ? `Hid ${displayModTitle(mod)}. Click the eye to show it again.`
        : `Showing ${displayModTitle(mod)}.`,
      "ok",
    );
  } catch (err) {
    setStatus(err instanceof Error ? err.message : String(err), "error");
  }
}

async function openPluginHudSettings(mod: ModInfo) {
  if (!mod.installed) {
    setStatus("Enable the plugin first, then open Settings.", "error");
    return;
  }
  const tryOpen = () => invoke("open_plugin_settings", { id: mod.id });
  try {
    try {
      await tryOpen();
    } catch {
      await new Promise((resolve) => window.setTimeout(resolve, 400));
      await tryOpen();
    }
    hudsUnlocked = true;
    const btn = document.querySelector<HTMLButtonElement>("#btn-unlock-huds");
    if (btn) {
      btn.textContent = "Lock HUDs";
      btn.classList.toggle("primary", true);
      btn.classList.toggle("secondary", false);
    }
    setStatus(`Opened overlay options for ${displayModTitle(mod)}.`, "ok");
  } catch (err) {
    try {
      const files = await invoke<ConfigFileInfo[]>("list_mod_config_files", { id: mod.id });
      if (files.length > 0) {
        await openModSettingsDialog(mod);
        return;
      }
    } catch {
      /* show the overlay error */
    }
    setStatus(err instanceof Error ? err.message : String(err), "error");
  }
}

async function openModSettingsDialog(mod: ModInfo) {
  els.modSettingsName().textContent = displayModTitle(mod);
  els.modSettingsDialog().hidden = false;
  await loadModConfigFiles(mod.id);
}

async function closeModSettingsDialog() {
  if (configDirty) {
    const discard = await ask("Discard unsaved config changes?", {
      title: "Unsaved config changes",
      kind: "warning",
    });
    if (!discard) return;
  }
  els.modSettingsDialog().hidden = true;
  activeConfigName = null;
  configBaseline = "";
  configDirty = false;
  configFiles = [];
  els.configEditor().value = "";
  els.configEditor().disabled = true;
}

function rerenderFiltered() {
  renderMods(filteredMods());
}

async function refreshMods() {
  allMods = await invoke<ModInfo[]>("list_mods");
  rerenderFiltered();
  return allMods;
}

async function refreshModsManual() {
  await withBusy("Refreshing library…", async () => {
    const mods = await refreshMods();
    const count = mods?.length ?? 0;
    setStatus(
      count === 1 ? "Library refreshed · 1 plugin found." : `Library refreshed · ${count} plugins found.`,
      "ok",
    );
  });
}

async function importMod() {
  const selected = await open({
    multiple: true,
    filters: [{ name: "Plugin zip", extensions: ["zip"] }],
    title: "Import plugin zip files",
  });

  if (!selected) return;
  const paths = Array.isArray(selected) ? selected : [selected];

  await withBusy("Importing plugins…", async () => {
    let imported = 0;
    for (const path of paths) {
      await invoke("import_mod", { path });
      imported += 1;
    }
    await refreshMods();
    setStatus(
      imported === 1
        ? "Imported 1 plugin into the library."
        : `Imported ${imported} plugins into the library.`,
      "ok",
    );
  });
}

async function setModEnabled(
  id: string,
  name: string,
  enabled: boolean,
  toggle: HTMLInputElement,
) {
  const kind = enabled ? "install" : "uninstall";
  const message = enabled ? `Enabling ${name}…` : `Disabling ${name}…`;
  let succeeded = false;

  await withBusy(
    message,
    async () => {
      if (enabled) {
        await invoke("install_mod", { id });
        await refreshMods();
        setStatus(`${name} enabled.`, "ok");
      } else {
        await invoke("uninstall_mod", { id });
        await refreshMods();
        setStatus(`${name} disabled. Zip kept in library.`, "ok");
      }
      succeeded = true;
    },
    { kind, modId: id },
  );

  if (!succeeded) {
    toggle.checked = !enabled;
  }
}

async function removeMod(id: string, name: string, installed: boolean) {
  const installedNote = installed
    ? " It is currently enabled, so it will be disabled first."
    : "";

  const confirmed = await ask(
    `Delete "${name}" from your computer?${installedNote}\n\nThis permanently removes the zip from your library. To use it again later, you will have to re-import the zip or place it back in the library folder.`,
    {
      title: "Delete plugin",
      kind: "warning",
      okLabel: "Delete permanently",
      cancelLabel: "Cancel",
    },
  );
  if (!confirmed) return;

  await withBusy(
    `Removing ${name}…`,
    async () => {
      await invoke("remove_mod", { id });
      selectedIds.delete(id);
      await refreshMods();
      setStatus(`${name} deleted from your library.`, "ok");
    },
    { kind: "remove", modId: id },
  );
}

async function bulkEnableSelected() {
  const targets = allMods.filter((m) => selectedIds.has(m.id) && !m.installed);
  if (targets.length === 0) {
    setStatus("All selected plugins are already enabled.", "error");
    return;
  }

  await withBusy(`Enabling plugins…`, async () => {
    for (let i = 0; i < targets.length; i++) {
      const mod = targets[i];
      updateBusyProgress(`Enabling ${displayModTitle(mod)} (${i + 1}/${targets.length})…`, mod.id);
      await invoke("install_mod", { id: mod.id });
    }
    await refreshMods();
    setStatus(
      targets.length === 1
        ? `${displayModTitle(targets[0])} enabled.`
        : `Enabled ${targets.length} plugins.`,
      "ok",
    );
  });
}

async function bulkDisableSelected() {
  const targets = allMods.filter((m) => selectedIds.has(m.id) && m.installed);
  if (targets.length === 0) {
    setStatus("None of the selected plugins are enabled.", "error");
    return;
  }

  await withBusy(`Disabling plugins…`, async () => {
    for (let i = 0; i < targets.length; i++) {
      const mod = targets[i];
      updateBusyProgress(`Disabling ${displayModTitle(mod)} (${i + 1}/${targets.length})…`, mod.id);
      await invoke("uninstall_mod", { id: mod.id });
    }
    await refreshMods();
    setStatus(
      targets.length === 1
        ? `${displayModTitle(targets[0])} disabled.`
        : `Disabled ${targets.length} plugins.`,
      "ok",
    );
  });
}

async function bulkDeleteSelected() {
  const targets = allMods.filter((m) => selectedIds.has(m.id));
  if (targets.length === 0) return;

  const deletingAll = targets.length === allMods.length && allMods.length > 1;
  const enabledCount = targets.filter((m) => m.installed).length;
  const enabledNote =
    enabledCount > 0
      ? ` ${enabledCount} enabled plugin${enabledCount === 1 ? "" : "s"} will be disabled first.`
      : "";

  const message = deletingAll
    ? `Delete ALL ${targets.length} plugins from your computer?${enabledNote}\n\nThis permanently removes every zip in your library. You will have to re-import them or place the zips back in the library folder to use them again.`
    : `Delete ${targets.length} selected plugin${targets.length === 1 ? "" : "s"} from your computer?${enabledNote}\n\nThis permanently removes the zip files from your library. To use them again later, you will have to re-import them or place the zips back in the library folder.`;

  const confirmed = await ask(message, {
    title: deletingAll ? "Delete all plugins" : "Delete selected plugins",
    kind: "warning",
    okLabel: deletingAll ? "Delete all permanently" : "Delete permanently",
    cancelLabel: "Cancel",
  });
  if (!confirmed) return;

  await withBusy(`Deleting plugins…`, async () => {
    for (let i = 0; i < targets.length; i++) {
      const mod = targets[i];
      updateBusyProgress(`Deleting ${displayModTitle(mod)} (${i + 1}/${targets.length})…`, mod.id);
      await invoke("remove_mod", { id: mod.id });
      selectedIds.delete(mod.id);
    }
    await refreshMods();
    setStatus(
      targets.length === 1
        ? `${displayModTitle(targets[0])} deleted from your library.`
        : `Deleted ${targets.length} plugins from your library.`,
      "ok",
    );
  });
}

function onSelectAllChange() {
  const checked = els.selectAll().checked;
  for (const mod of filteredMods()) {
    if (checked) selectedIds.add(mod.id);
    else selectedIds.delete(mod.id);
  }
  rerenderFiltered();
}

async function openLibrary() {
  await withBusy("Opening library folder…", async () => {
    const path = await invoke<string>("get_library_path");
    await invoke("open_path", { path });
  });
}

async function openPlugins() {
  await withBusy("Opening plugins folder…", async () => {
    const path = await invoke<string>("get_plugins_path");
    await invoke("open_path", { path });
  });
}

async function openLogs() {
  await withBusy("Opening logs folder…", async () => {
    const path = await invoke<string>("get_logs_path");
    await invoke("open_path", { path });
  });
}

async function fillAboutVersion() {
  try {
    const version = await getVersion();
    els.appAboutVersion().textContent = `Version ${version}`;
  } catch {
    els.appAboutVersion().textContent = "Version 1.1.6";
  }
}

async function applyLibraryPath(path: string) {
  const current = els.libraryPath().value.trim();
  if (path) {
    if (current.toLowerCase() === path.toLowerCase()) {
      setStatus("Library folder is already set there.", "ok");
      return;
    }
  } else if (!settingsLibraryPath) {
    setStatus("Library folder is already the default.", "ok");
    return;
  }

  let moveFiles = false;
  if (allMods.length > 0) {
    moveFiles = await ask(
      "Move zip files from the current library folder into the new folder? Existing zips in the new folder are kept.",
      {
        title: "Move library",
        kind: "info",
      },
    );
  }
  await withBusy("Updating library folder…", async () => {
    const settings = await invoke<Settings>("set_library_path", { path, moveFiles });
    settingsLibraryPath = settings.libraryPath ?? "";
    hotkeys = normalizeHotkeys(settings.hotkeys);
    syncHotkeyUi();
    await refreshLibraryPathField();
    await refreshMods();
    setStatus("Library folder updated.", "ok");
  });
}

async function browseLibrary() {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select plugin library folder",
  });
  if (typeof selected !== "string") return;
  await applyLibraryPath(selected);
}

async function useDefaultLibrary() {
  await applyLibraryPath("");
}

function renderNpcapStatus(status: NpcapStatus, targets?: {
  installed?: HTMLElement;
  compatible?: HTMLElement;
  message?: HTMLElement;
}) {
  npcapStatus = status;
  const installedEl = targets?.installed ?? els.npcapInstalled();
  const compatibleEl = targets?.compatible ?? els.npcapCompatible();
  const messageEl = targets?.message ?? els.npcapMessage();

  installedEl.textContent = status.installed ? "Yes" : "No";
  installedEl.classList.toggle("ok", status.installed);
  installedEl.classList.toggle("warn", !status.installed);

  compatibleEl.textContent = status.winpcapCompatible ? "Compatible" : "Not detected";
  compatibleEl.classList.toggle("ok", status.winpcapCompatible);
  compatibleEl.classList.toggle("warn", !status.winpcapCompatible);

  messageEl.textContent = status.message;
  messageEl.classList.toggle("ok", status.winpcapCompatible);
  messageEl.classList.toggle("error", !status.winpcapCompatible);

  if (wizardStep === 1) {
    els.wizardNext().disabled = !status.winpcapCompatible;
  }
}

async function refreshNpcapStatus() {
  try {
    const status = await invoke<NpcapStatus>("get_npcap_status");
    renderNpcapStatus(status);
    return status;
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    els.npcapInstalled().textContent = "Error";
    els.npcapCompatible().textContent = "Error";
    els.npcapMessage().textContent = text;
    els.npcapMessage().classList.add("error");
    return null;
  }
}

async function openNpcapDownload() {
  try {
    await invoke("open_npcap_download");
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

function setText(el: HTMLElement | null | undefined, text: string) {
  if (el) el.textContent = text;
}

function renderCaptureStatus(status: CaptureStatus) {
  captureStatus = status;
  const running = els.captureRunning();
  setText(running, status.running ? "Running" : "Idle");
  running?.classList.toggle("ok", status.running);
  running?.classList.toggle("warn", !status.running);
  const adapter = els.captureAdapter();
  if (adapter) {
    adapter.title = status.device
      ? `Active adapter: ${status.device}`
      : "Npcap network adapter";
  }
  setText(els.capturePackets(), String(status.udpPackets));
  const focused = els.captureGameFocused();
  setText(focused, status.gameFocused ? "Yes" : "No");
  focused?.classList.toggle("ok", status.gameFocused);
  setText(els.captureMessage(), status.message);
  syncCaptureButtons();
}

function syncCaptureButtons() {
  const running = captureStatus?.running ?? false;
  const npcapReady = npcapStatus?.winpcapCompatible ?? false;
  els.captureStart().hidden = running;
  els.captureStop().hidden = !running;
  els.captureStart().disabled = !npcapReady || busy;
  els.captureAdapter().disabled = busy;
  els.captureRefreshAdapters().disabled = busy;
}

function selectedCaptureDevice(): string | null {
  const value = els.captureAdapter().value.trim();
  if (!value || value === "auto") return null;
  return value;
}

function deviceOptionValue(device: CaptureDeviceInfo): string {
  // Persist description like the C# overlay PreferredCaptureDevice.
  return (device.description || device.name).trim() || device.name;
}

async function refreshCaptureAdapters(selectPreferred = true) {
  const select = els.captureAdapter();
  suppressAdapterChange = true;
  try {
    captureDevices = await invoke<CaptureDeviceInfo[]>("list_capture_devices");
  } catch (err) {
    captureDevices = [{ name: "auto", description: "Automatic (default route)" }];
    const text = err instanceof Error ? err.message : String(err);
    els.captureMessage().textContent = text;
    els.captureMessage().classList.add("error");
  }

  const previous = selectPreferred
    ? preferredCaptureDevice || select.value || "auto"
    : select.value || preferredCaptureDevice || "auto";

  select.replaceChildren();
  const auto = document.createElement("option");
  auto.value = "auto";
  auto.textContent = "Automatic (default route)";
  select.appendChild(auto);

  for (const device of captureDevices) {
    if (device.name === "auto") continue;
    const opt = document.createElement("option");
    opt.value = deviceOptionValue(device);
    opt.textContent = device.description || device.name;
    opt.title = device.name;
    select.appendChild(opt);
  }

  const prevLower = previous.toLowerCase();
  const match =
    [...select.options].find((o) => o.value === previous)?.value ??
    [...select.options].find(
      (o) =>
        o.value.toLowerCase().includes(prevLower) ||
        prevLower.includes(o.value.toLowerCase()),
    )?.value ??
    "auto";
  select.value = match;
  suppressAdapterChange = false;
}

async function persistPreferredCaptureDevice(value: string) {
  preferredCaptureDevice = value === "auto" ? "" : value;
  try {
    await invoke<Settings>("save_settings", { settings: settingsPayload() });
  } catch {
    /* ignore */
  }
}

async function onCaptureAdapterChanged() {
  if (suppressAdapterChange) return;
  const value = els.captureAdapter().value || "auto";
  await persistPreferredCaptureDevice(value);
  const wasRunning = !!captureStatus?.running;
  if (wasRunning) {
    await stopCapture();
    await startCapture();
  }
}

function startCapturePoll() {
  window.clearInterval(capturePollTimer);
  capturePollTimer = window.setInterval(() => {
    void refreshCaptureStatusQuiet();
  }, CAPTURE_POLL_MS);
}

function stopCapturePoll() {
  window.clearInterval(capturePollTimer);
  capturePollTimer = 0;
}

async function refreshCaptureStatusQuiet() {
  try {
    const status = await invoke<CaptureStatus>("get_capture_status");
    renderCaptureStatus(status);
    if (!status.running) {
      stopCapturePoll();
    }
  } catch {
    // Ignore transient probe failures.
  }
}

async function refreshCaptureStatus() {
  try {
    const status = await invoke<CaptureStatus>("get_capture_status");
    renderCaptureStatus(status);
    if (status.running) {
      startCapturePoll();
    } else {
      stopCapturePoll();
    }
    return status;
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    els.captureMessage().textContent = text;
    els.captureMessage().classList.add("error");
    return null;
  }
}

async function startCapture() {
  if (!npcapStatus?.winpcapCompatible) {
    setStatus("Install Npcap before starting capture.", "error");
    return;
  }
  await withBusy("Starting capture…", async () => {
    const device = selectedCaptureDevice();
    if (device) {
      preferredCaptureDevice = device;
    }
    const status = await invoke<CaptureStatus>("start_capture", { device });
    renderCaptureStatus(status);
    startCapturePoll();
    setStatus(status.message, "ok");
    // Keep settings in sync with the adapter actually chosen.
    await persistPreferredCaptureDevice(els.captureAdapter().value || "auto");
  });
}

async function stopCapture() {
  await withBusy("Stopping capture…", async () => {
    const status = await invoke<CaptureStatus>("stop_capture");
    renderCaptureStatus(status);
    stopCapturePoll();
    setStatus(status.message, "ok");
  });
}

const WIZARD_COPY = [
  {
    title: "Find SpiritVale",
    copy: "Auto detect your install folder, or select it yourself. This is the folder that contains SpiritVale.exe.",
  },
  {
    title: "Install Npcap",
    copy: "Overlay plugins need Npcap for passive network capture. Install Npcap from npcap.com.",
  },
  {
    title: "Choose a library folder",
    copy: "Pick where plugin zip files are stored, or use the application default.",
  },
  {
    title: "Get plugins",
    copy: "Browse spiritvalemods.com for community plugins. Download a zip, then import it into your library.",
  },
];

function setWizardError(message: string) {
  const el = els.wizardError();
  el.hidden = !message;
  el.textContent = message;
}

async function refreshWizardNpcap() {
  try {
    const status = await invoke<NpcapStatus>("get_npcap_status");
    renderNpcapStatus(status, {
      installed: els.wizardNpcapInstalled(),
      compatible: els.wizardNpcapCompatible(),
      message: els.wizardNpcapMessage(),
    });
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    els.wizardNpcapInstalled().textContent = "Error";
    els.wizardNpcapCompatible().textContent = "Error";
    els.wizardNpcapMessage().textContent = text;
    els.wizardNext().disabled = true;
  }
}

function showWizardStep(step: number) {
  wizardStep = step;
  els.wizardStepLabel().textContent = `Step ${step + 1} of 4`;
  els.wizardTitle().textContent = WIZARD_COPY[step].title;
  els.wizardCopy().textContent = WIZARD_COPY[step].copy;
  document.querySelectorAll<HTMLElement>(".wizard-step").forEach((panel) => {
    panel.hidden = Number(panel.dataset.wizardStep) !== step;
  });
  els.wizardBack().hidden = step === 0;
  els.wizardNext().textContent = step === 3 ? "Finish" : "Next";
  els.wizardNext().disabled = step === 1 && !npcapStatus?.winpcapCompatible;
  setWizardError("");
}

async function openSetupWizard() {
  els.wizardGamePath().value = els.gamePath().value.trim();
  wizardLibraryPath = settingsLibraryPath;
  showWizardStep(0);
  els.setupWizard().hidden = false;
  if (els.wizardGamePath().value) {
    els.wizardGameStatus().textContent = "Detected a SpiritVale folder. Continue, or choose a different one.";
  } else {
    els.wizardGameStatus().textContent = "No folder yet. Auto detect or select the install folder.";
  }
}

function closeSetupWizard() {
  els.setupWizard().hidden = true;
}

async function saveWizardGamePath(): Promise<boolean> {
  const path = els.wizardGamePath().value.trim();
  if (!path) {
    setWizardError("Select a SpiritVale folder before continuing.");
    return false;
  }
  els.gamePath().value = path;
  const settings = await invoke<Settings>("save_settings", {
    settings: settingsPayload(),
  });
  settingsCatalogUrl = settings.catalogUrl ?? settingsCatalogUrl;
  settingsLibraryPath = settings.libraryPath ?? settingsLibraryPath;
  return true;
}

async function wizardDetectGame() {
  setWizardError("");
  await withBusy("Detecting game path…", async () => {
    const path = await invoke<string | null>("detect_game_path");
    if (!path) {
      els.wizardGameStatus().textContent = "Could not find SpiritVale automatically. Select the folder that contains SpiritVale.exe.";
      setWizardError("Auto detect did not find SpiritVale.");
      return;
    }
    els.wizardGamePath().value = path;
    els.gamePath().value = path;
    els.wizardGameStatus().textContent = `Found SpiritVale at ${path}`;
    await invoke("save_settings", { settings: settingsPayload() });
  });
}

async function wizardBrowseGame() {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select SpiritVale install folder",
  });
  if (typeof selected !== "string") return;
  els.wizardGamePath().value = selected;
  els.wizardGameStatus().textContent = selected;
  setWizardError("");
}

async function wizardUseDefaultLibrary() {
  wizardLibraryPath = "";
  els.wizardLibraryPath().value = await invoke<string>("get_library_path");
  document.querySelector<HTMLElement>("#wizard-library-status")!.textContent =
    "Using the application default library folder.";
  setWizardError("");
}

async function wizardBrowseLibrary() {
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select plugin library folder",
  });
  if (typeof selected !== "string") return;
  wizardLibraryPath = selected;
  els.wizardLibraryPath().value = selected;
  document.querySelector<HTMLElement>("#wizard-library-status")!.textContent =
    "New zips will be stored in this folder.";
  setWizardError("");
}

async function finishOnboarding() {
  onboardingComplete = true;
  const settings = await invoke<Settings>("save_settings", {
    settings: settingsPayload(),
  });
  settingsLibraryPath = settings.libraryPath ?? settingsLibraryPath;
  closeSetupWizard();
  await refreshLibraryPathField();
  await refreshMods();
  await refreshNpcapStatus();
  setStatus("Setup complete. Your library is ready.", "ok");
  maybeShowAnnouncement();
}

function maybeShowAnnouncement() {
  if (!onboardingComplete) return;
  if (acknowledgedAnnouncementId === ANNOUNCEMENT_ID) return;
  if (!els.setupWizard().hidden) return;
  els.announcementDialog().hidden = false;
}

function closeAnnouncementDialog() {
  els.announcementDialog().hidden = true;
}

async function acknowledgeAnnouncement() {
  acknowledgedAnnouncementId = ANNOUNCEMENT_ID;
  await invoke("save_settings", { settings: settingsPayload() });
  closeAnnouncementDialog();
  setStatus("Thanks — you can manage plugins from this window.", "ok");
}

async function openAnnouncementDiscord() {
  try {
    await invoke("open_external_url", { url: ANNOUNCEMENT_DISCORD_URL });
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

async function enterLibraryStep() {
  showWizardStep(2);
  if (!els.wizardLibraryPath().value) {
    await wizardUseDefaultLibrary();
  }
}

async function wizardGoBack() {
  if (wizardStep <= 0) return;
  showWizardStep(wizardStep - 1);
  if (wizardStep === 1) await refreshWizardNpcap();
}

async function wizardNext() {
  setWizardError("");
  if (wizardStep === 0) {
    const ok = await saveWizardGamePath();
    if (!ok) return;
    showWizardStep(1);
    await refreshWizardNpcap();
    return;
  }
  if (wizardStep === 1) {
    if (!npcapStatus?.winpcapCompatible) {
      setWizardError("Install Npcap before continuing.");
      return;
    }
    await enterLibraryStep();
    return;
  }
  if (wizardStep === 2) {
    await withBusy("Saving library folder…", async () => {
      const settings = await invoke<Settings>("set_library_path", {
        path: wizardLibraryPath,
        moveFiles: false,
      });
      settingsLibraryPath = settings.libraryPath ?? "";
      await refreshLibraryPathField();
    });
    showWizardStep(3);
    return;
  }
  await finishOnboarding();
}

function normalizeConfigText(text: string): string {
  return text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
}

function syncConfigDirtyUi() {
  const editor = els.configEditor();
  const dirty =
    activeConfigName !== null &&
    normalizeConfigText(editor.value) !== configBaseline;
  configDirty = dirty;
  els.configSaveBtn().disabled = !dirty || !activeConfigName;
  const label = els.configEditorLabel();
  if (!activeConfigName) {
    label.textContent = "Select a config file";
  } else {
    label.textContent = dirty ? `${activeConfigName} (unsaved)` : activeConfigName;
  }
}

function renderConfigFileList() {
  const list = els.configFileList();
  const empty = els.configFileEmpty();
  list.replaceChildren();
  empty.hidden = configFiles.length > 0;

  for (const file of configFiles) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "config-file-item";
    btn.setAttribute("role", "option");
    btn.classList.toggle("is-active", file.name === activeConfigName);
    btn.textContent = file.name;
    btn.title = file.name;
    btn.addEventListener("click", () => {
      void selectConfigFile(file.name);
    });
    list.appendChild(btn);
  }
}

async function selectConfigFile(name: string) {
  if (name === activeConfigName) return;
  if (configDirty) {
    const discard = await ask(`Discard unsaved changes to ${activeConfigName}?`, {
      title: "Unsaved config changes",
      kind: "warning",
    });
    if (!discard) return;
  }

  try {
    const contents = await invoke<string>("read_config_file", { name });
    activeConfigName = name;
    configBaseline = normalizeConfigText(contents);
    const editor = els.configEditor();
    editor.disabled = false;
    editor.value = configBaseline;
    renderConfigFileList();
    syncConfigDirtyUi();
    editor.focus();
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

async function saveActiveConfig() {
  if (!activeConfigName || !configDirty) return;

  const name = activeConfigName;
  const contents = normalizeConfigText(els.configEditor().value);
  els.configSaveBtn().disabled = true;
  try {
    await invoke("write_config_file", { name, contents });
    configBaseline = contents;
    els.configEditor().value = contents;
    syncConfigDirtyUi();
    setStatus(`Saved ${name}.`, "ok");
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
    syncConfigDirtyUi();
  }
}

async function openConfigFolder() {
  try {
    const path = await invoke<string>("get_config_path");
    await invoke("open_path", { path });
  } catch (err) {
    const text = err instanceof Error ? err.message : String(err);
    setStatus(text, "error");
  }
}

async function launchGame() {
  if (gameRunning) {
    setStatus("SpiritVale is already running.", "error");
    return;
  }

  await withBusy("Launching SpiritVale…", async () => {
    await invoke("launch_game");
    setStatus("Launching SpiritVale through Steam…", "ok");
    window.setTimeout(() => {
      void refreshGameRunning(true);
    }, 1200);
  });
}

window.addEventListener("DOMContentLoaded", async () => {
  initManagerTabs();
  const appWindow = getCurrentWindow();
  const maxBtn = document.querySelector<HTMLButtonElement>("#btn-win-maximize");

  let maximizeSyncQueued = false;
  let maximizeSyncTimer = 0;

  async function syncMaximizeState() {
    if (!maxBtn || maximizeSyncQueued) return;
    maximizeSyncQueued = true;
    try {
      const maximized = await appWindow.isMaximized();
      maxBtn.classList.toggle("is-maximized", maximized);
      maxBtn.title = maximized ? "Restore" : "Maximize";
      maxBtn.setAttribute("aria-label", maximized ? "Restore" : "Maximize");
    } finally {
      maximizeSyncQueued = false;
    }
  }

  function scheduleMaximizeSync() {
    window.clearTimeout(maximizeSyncTimer);
    maximizeSyncTimer = window.setTimeout(() => {
      void syncMaximizeState();
    }, 120);
  }

  document.querySelector("#btn-win-minimize")?.addEventListener("click", () => {
    void appWindow.minimize();
  });
  maxBtn?.addEventListener("click", () => {
    void appWindow.toggleMaximize().then(() => syncMaximizeState());
  });
  document.querySelector("#btn-win-close")?.addEventListener("click", () => {
    void appWindow.close();
  });
  document.querySelector(".topbar")?.addEventListener("dblclick", (event) => {
    const target = event.target as HTMLElement | null;
    if (target?.closest("button, a, input, .window-controls")) return;
    void appWindow.toggleMaximize().then(() => syncMaximizeState());
  });
  document.addEventListener("mousedown", (event) => {
    if (event.button !== 0) return;
    const target = event.target as HTMLElement | null;
    if (!target?.closest("[data-drag-region]")) return;
    if (target.closest("button, a, input, textarea, select, label, .window-controls")) return;
    void appWindow.startDragging();
  });
  void syncMaximizeState();
  window.addEventListener("resize", scheduleMaximizeSync);

  document.querySelector("#btn-wizard-detect-game")?.addEventListener("click", () => {
    void wizardDetectGame();
  });
  document.querySelector("#btn-wizard-browse-game")?.addEventListener("click", () => {
    void wizardBrowseGame();
  });
  document.querySelector("#btn-wizard-npcap-download")?.addEventListener("click", () => {
    void openNpcapDownload();
  });
  document.querySelector("#btn-wizard-npcap-refresh")?.addEventListener("click", () => {
    void refreshWizardNpcap();
  });
  document.querySelector("#btn-wizard-library-default")?.addEventListener("click", () => {
    void wizardUseDefaultLibrary();
  });
  document.querySelector("#btn-wizard-browse-library")?.addEventListener("click", () => {
    void wizardBrowseLibrary();
  });
  document.querySelector("#btn-wizard-back")?.addEventListener("click", () => {
    void wizardGoBack();
  });
  document.querySelector("#btn-wizard-next")?.addEventListener("click", () => {
    void wizardNext();
  });
  document.querySelector("#btn-play")?.addEventListener("click", () => launchGame());
  document.querySelector("#btn-import")?.addEventListener("click", () => importMod());
  document.querySelector("#btn-unlock-huds")?.addEventListener("click", () => {
    void toggleHudUnlock();
  });
  document.querySelector("#btn-hide-huds")?.addEventListener("click", () => {
    void toggleHudVisibility();
  });
  document.querySelector("#btn-reset-huds")?.addEventListener("click", () => {
    void resetHudPositions();
  });
  document.querySelector("#btn-reload-plugins")?.addEventListener("click", () => {
    void invoke("reload_enabled_plugins");
  });
  void listen<{ id?: string; error?: string }>("sv://plugin-error", (ev) => {
    const id = ev.payload?.id ?? "plugin";
    const error = ev.payload?.error ?? "unknown error";
    setStatus(`Failed to open ${id}: ${error}`, "error");
  });
  void listen<{ id?: string; hidden?: boolean }>("sv://plugin-hud-hidden", (ev) => {
    const id = ev.payload?.id;
    if (!id) return;
    const hidden = !!ev.payload?.hidden;
    const mod = allMods.find((item) => item.id === id);
    if (mod) mod.hudHidden = hidden;
    const card = document.querySelector<HTMLElement>(`.mod-row[data-mod-id="${CSS.escape(id)}"]`);
    if (!card) return;
    card.classList.toggle("is-hud-hidden", hidden && !!mod?.installed);
    const hideBtn = card.querySelector<HTMLButtonElement>(".btn-hud-visibility");
    if (!hideBtn || hideBtn.disabled) return;
    hideBtn.classList.toggle("is-hidden", hidden);
    hideBtn.innerHTML = hidden ? EYE_SLASH_ICON : EYE_ICON;
    hideBtn.title = hidden ? "Show this HUD" : "Hide this HUD";
    hideBtn.setAttribute("aria-label", hideBtn.title);
  });
  void listen<{
    key?: string;
    interactive?: boolean;
    moved?: number;
    phase?: string;
    count?: number;
    hidden?: boolean;
  }>("sv://hotkey", (ev) => {
    const key = ev.payload?.key ?? "";
    if (key === "toggle-overlays") {
      const hidden = !!ev.payload?.hidden;
      markHudsVisible(hidden);
      setStatus(hidden ? `HUDs hidden — ${hotkeys.hideHuds} to show.` : "HUDs shown.", "ok");
      return;
    }
    if (key === "reload-plugins") {
      const phase = ev.payload?.phase ?? "";
      if (phase === "start") {
        busy = true;
        showLoading("Reloading plugins…", "general");
      } else {
        hideLoading();
        busy = false;
        void refreshMods();
        const count = ev.payload?.count ?? 0;
        setStatus(
          count > 0
            ? `Reloaded ${count} plugin${count === 1 ? "" : "s"}.`
            : "No enabled plugins to reload.",
          "ok",
        );
      }
      return;
    }
    if (key === "reset-positions") {
      markHudsUnlocked();
      const moved = ev.payload?.moved ?? 0;
      setStatus(
        moved > 0
          ? `Reset ${moved} HUD ${moved === 1 ? "position" : "positions"} onto this display. Drag to place, then Lock HUDs.`
          : "Saved HUD positions cleared. Enable a plugin to show it on this display.",
        "ok",
      );
      return;
    }
    if (key === "toggle-edit" || key === "toggle-config" || key === "hud-interactive") {
      hudsUnlocked =
        key === "toggle-config"
          ? true
          : typeof ev.payload?.interactive === "boolean"
            ? !!ev.payload.interactive
            : hudsUnlocked;
      const btn = document.querySelector<HTMLButtonElement>("#btn-unlock-huds");
      if (btn) {
        btn.textContent = hudsUnlocked ? "Lock HUDs" : "Unlock HUDs";
        btn.classList.toggle("primary", hudsUnlocked);
        btn.classList.toggle("secondary", !hudsUnlocked);
      }
      if (hudsUnlocked) markHudsVisible(false);
      setStatus(
        hudsUnlocked
          ? "HUDs unlocked — scale, drag the move bar, or open Settings on a plugin row."
          : "HUDs locked — click-through on.",
        "ok",
      );
    }
  });
  void listen<{ interactive?: boolean }>("sv://hud-interactive", (ev) => {
    hudsUnlocked = !!ev.payload?.interactive;
    const btn = document.querySelector<HTMLButtonElement>("#btn-unlock-huds");
    if (btn) {
      btn.textContent = hudsUnlocked ? "Lock HUDs" : "Unlock HUDs";
      btn.classList.toggle("primary", hudsUnlocked);
      btn.classList.toggle("secondary", !hudsUnlocked);
    }
    if (hudsUnlocked) markHudsVisible(false);
  });
  document.querySelector("#btn-refresh")?.addEventListener("click", () => refreshModsManual());
  document.querySelector("#btn-save-settings")?.addEventListener("click", () => saveSettings());
  document.querySelector("#opt-close-to-taskbar")?.addEventListener("change", (event) => {
    const input = event.currentTarget as HTMLInputElement;
    void persistCloseToTaskbar(input.checked);
  });
  document.querySelector("#btn-quit-app")?.addEventListener("click", () => {
    void invoke("quit_app");
  });
  document.querySelector("#btn-detect-game")?.addEventListener("click", () => detectGame());
  document.querySelector("#btn-browse-game")?.addEventListener("click", () => browseGame());
  document.querySelector("#hotkey-list")?.addEventListener("click", (event) => {
    const target = event.target as HTMLElement | null;
    const bind = target?.closest<HTMLButtonElement>("[data-hotkey]");
    if (bind?.dataset.hotkey) {
      startHotkeyCapture(bind.dataset.hotkey as HotkeyId);
      return;
    }
    const reset = target?.closest<HTMLButtonElement>("[data-hotkey-reset]");
    if (reset?.dataset.hotkeyReset) {
      const id = reset.dataset.hotkeyReset as HotkeyId;
      void persistHotkeys({ ...hotkeys, [id]: DEFAULT_HOTKEYS[id] });
    }
  });
  document.querySelector("#btn-browse-library")?.addEventListener("click", () => {
    void browseLibrary();
  });
  document.querySelector("#btn-library-default")?.addEventListener("click", () => {
    void useDefaultLibrary();
  });
  document.querySelector("#btn-open-library")?.addEventListener("click", () => openLibrary());
  document.querySelector("#btn-open-plugins")?.addEventListener("click", () => openPlugins());
  document.querySelector("#btn-open-logs")?.addEventListener("click", () => openLogs());
  document.querySelector("#btn-check-updates")?.addEventListener("click", () => {
    void checkAllUpdates();
  });
  document.querySelector("#btn-update-all")?.addEventListener("click", () => {
    void updateAllCatalogMods();
  });
  document.querySelector("#btn-browse-catalog")?.addEventListener("click", () => {
    void openCatalogWebsite();
  });
  document.querySelector("#btn-wizard-open-website")?.addEventListener("click", () => {
    void openCatalogWebsite();
  });
  document.querySelector("#btn-app-update")?.addEventListener("click", () => {
    void installAppUpdate();
  });
  document.querySelector("#btn-mod-settings-close")?.addEventListener("click", () => {
    void closeModSettingsDialog();
  });
  document.querySelector("#btn-config-save")?.addEventListener("click", () => {
    void saveActiveConfig();
  });
  document.querySelector("#btn-config-open-folder")?.addEventListener("click", () => {
    void openConfigFolder();
  });
  document.querySelector("#btn-npcap-download")?.addEventListener("click", () => {
    void openNpcapDownload();
  });
  document.querySelector("#btn-npcap-refresh")?.addEventListener("click", () => {
    void withBusy("Checking Npcap…", async () => {
      const status = await refreshNpcapStatus();
      setStatus(status?.message ?? "Checked Npcap status.", status?.winpcapCompatible ? "ok" : "error");
    });
  });
  document.querySelector("#btn-capture-start")?.addEventListener("click", () => {
    void startCapture();
  });
  document.querySelector("#btn-capture-stop")?.addEventListener("click", () => {
    void stopCapture();
  });
  els.captureAdapter().addEventListener("change", () => {
    void onCaptureAdapterChanged();
  });
  els.captureRefreshAdapters().addEventListener("click", () => {
    void refreshCaptureAdapters(true);
  });
  els.modSettingsDialog().addEventListener("click", (event) => {
    if (event.target === els.modSettingsDialog()) void closeModSettingsDialog();
  });
  els.configEditor().addEventListener("input", () => syncConfigDirtyUi());
  document.querySelector("#btn-bulk-enable")?.addEventListener("click", () => bulkEnableSelected());
  document.querySelector("#btn-bulk-disable")?.addEventListener("click", () => bulkDisableSelected());
  document.querySelector("#btn-bulk-delete")?.addEventListener("click", () => bulkDeleteSelected());
  document.querySelector("#btn-announcement-ack")?.addEventListener("click", () => {
    void acknowledgeAnnouncement();
  });
  document.querySelector("#btn-announcement-discord")?.addEventListener("click", () => {
    void openAnnouncementDiscord();
  });
  els.selectAll().addEventListener("change", () => onSelectAllChange());
  els.modSearch().addEventListener("input", () => rerenderFiltered());

  window.addEventListener("keydown", (e) => {
    if (capturingHotkey) {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        stopHotkeyCapture();
        return;
      }
      const binding = eventToHotkey(e);
      if (!binding) return;
      const conflict = hotkeyConflict(capturingHotkey, binding);
      if (conflict) {
        setHotkeyError(conflict);
        return;
      }
      const id = capturingHotkey;
      stopHotkeyCapture();
      void persistHotkeys({ ...hotkeys, [id]: binding });
      return;
    }
    if (e.key === "Escape" && !els.announcementDialog().hidden) {
      e.preventDefault();
      return;
    }
    if (e.key === "Escape" && !els.setupWizard().hidden) {
      e.preventDefault();
      return;
    }
    if (e.key === "Escape" && !els.modSettingsDialog().hidden) {
      e.preventDefault();
      void closeModSettingsDialog();
      return;
    }
    if (
      (e.ctrlKey || e.metaKey) &&
      e.key.toLowerCase() === "s" &&
      !els.modSettingsDialog().hidden
    ) {
      e.preventDefault();
      void saveActiveConfig();
      return;
    }
    const pressed = eventToHotkey(e);
    if (pressed && Object.values(hotkeys).some((value) => value.toLowerCase() === pressed.toLowerCase())) {
      e.preventDefault();
      return;
    }
    if (busy) return;
    if (e.key === "F5") {
      e.preventDefault();
      refreshModsManual();
    }
  });

  try {
    await loadSettings();
    await fillAboutVersion();
    if (!onboardingComplete) {
      openSetupWizard();
    } else {
      maybeShowAnnouncement();
    }
    await refreshMods();
    await refreshGameRunning(false);
    startGameWatch();
    void refreshNpcapStatus().then(async () => {
      await refreshCaptureAdapters(true);
      await refreshCaptureStatus();
      if (npcapStatus?.winpcapCompatible && !captureStatus?.running) {
        try {
          await startCapture();
        } catch {
          /* user can start manually */
        }
      }
    });
    void checkAppUpdateQuiet();
    try {
      const startup = await getCurrent();
      if (startup?.length) await handleManagerOpenUrls(startup);
      await onOpenUrl((urls) => {
        void handleManagerOpenUrls(urls);
      });
    } catch {
      // Protocol plugin is optional in older builds / if capabilities fail.
    }
    if (gameRunning) {
      setStatus("SpiritVale is running. Overlay plugins can still be enabled or disabled.", "ok");
    } else {
      setStatus("Ready. Import zip files to build your plugin library.");
    }
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    setStatus(message, "error");
  }
});
