<script>
  import { invoke } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let cfg;
  export let log = [];
  export let busy = { scanning: false, art: false, tiers: false, prefix: false };
  export let onScan = () => {};
  export let onFetchArt = () => {};
  export let onFetchTiers = () => {};
  export let onLang = () => {};
  export let protons = [];
  export let linux = false;
  export let dataDir = "";

  $: TABS = [
    { key: "general", label: $t("settings.tabGeneral"), icon: "settings" },
    { key: "library", label: $t("settings.tabLibrary"), icon: "library" },
    { key: "integrations", label: $t("settings.tabIntegrations"), icon: "gamepad" },
    { key: "compat", label: $t("settings.tabCompat"), icon: "sliders", linux: true },
    { key: "advanced", label: $t("settings.tabAdvanced"), icon: "info" },
  ];

  let tab = "general";

  $: visibleTabs = TABS.filter((entry) => !entry.linux || linux);
  $: protonNames = [
    ...new Set([...(cfg?.default_proton ? [cfg.default_proton] : []), ...protons.map((proton) => proton.name)]),
  ];

  async function save() {
    await invoke("set_config", { cfg });
  }

  async function setLang(value) {
    cfg.lang = value;
    await save();
    onLang(value);
  }

  async function addFolder() {
    const path = prompt($t("settings.folderPrompt"));
    if (!path) return;
    cfg.watched_folders = [...cfg.watched_folders, path];
    await save();
  }

  async function pickPrefixRoot() {
    const path = await open({ directory: true, title: $t("settings.pickPrefixRootTitle") });
    if (typeof path !== "string") return;
    cfg.prefix_root = path;
    await save();
  }

  async function clearPrefixRoot() {
    cfg.prefix_root = null;
    await save();
  }
</script>

<div class="settings">
  <nav class="settings-nav">
    {#each visibleTabs as entry (entry.key)}
      <button class:active={tab === entry.key} onclick={() => (tab = entry.key)}>
        <Icon name={entry.icon} size={15} />
        {entry.label}
      </button>
    {/each}
  </nav>

  <div class="side-pane scroll">
    <div class="glass settings-card">
      {#if tab === "general"}
        <section class="side-section">
          <h4>{$t("settings.language")}</h4>
          <label class="side-select">
            <select value={cfg.lang} onchange={(e) => setLang(e.currentTarget.value)}>
              <option value="es">{$t("settings.langEs")}</option>
              <option value="en">{$t("settings.langEn")}</option>
            </select>
            <Icon name="chevron" size={12} />
          </label>
        </section>

        <section class="side-section">
          <h4>{$t("settings.input")}</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.gamepad_enabled} onchange={save} />
            {$t("settings.gamepad")}
          </label>
          <p class="side-hint">{$t("settings.gamepadHint")}</p>
        </section>

        <section class="side-section">
          <h4>{$t("settings.window")}</h4>
          <p class="side-hint">
            {$t("settings.windowHint", { values: { w: Math.round(cfg.window_size[0]), h: Math.round(cfg.window_size[1]) } })}
          </p>
        </section>
      {:else if tab === "library"}
        <section class="side-section">
          <h4>{$t("settings.launchers")}</h4>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_steam} onchange={save} /> Steam</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_epic} onchange={save} /> Epic</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_heroic} onchange={save} /> Heroic</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_hydra} onchange={save} /> Hydra</label>
          <label class="check-row"><input type="checkbox" bind:checked={cfg.scan_desktop} onchange={save} /> Desktop</label>
          <div class="side-row" style="margin-top:12px;">
            <button class="primary" disabled={busy.scanning} onclick={onScan}>
              {busy.scanning ? $t("settings.scanning") : $t("settings.scanNow")}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4>{$t("settings.watchedFolders")}</h4>
          {#if cfg.watched_folders.length}
            <ul class="settings-list">
              {#each cfg.watched_folders as folder}
                <li>{folder}</li>
              {/each}
            </ul>
          {:else}
            <p class="side-hint">{$t("settings.noWatched")}</p>
          {/if}
          <button class="ghost" style="margin-top:8px;" onclick={addFolder}>{$t("settings.addFolder")}</button>
        </section>
      {:else if tab === "integrations"}
        <section class="side-section">
          <h4>SteamGridDB</h4>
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
            <button class="ghost" disabled={busy.art} onclick={onFetchArt}>
              {busy.art ? $t("settings.syncing") : $t("settings.syncArt")}
            </button>
          </div>
        </section>

        <section class="side-section">
          <h4>ProtonDB</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.protondb_enabled} onchange={save} />
            {$t("settings.checkCompat")}
          </label>
          <div class="side-row" style="margin-top:8px;">
            <button class="ghost" disabled={busy.tiers} onclick={onFetchTiers}>
              {busy.tiers ? $t("settings.syncing") : $t("settings.syncTiers")}
            </button>
          </div>
        </section>
      {:else if tab === "compat"}
        <section class="side-section">
          <h4>{$t("settings.prefixes")}</h4>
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
          <h4>{$t("settings.compatLayer")}</h4>
          <label class="side-select">
            <select bind:value={cfg.default_proton} onchange={save}>
              <option value="">{$t("common.automatic")}</option>
              {#each protonNames as name (name)}
                <option value={name}>{name}</option>
              {/each}
            </select>
            <Icon name="chevron" size={12} />
          </label>
          <p class="side-hint">
            {$t("settings.defaultProtonHint")}
          </p>
        </section>

        <section class="side-section">
          <h4>Wine</h4>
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
          <h4>MangoHud</h4>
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
          <h4>GameMode</h4>
          <label class="check-row">
            <input type="checkbox" bind:checked={cfg.gamemode} onchange={save} />
            {$t("settings.enableGameMode")}
          </label>
          <p class="side-hint">{$t("settings.gameModeHint")}</p>
        </section>
      {:else}
        <section class="side-section">
          <h4>{$t("settings.log")}</h4>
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
