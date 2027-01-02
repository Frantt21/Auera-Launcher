<script>
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import Icon from "./Icon.svelte";
  import Dropdown from "./Dropdown.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import ScreenshotGallery from "./ScreenshotGallery.svelte";
  import Spinner from "./Spinner.svelte";
  import steamPanel from "../assets/launchers/steam.png";
  import epicPanel from "../assets/launchers/epic-games.png";
  import heroicPanel from "../assets/launchers/heroic-games.png";
  import hydraPanel from "../assets/launchers/hydra-launcher.png";
  import desktopPanel from "../assets/launchers/desktop.png";
  import minecraftPanel from "../../../assets/minecraft.png";
  import dolphinPanel from "../../../assets/dolphin.png";
  import pcsx2Panel from "../../../assets/pcsx2.png";
  import { t } from "../lib/i18n";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";
  import { GAMEPAD_BUTTON_KEYS, buttonGlyph } from "../lib/gamepad-labels";

  export let cfg;
  export let gamepadInfo = null;
  export let onConfig = () => {};
  export let log = [];
  export let busy = { scanning: false, art: false, tiers: false, prefix: false };
  export let onScan = () => {};
  export let onScanEmulation = () => {};
  export let onFetchArt = () => {};
  export let onFetchTiers = () => {};
  export let onToast = () => {};
  export let onLang = () => {};
  export let protons = [];
  export let linux = false;
  export let dataDir = "";
  export let mediaBase = "";

  $: TABS = [
    { key: "general", label: $t("settings.tabGeneral"), icon: "settings" },
    { key: "library", label: $t("settings.tabLibrary"), icon: "library" },
    { key: "screenshots", label: $t("settings.tabScreenshots"), icon: "monitor" },
    { key: "controls", label: $t("settings.tabControls"), icon: "gamepad" },
    { key: "appearance", label: $t("settings.tabAppearance"), icon: "image" },
    { key: "integrations", label: $t("settings.tabIntegrations"), icon: "zap" },
    { key: "compat", label: $t("settings.tabCompat"), icon: "sliders", linux: true },
    { key: "advanced", label: $t("settings.tabAdvanced"), icon: "info" },
  ];

  let tab = "general";
  let newFolder = "";
  let manualOpen = false;
  let manualTitle = "";
  let manualTitleEdited = false;
  let manualExe = "";
  let manualDir = "";
  let manualDirEdited = false;
  let manualPlatform = "";
  let manualBusy = false;
  let manualError = "";
  let autostart = false;
  let autostartBusy = false;
  let folderToRemove = null;
  let resetPrefixOpen = false;
  let discardManualOpen = false;
  let deleteDataOpen = false;
  let deleteDataBusy = false;

  onMount(async () => {
    try {
      autostart = await invoke("autostart_enabled");
    } catch {
      autostart = false;
    }
  });

  $: visibleTabs = TABS.filter((entry) => !entry.linux || linux);
  $: protonNames = [
    ...new Set([...(cfg?.default_proton ? [cfg.default_proton] : []), ...protons.map((proton) => proton.name)]),
  ];
  $: langOptions = [
    { value: "es", label: $t("settings.langEs") },
    { value: "en", label: $t("settings.langEn") },
  ];
  $: launchBehaviorOptions = [
    { value: "tray", label: $t("settings.launchBehaviorTray") },
    { value: "minimize", label: $t("settings.launchBehaviorMinimize") },
    { value: "nothing", label: $t("settings.launchBehaviorNothing") },
  ];
  $: startupModeOptions = [
    { value: "window", label: $t("settings.startupModeWindow") },
    { value: "tray", label: $t("settings.startupModeTray") },
  ];
  $: windowCornersOptions = [
    { value: "app", label: $t("settings.windowCornersApp") },
    { value: "square", label: $t("settings.windowCornersSquare") },
    { value: "wm", label: $t("settings.windowCornersWm") },
  ];
  $: backgroundOnGameOptions = [
    { value: "pause", label: $t("settings.backgroundOnGamePause") },
    { value: "nothing", label: $t("settings.backgroundOnGameNothing") },
  ];
  $: protonOptions = [
    { value: "", label: $t("common.automatic") },
    ...protonNames.map((name) => ({ value: name, label: name })),
  ];
  $: launchers = [
    { key: "scan_steam", label: "Steam", image: steamPanel, glow: "#66c0f4" },
    { key: "scan_epic", label: "Epic", image: epicPanel, glow: "#c7c7d1" },
    { key: "scan_heroic", label: "Heroic", image: heroicPanel, glow: "#eba128" },
    { key: "scan_hydra", label: "Hydra", image: hydraPanel, glow: "#2f7d68" },
    { key: "scan_desktop", label: $t("settings.launcherDesktop"), image: desktopPanel, glow: "#039be6" },
  ];
  $: emulatorsActive = !!(cfg?.dolphin_enabled || cfg?.pcsx2_enabled);
  $: emulators = [
    {
      key: "dolphin",
      enabledKey: "dolphin_enabled",
      pathKey: "dolphin_path",
      gamesKey: "dolphin_games_path",
      label: "Dolphin",
      image: dolphinPanel,
      glow: "#31a8d8",
    },
    {
      key: "pcsx2",
      enabledKey: "pcsx2_enabled",
      pathKey: "pcsx2_path",
      gamesKey: "pcsx2_games_path",
      label: "PCSX2",
      image: pcsx2Panel,
      glow: "#8b7dff",
    },
  ];
  $: effectOptions = [
    { value: "light_rays", label: $t("settings.backgroundEffectRays") },
    { value: "aurora", label: $t("settings.backgroundEffectAurora") },
    { value: "ghost_fibers", label: $t("settings.backgroundEffectGhost") },
    { value: "heatwave", label: $t("settings.backgroundEffectHeatwave") },
    { value: "prism", label: $t("settings.backgroundEffectPrism") },
    { value: "faulty_terminal", label: $t("settings.backgroundEffectTerminal") },
    { value: "grainient", label: $t("settings.backgroundEffectGrainient") },
    { value: "grid_distortion", label: $t("settings.backgroundEffectGrid") },
  ];
  $: colorOptions = [
    { value: "neutral", label: $t("settings.backgroundColorsNeutral") },
    { value: "accent", label: $t("settings.backgroundColorsAccent") },
  ];
  $: overlayStyleOptions = [
    { value: "glass", label: $t("settings.overlayStyleGlass") },
    { value: "solid", label: $t("settings.overlayStyleSolid") },
    { value: "outline", label: $t("settings.overlayStyleOutline") },
    { value: "minimal", label: $t("settings.overlayStyleMinimal") },
  ];
  $: overlayToastStyleOptions = [
    { value: "glass", label: $t("settings.overlayStyleGlass") },
    { value: "solid", label: $t("settings.overlayStyleSolid") },
    { value: "outline", label: $t("settings.overlayStyleOutline") },
  ];
  $: overlayLayoutOptions = [
    { value: "default", label: $t("settings.overlayLayoutDefault") },
    { value: "row", label: $t("settings.overlayLayoutRow") },
    { value: "column", label: $t("settings.overlayLayoutColumn") },
  ];
  $: overlayPositionOptions = [
    { value: "top_left", label: $t("settings.overlayPositionTopLeft") },
    { value: "top_center", label: $t("settings.overlayPositionTopCenter") },
    { value: "top_right", label: $t("settings.overlayPositionTopRight") },
    { value: "middle_left", label: $t("settings.overlayPositionMiddleLeft") },
    { value: "center", label: $t("settings.overlayPositionCenter") },
    { value: "middle_right", label: $t("settings.overlayPositionMiddleRight") },
    { value: "bottom_left", label: $t("settings.overlayPositionBottomLeft") },
    { value: "bottom_center", label: $t("settings.overlayPositionBottomCenter") },
    { value: "bottom_right", label: $t("settings.overlayPositionBottomRight") },
  ];
  $: fpsOptions = [
    { value: "refresh", label: $t("settings.backgroundFpsRefresh") },
    { value: "30", label: "30 FPS" },
    { value: "60", label: "60 FPS" },
    { value: "custom", label: $t("settings.backgroundFpsCustom") },
  ];
  $: fpsMode =
    (cfg.background_fps ?? 30) === 0
      ? "refresh"
      : (cfg.background_fps ?? 30) === 60
        ? "60"
        : (cfg.background_fps ?? 30) === 30
          ? "30"
          : "custom";
  $: gamepadFamily = gamepadInfo?.family ?? "generic";
  $: gamepadLayoutOptions = [
    { value: "auto", label: $t("settings.gamepadLayoutAuto") },
    { value: "playstation", label: $t("settings.gamepadLayoutPlaystation") },
    { value: "xbox", label: $t("settings.gamepadLayoutXbox") },
    { value: "nintendo", label: $t("settings.gamepadLayoutNintendo") },
    { value: "generic", label: $t("settings.gamepadLayoutGeneric") },
  ];
  $: gamepadButtonOptions = [
    { value: "", label: $t("settings.gamepadBindingDefault") },
    ...GAMEPAD_BUTTON_KEYS.map((key) => ({
      value: key,
      label: buttonGlyph(key, gamepadFamily),
    })),
    { value: "none", label: $t("settings.gamepadBindingNone") },
  ];
  $: gamepadActions = [
    {
      key: "confirm",
      label: $t("settings.gamepadConfirm"),
      value: cfg.gamepad_bindings?.confirm || gamepadInfo?.bindings?.confirm || "",
    },
    {
      key: "back",
      label: $t("settings.gamepadBack"),
      value: cfg.gamepad_bindings?.back || gamepadInfo?.bindings?.back || "",
    },
    {
      key: "menu",
      label: $t("settings.gamepadMenu"),
      value: cfg.gamepad_bindings?.menu || gamepadInfo?.bindings?.menu || "",
    },
    {
      key: "context",
      label: $t("settings.gamepadContext"),
      value: cfg.gamepad_bindings?.context || gamepadInfo?.bindings?.context || "",
    },
    {
      key: "previous_section",
      label: $t("settings.gamepadPreviousSection"),
      value: cfg.gamepad_bindings?.previous_section || gamepadInfo?.bindings?.previous_section || "",
    },
    {
      key: "next_section",
      label: $t("settings.gamepadNextSection"),
      value: cfg.gamepad_bindings?.next_section || gamepadInfo?.bindings?.next_section || "",
    },
  ];

  async function setGamepadLayout(value) {
    patchCfg({
      gamepad_layout: value,
      gamepad_bindings: {
        confirm: "",
        back: "",
        menu: "",
        context: "",
        previous_section: "",
        next_section: "",
      },
    });
    await save();
  }

  async function setGamepadBinding(action, value) {
    patchCfg({
      gamepad_bindings: {
        ...(cfg.gamepad_bindings ?? {}),
        [action]: value,
      },
    });
    await save();
  }

  async function save() {
    await invoke("set_config", { cfg });
    onConfig({ ...cfg });
  }

  function patchCfg(patch) {
    cfg = Object.assign(cfg, patch);
  }

  async function setLang(value) {
    patchCfg({ lang: value });
    await save();
    onLang(value);
  }

  async function setProton(value) {
    patchCfg({ default_proton: value });
    await save();
  }

  async function setLaunchBehavior(value) {
    patchCfg({ launch_behavior: value });
    await save();
  }

  async function setStartupMode(value) {
    patchCfg({ startup_mode: value });
    await save();
  }

  async function setWindowCorners(value) {
    patchCfg({ window_corners: value });
    await save();
  }

  async function setBackgroundOnGame(value) {
    patchCfg({ background_on_game: value });
    await save();
  }

  async function setOverlayStyle(value) {
    patchCfg({ overlay_style: value });
    await save();
  }

  async function setOverlayToastStyle(value) {
    patchCfg({ overlay_toast_style: value });
    await save();
  }

  async function setOverlayToastDuration(value) {
    const duration = Math.max(1000, Math.min(10000, Number(value) || 3500));
    if (cfg.overlay_toast_duration_ms !== duration) {
      patchCfg({ overlay_toast_duration_ms: duration });
    }
    await save();
  }

  async function setOverlayLayout(value) {
    patchCfg({ overlay_layout: value });
    await save();
  }

  async function setOverlayPosition(key, value) {
    patchCfg({ [key]: value });
    await save();
  }

  async function toggleAutostart() {
    if (autostartBusy) return;
    const next = autostart;
    autostartBusy = true;
    try {
      await invoke("set_autostart", { enabled: next });
      autostart = await invoke("autostart_enabled");
      onToast($t(next ? "settings.autostartOn" : "settings.autostartOff"));
    } catch (error) {
      autostart = !next;
      onToast(typeof error === "string" ? error : $t("settings.autostartError"));
    } finally {
      autostartBusy = false;
    }
  }

  async function toggleGamepadPriority() {
    const next = cfg.gamepad_priority;
    try {
      await invoke("set_gamepad_priority", { enabled: next });
      await save();
      onToast($t(next ? "settings.gamepadPriorityOn" : "settings.gamepadPriorityOff"));
    } catch (error) {
      patchCfg({ gamepad_priority: !next });
      onToast(
        error === "steam_running"
          ? $t("settings.gamepadPrioritySteamOpen")
          : typeof error === "string"
            ? error
            : $t("settings.gamepadPriorityError"),
      );
    }
  }

  async function toggleLauncher(key) {
    patchCfg({ [key]: !cfg[key] });
    await save();
  }

  async function toggleMinecraft() {
    const next = !cfg.minecraft_enabled;
    patchCfg({ minecraft_enabled: next });
    try {
      await save();
      onToast($t(next ? "settings.minecraftIntegrationOn" : "settings.minecraftIntegrationOff"));
    } catch (error) {
      patchCfg({ minecraft_enabled: !next });
      onToast(String(error));
    }
  }

  async function toggleEmulator(emulator) {
    const next = !cfg[emulator.enabledKey];
    patchCfg({ [emulator.enabledKey]: next });
    try {
      await save();
      onToast(
        $t(next ? "settings.emulatorIntegrationOn" : "settings.emulatorIntegrationOff", {
          values: { name: emulator.label },
        }),
      );
    } catch (error) {
      patchCfg({ [emulator.enabledKey]: !next });
      onToast(String(error));
    }
  }

  async function pickEmulatorInstall(emulator) {
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        title: $t("settings.pickEmulatorInstallTitle", { values: { name: emulator.label } }),
      });
      if (!selected || Array.isArray(selected)) return;
      patchCfg({ [emulator.pathKey]: selected });
      await save();
    } catch (error) {
      onToast(String(error));
    }
  }

  async function pickEmulatorGames(emulator) {
    try {
      const selected = await open({
        multiple: false,
        directory: true,
        title: $t("settings.pickEmulatorGamesTitle", { values: { name: emulator.label } }),
      });
      if (!selected || Array.isArray(selected)) return;
      patchCfg({ [emulator.gamesKey]: selected });
      await save();
    } catch (error) {
      onToast(String(error));
    }
  }

  async function clearEmulatorPath(emulator, which) {
    const key = which === "games" ? emulator.gamesKey : emulator.pathKey;
    patchCfg({ [key]: null });
    await save();
  }

  async function setBackgroundEffect(value) {
    patchCfg({ background_effect: value });
    await save();
  }

  async function setBackgroundColors(value) {
    patchCfg({ background_colors: value });
    await save();
  }

  async function setBackgroundFps(value) {
    if (value === "custom") {
      const current = Number(cfg.background_fps) || 0;
      patchCfg({ background_fps: current === 0 || current === 30 || current === 60 ? 45 : current });
    } else {
      patchCfg({ background_fps: value === "refresh" ? 0 : Number(value) });
    }
    await save();
  }

  async function setCustomFps(value) {
    patchCfg({ background_fps: Math.max(1, Math.min(240, Math.round(Number(value) || 30))) });
    await save();
  }

  async function addFolder() {
    if (!cfg.scan_desktop) return;
    const path = newFolder.trim();
    if (!path || cfg.watched_folders.includes(path)) return;
    patchCfg({ watched_folders: [...cfg.watched_folders, path] });
    newFolder = "";
    await save();
  }

  function removeFolder(path) {
    if (!cfg.scan_desktop) return;
    folderToRemove = path;
  }

  async function confirmRemoveFolder() {
    const path = folderToRemove;
    folderToRemove = null;
    if (!path) return;
    patchCfg({ watched_folders: cfg.watched_folders.filter((folder) => folder !== path) });
    await save();
  }

  async function pickPrefixRoot() {
    const path = await open({ directory: true, title: $t("settings.pickPrefixRootTitle") });
    if (typeof path !== "string") return;
    patchCfg({ prefix_root: path });
    await save();
  }

  async function clearPrefixRoot() {
    resetPrefixOpen = true;
  }

  async function confirmClearPrefixRoot() {
    resetPrefixOpen = false;
    patchCfg({ prefix_root: null });
    await save();
  }

  async function confirmDeleteData() {
    if (deleteDataBusy) return;
    deleteDataBusy = true;
    try {
      await invoke("delete_all_data");
      location.reload();
    } catch (error) {
      deleteDataBusy = false;
      deleteDataOpen = false;
      onToast(typeof error === "string" ? error : $t("settings.deleteDataError"));
    }
  }

  function inferTitleFromExe(path) {
    const file = path.split(/[\\/]/).pop() ?? "";
    return file.replace(/\.[^.]+$/, "");
  }

  function inferDirFromExe(path) {
    const match = path.match(/^(.*)[\\/][^\\/]+$/);
    return match ? match[1] : "";
  }

  function applyManualExe(path) {
    manualExe = path;
    manualError = "";
    if (!manualTitleEdited) {
      manualTitle = inferTitleFromExe(path);
    }
    if (!manualDirEdited) {
      manualDir = inferDirFromExe(path);
    }
  }

  function openManualModal() {
    manualTitle = "";
    manualTitleEdited = false;
    manualExe = "";
    manualDir = "";
    manualDirEdited = false;
    manualPlatform = "";
    manualBusy = false;
    manualError = "";
    discardManualOpen = false;
    manualOpen = true;
  }

  function manualDirty() {
    return Boolean(
      manualExe.trim() || manualTitle.trim() || manualDir.trim() || manualPlatform,
    );
  }

  function closeManualModal() {
    if (manualBusy) return;
    if (manualDirty()) {
      discardManualOpen = true;
      return;
    }
    manualOpen = false;
  }

  function discardManual() {
    discardManualOpen = false;
    manualOpen = false;
  }

  async function pickManualExe() {
    const path = await open({ multiple: false, title: $t("detail.pickExecutableTitle") });
    if (typeof path !== "string") return;
    applyManualExe(path);
  }

  async function pickManualDir() {
    const path = await open({ directory: true, multiple: false, title: $t("settings.manualDirTitle") });
    if (typeof path !== "string") return;
    manualDir = path;
    manualDirEdited = true;
    manualError = "";
  }

  async function submitManualGame() {
    if (manualBusy || !manualExe.trim()) return;
    manualBusy = true;
    manualError = "";
    try {
      const added = await invoke("add_manual_game", {
        title: manualTitle,
        executable: manualExe,
        installDir: manualDir.trim() || null,
        platform: manualPlatform || null,
      });
      manualOpen = false;
      onToast($t("settings.manualGameAdded", { values: { name: added.title } }));
    } catch (e) {
      manualError = typeof e === "string" ? e : $t("settings.manualGameError");
    } finally {
      manualBusy = false;
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key !== "Escape") return;
    if (discardManualOpen) {
      e.stopPropagation();
      discardManualOpen = false;
      return;
    }
    if (manualOpen) {
      e.stopPropagation();
      closeManualModal();
    }
  }}
