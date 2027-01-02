<script>
  import { onMount, tick } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Dropdown from "./Dropdown.svelte";
  import Icon from "./Icon.svelte";
  import { mediaUrl } from "../lib/tauri";
  import { t } from "../lib/i18n";

  export let query = "";
  export let onQuery = () => {};
  export let prefs = { sort: "recent", source: null, platform: null, favorites_only: false, library_order: [], rail_order: [] };
  export let onPrefsChange = () => {};
  export let back = false;
  export let onBack = () => {};
  export let settings = false;
  export let onSettings = () => {};
  export let profile = false;
  export let onProfile = () => {};
  export let account = null;
  export let console = false;
  export let onConsole = () => {};
  export let consoleTab = "library";
  export let onConsoleTab = () => {};
  export let systemBattery = null;
  export let gamepadInfo = null;
  export let folders = [];
  export let activeFolder = null;
  export let onOpenFolder = () => {};
  export let onCreateFolder = () => {};
  export let onDeleteFolder = () => {};
  export let running = null;
  export let lastSession = null;
  export let mediaBase = "";
  export let hyprland = false;
  export let onOpenRunning = () => {};
  export let onOpenLastSession = () => {};

  $: battery = gamepadInfo?.battery ?? null;
  $: batteryPercent = typeof battery?.percent === "number"
    ? Math.max(0, Math.min(100, Math.round(battery.percent)))
    : null;
  $: batteryText = batteryPercent !== null ? `${batteryPercent}%` : battery?.state === "wired" ? "USB" : "";
  $: batteryStateLabel = battery
    ? ({
        unknown: $t("gamepad.batteryUnknown"),
        wired: $t("gamepad.batteryWired"),
        discharging: $t("gamepad.batteryDischarging"),
        charging: $t("gamepad.batteryCharging"),
        charged: $t("gamepad.batteryCharged"),
      }[battery.state] ?? "")
    : "";
  $: gamepadTitle = gamepadInfo?.name
    ? [gamepadInfo.name, batteryStateLabel, batteryPercent !== null ? `${batteryPercent}%` : ""]
        .filter(Boolean)
        .join(" · ")
    : "";

  let now = new Date();
  let sessionNow = Date.now();
  onMount(() => {
    const timer = setInterval(() => {
      now = new Date();
      sessionNow = Date.now();
    }, 1000);
    return () => clearInterval(timer);
  });
  $: clock = `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`;

  function pad(value) {
    return String(value).padStart(2, "0");
  }

  function formatSession(total) {
    const seconds = Math.max(0, Math.floor(total));
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    const rest = seconds % 60;
    return hours > 0 ? `${hours}:${pad(minutes)}:${pad(rest)}` : `${pad(minutes)}:${pad(rest)}`;
  }

  $: sessionSeconds = running?.started_at
    ? Math.max(0, Math.floor(sessionNow / 1000) - running.started_at)
    : 0;
  $: sessionTime = running?.launching
    ? running.creating_prefix
      ? $t("detail.creatingPrefix")
      : $t("card.launching")
    : formatSession(sessionSeconds);
  $: runningTitle = running
    ? running.launching
      ? running.creating_prefix
        ? $t("titlebar.creatingPrefixTitle", { values: { name: running.title } })
        : $t("titlebar.launchingTitle", { values: { name: running.title } })
      : $t("titlebar.inGameTitle", { values: { name: running.title } })
    : "";
  $: lastSessionTime = lastSession?.last_session_min
    ? formatSession(lastSession.last_session_min * 60)
    : "";
  $: lastSessionTitle = lastSession
    ? $t("titlebar.lastSessionTitle", {
        values: { name: lastSession.title, time: lastSessionTime },
      })
    : "";
  $: accountInitial = (account?.user?.display_name || account?.user?.email || "?")
    .trim()
    .slice(0, 1)
    .toUpperCase();
  $: systemPercent = typeof systemBattery?.percent === "number"
    ? Math.max(0, Math.min(100, Math.round(systemBattery.percent)))
    : null;
  $: systemState = systemBattery?.state ?? null;
  $: gamepadLow = batteryPercent !== null && batteryPercent <= 20 && battery?.state !== "charging";
  $: gamepadCharging = battery?.state === "charging";
  $: systemLow = systemPercent !== null && systemPercent <= 20 && systemState === "discharging";
  $: systemCharging = systemState === "charging";
  $: systemIcon = systemState === "charging"
    ? "battery-charging"
    : systemPercent === null
      ? "battery"
      : systemPercent <= 20
        ? "battery-low"
        : systemPercent <= 60
          ? "battery-medium"
          : "battery-full";

  $: sorts = [
    { value: "recent", label: $t("titlebar.sortRecent") },
    { value: "name", label: $t("titlebar.sortName") },
    { value: "playtime", label: $t("titlebar.sortPlaytime") },
    { value: "size", label: $t("titlebar.sortSize") },
    { value: "manual", label: $t("titlebar.sortManual") },
  ];

  $: sources = [
    { value: "", label: $t("titlebar.sourceAll") },
    { value: "steam", label: "Steam" },
    { value: "epic", label: "Epic" },
    { value: "heroic", label: "Heroic" },
    { value: "hydra", label: "Hydra" },
    { value: "emulation", label: $t("titlebar.sourceEmulation") },
    {
      value: "folders",
      label: $t("titlebar.sourceFolders"),
      children: [
        ...folders.map((folder) => ({ value: `collection:${folder.id}`, label: folder.name })),
        ...(folders.length ? [{ divider: true }] : []),
        { label: $t("folders.new"), icon: "plus", onSelect: onCreateFolder },
      ],
    },
  ];

  // La colección abierta comparte el desplegable de origen, tras un separador.
  $: sourceValue = activeFolder ? `collection:${activeFolder}` : prefs.source ?? "";

  $: platforms = [
    { value: "", label: $t("titlebar.platformAll") },
    { value: "windows", label: "Windows" },
    { value: "linux", label: "Linux" },
  ];

  $: extras = [
    {
      label: $t("titlebar.favoritesOnly"),
      active: prefs.favorites_only,
      onSelect: () => update({ favorites_only: !prefs.favorites_only }),
    },
  ];
  $: sourceExtras = activeFolder
    ? [
        {
          label: $t("folders.delete"),
          icon: "close",
          danger: true,
          onSelect: () => onDeleteFolder(folders.find((folder) => folder.id === activeFolder)),
        },
      ]
    : [];

  function update(patch) {
    onPrefsChange({ ...prefs, ...patch });
  }

  function pickSource(value) {
    if (value.startsWith("collection:")) {
      onOpenFolder(value.slice("collection:".length));
      update({ source: null });
      return;
    }
    onOpenFolder(null);
    update({ source: value || null });
  }

  const appWindow = getCurrentWindow();

  let open = false;
  let inputEl = null;

  function minimize() {
    appWindow.minimize();
  }

  // En Linux `maximizable: false` no llega al gestor de ventanas y el doble
  // clic del arrastre maximiza igual. Bloqueamos solo ese gesto en el fondo.
  function noMaximize(node) {
    function onMouseDown(e) {
      if (e.button !== 0 || e.detail !== 2) return;
      if (!(e.target instanceof HTMLElement)) return;
      if (!e.target.closest('[data-tauri-drag-region="deep"]')) return;
      if (e.target.closest('[data-tauri-drag-region="false"]')) return;
      e.stopPropagation();
      e.preventDefault();
    }
    node.addEventListener("mousedown", onMouseDown, true);
    return {
      destroy() {
        node.removeEventListener("mousedown", onMouseDown, true);
      },
    };
  }

  function close() {
    appWindow.close();
  }

  async function toggleSearch() {
    if (open) {
      open = false;
      onQuery("");
      return;
    }
    open = true;
    await tick();
    inputEl?.focus();
  }