/>

<div class="settings">
  <div class="settings-pane">
    <nav class="settings-nav">
      {#each visibleTabs as entry (entry.key)}
        <button class:active={tab === entry.key} onclick={() => (tab = entry.key)}>
          <Icon name={entry.icon} size={15} />
          {entry.label}
        </button>
      {/each}
    </nav>

    <div class="side-pane scroll">
      <div class="settings-card">
      {#if tab === "general"}
        <section class="side-section">
          <h4><Icon name="languages" size={16} />{$t("settings.language")}</h4>
          <Dropdown value={cfg.lang} options={langOptions} onChange={setLang} />
        </section>

        <section class="side-section">
          <h4><Icon name="monitor" size={16} />{$t("settings.window")}</h4>
          <p class="side-hint">
            {$t("settings.windowHint", { values: { w: Math.round(cfg.window_size[0]), h: Math.round(cfg.window_size[1]) } })}
          </p>
          <label class="settings-field" style="margin-top:12px;">
            <span>{$t("settings.windowCorners")}</span>
            <Dropdown
              value={cfg.window_corners ?? "app"}
              options={windowCornersOptions}
              onChange={setWindowCorners}
            />
          </label>
          <p class="side-hint">{$t("settings.windowCornersHint")}</p>
          <label class="check-row" style="margin-top:14px;">
            <input type="checkbox" bind:checked={cfg.console_mode} onchange={save} />
            {$t("settings.consoleMode")}
          </label>
          <p class="side-hint">{$t("settings.consoleModeHint")}</p>
        </section>

        <section class="side-section">
          <h4><Icon name="play" size={16} />{$t("settings.launchBehavior")}</h4>
          <p class="side-hint">{$t("settings.launchBehaviorHint")}</p>
          <Dropdown value={cfg.launch_behavior} options={launchBehaviorOptions} onChange={setLaunchBehavior} />
        </section>

        <section class="side-section">
          <h4><Icon name="rocket" size={16} />{$t("settings.startup")}</h4>
          <label class="check-row">
            <input
              type="checkbox"
              bind:checked={autostart}
              onchange={toggleAutostart}
              disabled={autostartBusy}
            />
            {$t("settings.autostart")}
          </label>
          <p class="side-hint">{$t("settings.autostartHint")}</p>
          <label class="settings-field" style="margin-top:12px;">
            <span>{$t("settings.startupMode")}</span>
            <Dropdown
              value={cfg.startup_mode ?? "window"}
              options={startupModeOptions}
              onChange={setStartupMode}
            />
          </label>
          <p class="side-hint">{$t("settings.startupModeHint")}</p>
        </section>
      {:else if tab === "library"}
        <section class="side-section">
          <h4><Icon name="layers" size={16} />{$t("settings.launchers")}</h4>
          <p class="side-hint">{$t("settings.launchersHint")}</p>
          <div class="launcher-grid">
            {#each launchers as launcher (launcher.key)}
              <button
                type="button"
                class="game-card launcher-card"
                class:active={cfg[launcher.key]}
                style={`--glow:${launcher.glow};`}
                aria-pressed={cfg[launcher.key]}
                title={$t(cfg[launcher.key] ? "settings.launcherDisable" : "settings.launcherEnable", {
                  values: { name: launcher.label },
                })}
                onclick={() => toggleLauncher(launcher.key)}
              >
                <span class="launcher-panel">
                  <img class="launcher-image" src={launcher.image} alt="" loading="lazy" draggable="false" />
                </span>
                <span class="launcher-check" aria-hidden="true"><Icon name="check" size={13} /></span>
              </button>
            {/each}
            <button
              type="button"
              class="game-card launcher-card"
              class:active={cfg.minecraft_enabled}
              style="--glow:#70c88c;"
              aria-pressed={cfg.minecraft_enabled}
              title={$t(cfg.minecraft_enabled ? "settings.launcherDisable" : "settings.launcherEnable", {
                values: { name: $t("settings.minecraftIntegration") },
              })}
              onclick={toggleMinecraft}
            >
              <span class="launcher-panel">
                <img class="launcher-image" src={minecraftPanel} alt="" loading="lazy" draggable="false" />
              </span>
              <span class="launcher-check" aria-hidden="true"><Icon name="check" size={13} /></span>
            </button>
            {#each emulators as emulator (emulator.key)}
              <button
                type="button"
                class="game-card launcher-card"
                class:active={cfg[emulator.enabledKey]}
                style={`--glow:${emulator.glow};`}
                aria-pressed={cfg[emulator.enabledKey]}
                title={$t(cfg[emulator.enabledKey] ? "settings.launcherDisable" : "settings.launcherEnable", {
                  values: { name: emulator.label },
                })}
                onclick={() => toggleEmulator(emulator)}
              >
                <span class="launcher-panel">
                  <img class="launcher-image" src={emulator.image} alt="" loading="lazy" draggable="false" />
                </span>
                <span class="launcher-check" aria-hidden="true"><Icon name="check" size={13} /></span>
              </button>
            {/each}
          </div>
          <div class="side-row" style="margin-top:12px;">
            <button
              class="primary btn-loading"
              disabled={busy.scanning}
              aria-busy={busy.scanning}
              onclick={onScan}
            >
              {#if busy.scanning}<Spinner size={14} />{/if}
              {busy.scanning ? $t("settings.scanning") : $t("settings.scanNow")}
            </button>
            <button
              type="button"
              class="ghost"
              disabled={!emulatorsActive || busy.scanning}
              title={!emulatorsActive ? $t("settings.scanEmulationDisabled") : $t("settings.scanEmulationHint")}
              onclick={onScanEmulation}
            >
              {$t("settings.scanEmulation")}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4><Icon name="gamepad" size={16} />{$t("settings.emulators")}</h4>
          <p class="side-hint">{$t("settings.emulatorsHint")}</p>
          <div class="emulator-paths">
            {#each emulators as emulator (emulator.key)}
              <div class="emulator-path-card" class:inactive={!cfg[emulator.enabledKey]}>
                <div class="emulator-path-head">
                  <img src={emulator.image} alt="" loading="lazy" draggable="false" />
                  <div>
                    <strong>{emulator.label}</strong>
                    <span>{cfg[emulator.enabledKey] ? $t("settings.emulatorActive") : $t("settings.emulatorInactive")}</span>
                  </div>
                </div>
                <div class="emulator-path-row">
                  <span>{$t("settings.emulatorInstallPath")}</span>
                  <code class:empty={!cfg[emulator.pathKey]}>
                    {cfg[emulator.pathKey] || $t("settings.emulatorAuto")}
                  </code>
                  <div class="side-row">
                    <button type="button" class="ghost" onclick={() => pickEmulatorInstall(emulator)}>
                      {$t("settings.chooseExecutable")}
                    </button>
                    {#if cfg[emulator.pathKey]}
                      <button type="button" class="ghost" onclick={() => clearEmulatorPath(emulator, "path")}>
                        {$t("common.delete")}
                      </button>
                    {/if}
                  </div>
                </div>
                <div class="emulator-path-row">
                  <span>{$t("settings.emulatorGamesPath")}</span>
                  <code class:empty={!cfg[emulator.gamesKey]}>
                    {cfg[emulator.gamesKey] || $t("settings.emulatorGamesAuto")}
                  </code>
                  <div class="side-row">
                    <button type="button" class="ghost" onclick={() => pickEmulatorGames(emulator)}>
                      {$t("settings.chooseFolder")}
                    </button>
                    {#if cfg[emulator.gamesKey]}
                      <button type="button" class="ghost" onclick={() => clearEmulatorPath(emulator, "games")}>
                        {$t("common.delete")}
                      </button>
                    {/if}
                  </div>
                </div>
              </div>
            {/each}
          </div>
          <p class="side-hint">{$t("settings.emulatorPathsHint")}</p>
        </section>

        <section class="side-section">
          <h4><Icon name="package" size={16} />{$t("settings.manualGame")}</h4>
          <p class="side-hint">{$t("settings.manualGameHint")}</p>
          <div class="side-row" style="margin-top:10px;">
            <button type="button" class="ghost btn-with-icon" onclick={openManualModal}>
              <Icon name="plus" size={14} />
              {$t("settings.addManualGame")}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4><Icon name="folder" size={16} />{$t("settings.watchedFolders")}</h4>
          <p class="side-hint">{$t(cfg.scan_desktop ? "settings.watchedFoldersHint" : "settings.watchedFoldersOff")}</p>
          <div class="folder-add">
            <input
              class="settings-input"
              bind:value={newFolder}
              disabled={!cfg.scan_desktop}
              placeholder={$t("settings.folderPlaceholder")}
              aria-label={$t("settings.folderPlaceholder")}
              onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); addFolder(); } }}
            />
            <button class="ghost" disabled={!cfg.scan_desktop || !newFolder.trim()} onclick={addFolder}>{$t("settings.addFolder")}</button>
          </div>
          {#if cfg.watched_folders.length}
            <ul class="watched-list">
              {#each cfg.watched_folders as folder}
                <li class="watched-item" title={folder}>
                  <Icon name="folder" size={14} />
                  <span class="watched-path">{folder}</span>
                  <button
                    type="button"
                    class="icon-btn danger-icon"
                    title={$t("settings.removeFolder")}
                    aria-label={$t("settings.removeFolder")}
                    disabled={!cfg.scan_desktop}
                    onclick={() => removeFolder(folder)}
                  >
                    <Icon name="close" size={13} />
                  </button>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="side-hint">{$t("settings.noWatched")}</p>
          {/if}
        </section>
      {:else if tab === "screenshots"}
        {#if cfg.screenshots_enabled && cfg.vulkan_overlay}
          <section class="side-section">
            <h4><Icon name="gauge" size={16} />{$t("settings.overlayHud")}</h4>
            <label class="check-row">
              <input
                type="checkbox"
                checked={cfg.overlay_fps}
                onchange={(event) => {
                  patchCfg({ overlay_fps: event.currentTarget.checked });
                  save();
                }}
              />
              {$t("settings.overlayFps")}
            </label>
            <p class="side-hint">{$t("settings.overlayFpsHint")}</p>
            <label class="check-row" style="margin-top:12px;">
              <input
                type="checkbox"
                checked={cfg.overlay_resources}
                onchange={(event) => {
                  patchCfg({ overlay_resources: event.currentTarget.checked });
                  save();
                }}
              />
              {$t("settings.overlayResources")}
            </label>
            <p class="side-hint">{$t("settings.overlayResourcesHint")}</p>
            <div class="settings-field" style="margin-top:14px;">
              <span>{$t("settings.overlayStyle")}</span>
              <div class="hud-style-grid" role="group" aria-label={$t("settings.overlayStyle")}>
                {#each overlayStyleOptions as option}
                  <button
                    type="button"
                    class="hud-style-card"
                    class:active={(cfg.overlay_style ?? "glass") === option.value}
                    aria-pressed={(cfg.overlay_style ?? "glass") === option.value}
                    onclick={() => setOverlayStyle(option.value)}
                  >
                    <span class="hud-style-preview" data-style={option.value}>
                      <span class="hud-preview-box">
                        <span class="hud-preview-fps">FPS 144</span>
                        <span class="hud-preview-res">CPU 37% · RAM 2.0 GB</span>
                      </span>
                    </span>
                    <span class="hud-style-name">{option.label}</span>
                    <span class="hud-style-check" aria-hidden="true">
                      <Icon name="check" size={12} />
                    </span>
                  </button>
                {/each}
              </div>
            </div>
            <p class="side-hint">{$t("settings.overlayStyleHint")}</p>
            <label class="settings-field" style="margin-top:14px;">
              <span>{$t("settings.overlayLayout")}</span>
              <Dropdown
                value={cfg.overlay_layout ?? "default"}
                options={overlayLayoutOptions}
                onChange={setOverlayLayout}
              />
            </label>
            <p class="side-hint">{$t("settings.overlayLayoutHint")}</p>
            <div class="settings-field" style="margin-top:14px;">
              <span>{$t("settings.overlayToastStyle")}</span>
              <div
                class="hud-style-grid"
                role="group"
                aria-label={$t("settings.overlayToastStyle")}
              >
                {#each overlayToastStyleOptions as option}
                  <button
                    type="button"
                    class="hud-style-card"
                    class:active={(cfg.overlay_toast_style ?? "glass") === option.value}
                    aria-pressed={(cfg.overlay_toast_style ?? "glass") === option.value}
                    onclick={() => setOverlayToastStyle(option.value)}
                  >
                    <span class="hud-style-preview" data-style={option.value}>
                      <span class="hud-preview-box">
                        <span class="hud-preview-fps">{$t("settings.overlayToastPreviewTitle")}</span>
                        <span class="hud-preview-res">F10 · PNG</span>
                      </span>
                    </span>
                    <span class="hud-style-name">{option.label}</span>
                    <span class="hud-style-check" aria-hidden="true">
                      <Icon name="check" size={12} />
                    </span>
                  </button>
                {/each}
              </div>
            </div>
            <p class="side-hint">{$t("settings.overlayToastStyleHint")}</p>
            <div class="settings-field" style="margin-top:14px;">
              <span>
                {$t("settings.overlayToastDuration")} · {((cfg.overlay_toast_duration_ms ?? 3500) / 1000).toFixed(1)} s
              </span>
              <input
                class="settings-range"
                type="range"
                min="1000"
                max="10000"
                step="250"
                value={cfg.overlay_toast_duration_ms ?? 3500}
                oninput={(event) => patchCfg({
                  overlay_toast_duration_ms: Number(event.currentTarget.value),
                })}
                onchange={(event) => setOverlayToastDuration(event.currentTarget.value)}
              />
            </div>
            <p class="side-hint">{$t("settings.overlayToastDurationHint")}</p>
            <div class="settings-grid" style="margin-top:4px;">
              <label class="settings-field">
                <span>{$t("settings.overlayToastPosition")}</span>
                <Dropdown
                  value={cfg.overlay_toast_position ?? "top_left"}
                  options={overlayPositionOptions}
                  onChange={(value) => setOverlayPosition("overlay_toast_position", value)}
                />
              </label>
              <label class="settings-field">
                <span>{$t("settings.overlayHudPosition")}</span>
                <Dropdown
                  value={cfg.overlay_hud_position ?? "top_left"}
                  options={overlayPositionOptions}
                  onChange={(value) => setOverlayPosition("overlay_hud_position", value)}
                />
              </label>
            </div>
            <p class="side-hint">{$t("settings.overlayPositionHint")}</p>
          </section>
        {/if}

        <section class="side-section">
          <h4><Icon name="camera" size={16} />{$t("settings.screenshots")}</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.screenshots_enabled} onchange={save} />
            {$t("settings.screenshotsEnabled")}
          </label>
          <p class="side-hint">{$t("settings.screenshotsHint")}</p>
          {#if cfg.screenshots_enabled}
            <p class="shot-hotkey">{$t("settings.screenshotHotkey")}</p>
            <label class="check-row" style="margin-top:14px;">
              <input type="checkbox" bind:checked={cfg.vulkan_overlay} onchange={save} />
              {$t("settings.vulkanOverlay")}
            </label>
            <p class="side-hint">{$t("settings.vulkanOverlayHint")}</p>
          {/if}
        </section>

        <ScreenshotGallery {mediaBase} {onToast} />
      {:else if tab === "controls"}
        <section class="side-section">
          <h4><Icon name="gamepad" size={16} />{$t("settings.input")}</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.gamepad_enabled} onchange={save} />
            {$t("settings.gamepad")}
          </label>
          <p class="side-hint">{$t("settings.gamepadHint")}</p>
          <label class="check-row" style="margin-top:14px;">
            <input
              type="checkbox"
              bind:checked={cfg.gamepad_priority}
              onchange={toggleGamepadPriority}
            />
            {$t("settings.gamepadPriority")}
          </label>
          <p class="side-hint">{$t("settings.gamepadPriorityHint")}</p>
          <label class="check-row" style="margin-top:14px;">
            <input type="checkbox" bind:checked={cfg.nav_sounds} onchange={save} />
            {$t("settings.navSounds")}
          </label>
          <p class="side-hint">{$t("settings.navSoundsHint")}</p>
          {#if cfg.gamepad_enabled}
            <p class="side-hint">
              {gamepadInfo?.name
                ? $t("settings.gamepadDetected", { values: { name: gamepadInfo.name } })
                : $t("settings.gamepadNotDetected")}
            </p>
            <label class="settings-field inline">
              <span>{$t("settings.gamepadLayout")}</span>
              <Dropdown
                value={cfg.gamepad_layout ?? "auto"}
                options={gamepadLayoutOptions}
                onChange={setGamepadLayout}
              />
            </label>
            <p class="side-hint">{$t("settings.gamepadBindingsHint")}</p>
            <div class="gamepad-bindings">
              {#each gamepadActions as action (action.key)}
                <label class="settings-field">
                  <span>{action.label}</span>
                  <Dropdown
                    value={action.value}
                    options={gamepadButtonOptions}
                    onChange={(value) => setGamepadBinding(action.key, value)}
                  />
                </label>
              {/each}
            </div>
          {/if}
        </section>
      {:else if tab === "appearance"}
        <section class="side-section">
          <h4><Icon name="sparkles" size={16} />{$t("settings.animatedBackground")}</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.light_rays} onchange={save} />
            {$t("settings.enableAnimatedBackground")}
          </label>
          {#if cfg.light_rays}
            <div class="settings-grid">
              <label class="settings-field">
                <span>{$t("settings.backgroundEffect")}</span>
                <Dropdown value={cfg.background_effect ?? "light_rays"} options={effectOptions} onChange={setBackgroundEffect} />
              </label>
              <label class="settings-field">
                <span>{$t("settings.backgroundFps")}</span>
                <Dropdown value={fpsMode} options={fpsOptions} onChange={setBackgroundFps} />
              </label>
            </div>
            {#if fpsMode === "custom"}
              <label class="settings-field inline">
                <span>{$t("settings.backgroundFpsCustom")}</span>
                <input
                  class="settings-input"
                  type="number"
                  min="1"
                  max="240"
                  value={cfg.background_fps}
                  onchange={(e) => setCustomFps(e.currentTarget.value)}
                />
              </label>
            {/if}
            <label class="settings-field">
              <span>{$t("settings.backgroundOnGame")}</span>
              <Dropdown
                value={cfg.background_on_game ?? "pause"}
                options={backgroundOnGameOptions}
                onChange={setBackgroundOnGame}
              />
            </label>
            <p class="side-hint">{$t("settings.backgroundOnGameHint")}</p>
            {#if cfg.background_effect === "grid_distortion"}
              <p class="side-hint">{$t("settings.gridDistortionHint")}</p>
            {:else}
              <label class="settings-field inline">
                <span>{$t("settings.backgroundColors")}</span>
                <Dropdown value={cfg.background_colors ?? "neutral"} options={colorOptions} onChange={setBackgroundColors} />
              </label>
            {/if}
          {/if}
          <label class="check-row" style="margin-top:14px;">
            <input type="checkbox" bind:checked={cfg.bg_clear_on_leave} onchange={save} />
            {$t("settings.clearBackgroundOnLeave")}
          </label>
          <p class="side-hint">{$t("settings.animatedBackgroundHint")}</p>
          <p class="side-hint">{$t("settings.clearBackgroundOnLeaveHint")}</p>
        </section>
      {:else if tab === "integrations"}
        <section class="side-section">
          <h4><Icon name="image" size={16} />SteamGridDB</h4>
          <input
            class="settings-input"
            bind:value={cfg.steamgrid_key}
            onchange={save}
            placeholder={$t("settings.apiKey")}
          />
          <label class="check-row" style="margin-top:8px;">
            <input type="checkbox" bind:checked={cfg.steamgrid_enabled} onchange={save} />
            {$t("settings.downloadArt")}
          </label>
          <div class="side-row" style="margin-top:8px;">
            <button
              class="ghost btn-loading"
              disabled={busy.art}
              aria-busy={busy.art}
              onclick={onFetchArt}
            >
              {#if busy.art}<Spinner size={14} />{/if}
              {busy.art ? $t("settings.syncing") : $t("settings.syncArt")}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4><Icon name="gauge" size={16} />ProtonDB</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.protondb_enabled} onchange={save} />
            {$t("settings.checkCompat")}
          </label>
          <div class="side-row" style="margin-top:8px;">
            <button
              class="ghost btn-loading"
              disabled={busy.tiers}
              aria-busy={busy.tiers}
              onclick={onFetchTiers}
            >
              {#if busy.tiers}<Spinner size={14} />{/if}
              {busy.tiers ? $t("settings.syncing") : $t("settings.syncTiers")}
            </button>
          </div>
        </section>
      {:else if tab === "compat"}
        <section class="side-section">
          <h4><Icon name="folder" size={16} />{$t("settings.prefixes")}</h4>
          <p class="side-path" class:empty={!cfg.prefix_root}>
            {cfg.prefix_root ?? (dataDir ? `${dataDir}/prefixes` : $t("settings.defaultPrefix"))}
          </p>
          <div class="side-row">
            <button class="ghost" onclick={pickPrefixRoot}>{$t("settings.chooseFolder")}</button>
            {#if cfg.prefix_root}
              <button class="ghost" onclick={clearPrefixRoot}>{$t("common.reset")}</button>
            {/if}
          </div>
          <p class="side-hint">{$t("settings.prefixRootHint")}</p>
        </section>

        <section class="side-section">
          <h4><Icon name="wine" size={16} />{$t("settings.compatLayer")}</h4>
          <Dropdown value={cfg.default_proton} options={protonOptions} onChange={setProton} />
          <p class="side-hint">
            {$t("settings.defaultProtonHint")}
          </p>
        </section>

        <section class="side-section">
          <h4><Icon name="wine" size={16} />Wine</h4>
          <label class="settings-field">
            <span>WINEDEBUG</span>
            <input class="settings-input" bind:value={cfg.wine_debug} onchange={save} placeholder="-all" />
          </label>
          <label class="settings-field">
            <span>WINEDLLOVERRIDES</span>
            <input
              class="settings-input"
              bind:value={cfg.wine_dll_overrides}
              onchange={save}
              placeholder="d3d11=n,b;..."
            />
          </label>
          <p class="side-hint">{$t("settings.wineHint")}</p>
        </section>

        <section class="side-section">
          <h4><Icon name="gauge" size={16} />MangoHud</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.mangohud} onchange={save} />
            {$t("settings.enableMangoHud")}
          </label>
          <label class="settings-field">
            <span>{$t("settings.paramsOptional")}</span>
            <input
              class="settings-input"
              bind:value={cfg.mangohud_config}
              onchange={save}
              placeholder="fps_limit=60,gpu_stats"
            />
          </label>
          <p class="side-hint">{$t("settings.mangoHudHint")}</p>
        </section>

        <section class="side-section">
          <h4><Icon name="zap" size={16} />GameMode</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.gamemode} onchange={save} />
            {$t("settings.enableGameMode")}
          </label>
          <p class="side-hint">{$t("settings.gameModeHint")}</p>
        </section>
      {:else}
        <section class="side-section">
          <h4><Icon name="trash" size={16} />{$t("settings.dangerZone")}</h4>
          <p class="side-hint">{$t("settings.deleteDataHint")}</p>
          <div class="side-row" style="margin-top:10px;">
            <button type="button" class="ghost danger-tint btn-with-icon" onclick={() => (deleteDataOpen = true)}>
              <Icon name="trash" size={14} />
              {$t("settings.deleteData")}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4><Icon name="scroll-text" size={16} />{$t("settings.log")}</h4>
          {#if log.length}
            <div class="settings-log scroll">
              {#each log as line}<div>{line}</div>{/each}
            </div>
          {:else}
            <p class="side-hint">{$t("settings.noLog")}</p>
          {/if}
        </section>
      {/if}
      </div>
    </div>
  </div>
</div>

<ConfirmDialog
  open={Boolean(folderToRemove)}
  title={$t("settings.removeFolderTitle")}
  message={$t("settings.removeFolderBody", { values: { path: folderToRemove ?? "" } })}
  confirmLabel={$t("common.delete")}
  onConfirm={confirmRemoveFolder}
  onCancel={() => (folderToRemove = null)}
/>

<ConfirmDialog
  open={resetPrefixOpen}
  title={$t("settings.resetPrefixTitle")}
  message={$t("settings.resetPrefixBody")}
  confirmLabel={$t("common.reset")}
  onConfirm={confirmClearPrefixRoot}
  onCancel={() => (resetPrefixOpen = false)}
/>

<ConfirmDialog
  open={deleteDataOpen}
  title={$t("settings.deleteDataTitle")}
  message={$t("settings.deleteDataBody")}
  confirmLabel={$t("settings.deleteDataConfirm")}
  busy={deleteDataBusy}
  onConfirm={confirmDeleteData}
  onCancel={() => { if (!deleteDataBusy) deleteDataOpen = false; }}
/>

{#if manualOpen}
  <div class="modal-backdrop" onclick={closeManualModal} data-gamepad-action="back" data-gamepad-label={$t("common.close")} transition:modalBackdrop>
    <div class="modal glass manual-modal has-head" onclick={(e) => e.stopPropagation()} in:modalPanelIn out:modalPanelOut>
      <header class="modal-head">
        <h3>{$t("settings.manualGameTitle")}</h3>
        <button
          type="button"
          class="modal-close"
          data-gamepad-skip
          onclick={closeManualModal}
          aria-label={$t("common.close")}
          title={$t("common.close")}
        >
          <Icon name="close" size={18} />
        </button>
      </header>
      <div class="modal-body">

      <div class="settings-field">
        <span>{$t("settings.manualExeLabel")}</span>
        <div class="folder-add">
          <input
            class="settings-input"
            value={manualExe}
            oninput={(e) => applyManualExe(e.currentTarget.value)}
            placeholder={$t("settings.manualExePlaceholder")}
          />
          <button type="button" class="ghost" onclick={pickManualExe}>{$t("detail.choose")}</button>
        </div>
      </div>

      <label class="settings-field">
        <span>{$t("settings.manualTitleLabel")}</span>
        <input
          class="settings-input"
          bind:value={manualTitle}
          oninput={() => (manualTitleEdited = true)}
          placeholder={$t("settings.manualTitlePlaceholder")}
          onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); submitManualGame(); } }}
        />
      </label>

      <div class="settings-field">
        <span>{$t("settings.manualDirLabel")}</span>
        <div class="folder-add">
          <input
            class="settings-input"
            bind:value={manualDir}
            oninput={() => (manualDirEdited = true)}
            placeholder={$t("settings.manualDirPlaceholder")}
          />
          <button type="button" class="ghost" onclick={pickManualDir}>{$t("detail.choose")}</button>
        </div>
      </div>

      {#if linux}
        <div class="settings-field">
          <span>{$t("settings.manualPlatformLabel")}</span>
          <label class="side-select">
            <select bind:value={manualPlatform}>
              <option value="">{$t("common.automatic")}</option>
              <option value="windows">Windows</option>
              <option value="linux">Linux</option>
            </select>
            <Icon name="chevron" size={12} />
          </label>
        </div>
      {/if}

      {#if manualError}
        <p class="manual-error">{manualError}</p>
      {/if}
      </div>

      <div class="side-footer">
        <button type="button" class="ghost" disabled={manualBusy} onclick={closeManualModal}>{$t("common.cancel")}</button>
        <button
          type="button"
          class="primary btn-loading"
          disabled={manualBusy || !manualExe.trim()}
          aria-busy={manualBusy}
          onclick={submitManualGame}
        >
          {#if manualBusy}<Spinner size={14} />{/if}
          {manualBusy ? $t("settings.addingGame") : $t("settings.addManualConfirm")}
        </button>
      </div>
    </div>
  </div>
{/if}

<ConfirmDialog
  open={discardManualOpen}
  title={$t("settings.discardManualTitle")}
  message={$t("settings.discardManualBody")}
  confirmLabel={$t("settings.discardManualConfirm")}
  onConfirm={discardManual}
  onCancel={() => (discardManualOpen = false)}
/>