</script>

<div class="titlebar" class:with-gamepad={gamepadInfo?.name} class:console-mode={console} data-tauri-drag-region="deep" use:noMaximize>

  {#if console}
    <div class="console-topbar">
      <div class="console-tabs">
        <button
          class="console-tab"
          class:active={!settings && !profile && consoleTab !== "favorites"}
          data-tauri-drag-region="false"
          onclick={() => onConsoleTab("library")}
        >
          <span>{$t("titlebar.libraryTab")}</span>
          <span class="console-tab-bold" aria-hidden="true">{$t("titlebar.libraryTab")}</span>
        </button>
        <button
          class="console-tab"
          class:active={!settings && !profile && consoleTab === "favorites"}
          data-tauri-drag-region="false"
          onclick={() => onConsoleTab("favorites")}
        >
          <span>{$t("titlebar.favoritesTab")}</span>
          <span class="console-tab-bold" aria-hidden="true">{$t("titlebar.favoritesTab")}</span>
        </button>
        <button
          class="console-tab"
          class:active={settings}
          data-tauri-drag-region="false"
          onclick={() => onConsoleTab("settings")}
        >
          <span>{$t("titlebar.settingsTab")}</span>
          <span class="console-tab-bold" aria-hidden="true">{$t("titlebar.settingsTab")}</span>
        </button>
      </div>

      <div class="console-status">
        <div
          class="console-status-item"
          class:low={gamepadLow}
          class:charging={gamepadCharging}
          title={gamepadTitle || $t("gamepad.batteryUnknown")}
        >
          <Icon name="gamepad" size={15} />
          <span>{batteryText || "—"}</span>
          {#if battery?.state === "charging"}
            <span class="title-charging"><Icon name="zap" size={10} /></span>
          {/if}
        </div>
        <div
          class="console-status-item"
          class:low={systemLow}
          class:charging={systemCharging}
          title={$t("titlebar.systemBattery")}
        >
          <Icon name={systemIcon} size={15} />
          <span>{systemPercent !== null ? `${systemPercent}%` : "AC"}</span>
          {#if systemState === "charging"}
            <Icon name="zap" size={10} />
          {/if}
        </div>
        <button
          class="title-profile console-profile"
          class:active={profile}
          data-tauri-drag-region="false"
          onclick={onProfile}
          aria-label={$t("titlebar.profile")}
          title={$t("titlebar.profile")}
        >
          {#if account?.signed_in}
            {#if account.user?.avatar_url}
              <img class="title-profile-avatar" src={account.user.avatar_url} alt="" draggable="false" />
            {:else}
              <span class="title-profile-initial">{accountInitial}</span>
            {/if}
          {:else}
            <Icon name="user" size={15} />
          {/if}
        </button>
        <div class="console-clock">{clock}</div>
      </div>
    </div>
  {:else}
    {#if !back && !settings}
      <div class="title-filters" data-tauri-drag-region="false">
        <Dropdown value={prefs.sort} options={sorts} onChange={(sort) => update({ sort })} {extras} />
        <Dropdown
          prefix={$t("titlebar.source")}
          value={sourceValue}
          options={sources}
          onChange={pickSource}
          extras={sourceExtras}
        />
        <Dropdown
          prefix={$t("titlebar.platform")}
          value={prefs.platform ?? ""}
          options={platforms}
          onChange={(platform) => update({ platform: platform || null })}
        />
        <button
          type="button"
          class="title-filter-toggle"
          class:active={prefs.source === "emulation"}
          aria-pressed={prefs.source === "emulation"}
          title={$t("titlebar.sourceEmulation")}
          data-tauri-drag-region="false"
          onclick={() => update({ source: prefs.source === "emulation" ? null : "emulation" })}
        >
          <Icon name="gamepad" size={14} />
          <span>{$t("titlebar.sourceEmulation")}</span>
        </button>
      </div>
    {/if}
    <div class="title-actions">
    {#if !back && !settings}
      <div class="title-search" class:open data-tauri-drag-region="false">
        <input
          bind:this={inputEl}
          value={query}
          placeholder={$t("titlebar.searchPlaceholder")}
          oninput={(e) => onQuery(e.currentTarget.value)}
          onkeydown={(e) => { if (e.key === "Escape") toggleSearch(); }}
        />
        <button class="title-search-btn" onclick={toggleSearch} aria-label={open ? $t("titlebar.closeSearch") : $t("titlebar.search")}>
          <Icon name="search" size={14} />
        </button>
      </div>
    {/if}

    {#if running}
      <button
        class="title-running"
        class:launching={running.launching}
        data-tauri-drag-region="false"
        onclick={onOpenRunning}
        title={runningTitle}
        aria-label={runningTitle}
      >
        {#if running.art?.icon}
          <img src={mediaUrl(mediaBase, running.art.icon, 72)} alt="" draggable="false" />
        {:else}
          <i class="running-dot"></i>
        {/if}
        <span class="title-running-name">{running.title}</span>
        <span class="title-running-time">{sessionTime}</span>
      </button>
    {:else if lastSession && lastSessionTime}
      <button
        class="title-running last-session"
        data-tauri-drag-region="false"
        onclick={onOpenLastSession}
        title={lastSessionTitle}
        aria-label={lastSessionTitle}
      >
        {#if lastSession.art?.icon}
          <img src={mediaUrl(mediaBase, lastSession.art.icon, 72)} alt="" draggable="false" />
        {:else}
          <i class="running-dot"></i>
        {/if}
        <span class="title-running-name">{lastSession.title}</span>
        <span class="title-running-time">{lastSessionTime}</span>
      </button>
    {/if}

    {#if gamepadInfo?.name}
      <div
        class="title-gamepad"
        class:low={batteryPercent !== null && batteryPercent <= 15 && battery?.state === "discharging"}
        title={gamepadTitle}
        data-tauri-drag-region="false"
      >
        <Icon name="gamepad" size={15} />
        {#if batteryText}
          <span class="title-battery">{batteryText}</span>
        {/if}
        {#if battery?.state === "charging"}
          <span class="title-charging"><Icon name="zap" size={10} /></span>
        {/if}
      </div>
    {/if}

    <button
      class="title-profile"
      class:active={profile}
      data-tauri-drag-region="false"
      onclick={onProfile}
      aria-label={$t("titlebar.profile")}
      title={$t("titlebar.profile")}
    >
      {#if account?.signed_in}
        {#if account.user?.avatar_url}
          <img class="title-profile-avatar" src={account.user.avatar_url} alt="" draggable="false" />
        {:else}
          <span class="title-profile-initial">{accountInitial}</span>
        {/if}
      {:else}
        <Icon name="user" size={15} />
      {/if}
    </button>

    <button
      class="title-console"
      data-tauri-drag-region="false"
      onclick={onConsole}
      aria-label={$t("titlebar.console")}
    >
      <Icon name="tv" size={15} />
    </button>

    <button
      class="title-settings"
      class:active={settings}
      data-tauri-drag-region="false"
      onclick={onSettings}
      aria-label={$t("titlebar.settings")}
    >
      <Icon name="settings" size={15} />
    </button>

    {#if !hyprland}
      <div class="window-cluster" data-tauri-drag-region="false">
        <button aria-label={$t("titlebar.minimize")} onclick={minimize}><Icon name="min" size={12} /></button>
        <span class="cluster-divider"></span>
        <button class="danger" aria-label={$t("titlebar.close")} onclick={close}><Icon name="close" size={12} /></button>
      </div>
    {/if}
    </div>
  {/if}
</div>
