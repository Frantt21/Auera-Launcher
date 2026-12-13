<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import Dropdown from "./Dropdown.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let mode = "versions";
  export let status = null;
  export let onUpdated = () => {};
  export let onToast = () => {};

  let kind = "vanilla";
  let gameVersion = "";
  let loaderVersion = "";
  let catalog = [];
  let selectedCatalog = "";
  let filter = "";
  let catalogBusy = false;
  let installBusy = false;
  let progress = null;
  let removeId = null;

  let logs = [];
  let logsBusy = false;
  let activeLog = null;
  let activeLogText = "";
  let logRoot = null;

  let formRoot = "";
  let formUsername = "";
  let formJava = "";
  let formJvm = "";
  let formGame = "";
  let formReady = false;

  $: current = status?.selected ?? status?.settings?.version ?? null;
  $: installed = status?.versions ?? [];
  $: filteredCatalog = filterCatalog(catalog, filter);
  $: target = kind === "vanilla"
    ? (selectedCatalog || gameVersion.trim())
    : (selectedCatalog || loaderVersion.trim());
  $: canInstall = !installBusy
    && Boolean(target)
    && (kind === "vanilla" || kind === "neoforge" || Boolean(gameVersion.trim()));
  $: kindOptions = [
    { value: "vanilla", label: $t("minecraft.vanilla") },
    { value: "fabric", label: $t("minecraft.fabric") },
    { value: "quilt", label: $t("minecraft.quilt") },
    { value: "forge", label: $t("minecraft.forge") },
    { value: "neoforge", label: $t("minecraft.neoforge") },
  ];
  $: percent = progress?.total
    ? Math.min(100, Math.round((progress.current / progress.total) * 100))
    : null;

  $: if (status?.settings && !formReady) {
    fillForm(status);
    formReady = true;
  }

  $: if (mode === "logs" && status?.root && logRoot !== status.root) {
    logRoot = status.root;
    loadLogs();
  }

  onMount(() => {
    let off = null;
    listen("minecraft-progress", (event) => {
      progress = event.payload;
      if (event.payload?.stage === "done") installBusy = false;
    }).then((unlisten) => { off = unlisten; });
    return () => off?.();
  });

  function fillForm(next) {
    formRoot = next.settings?.root ?? "";
    formUsername = next.settings?.username ?? "";
    formJava = next.settings?.java ?? "";
    formJvm = next.settings?.jvm_args ?? "";
    formGame = next.settings?.game_args ?? "";
  }

  function applyStatus(next) {
    status = next;
    fillForm(next);
    formReady = true;
    onUpdated(next);
  }

  function filterCatalog(entries, query) {
    const needle = query.trim().toLowerCase();
    const list = needle
      ? entries.filter((entry) => `${entry.label} ${entry.id} ${entry.game_version ?? ""}`.toLowerCase().includes(needle))
      : entries;
    return list.slice(0, 160);
  }

  async function useVersion(id) {
    try {
      const next = await invoke("minecraft_set_version", { version: id });
      applyStatus(next);
    } catch (e) {
      onToast(String(e));
    }
  }

  async function removeVersion(id) {
    if (removeId !== id) {
      removeId = id;
      return;
    }
    removeId = null;
    try {
      const next = await invoke("minecraft_remove_version", { version: id });
      applyStatus(next);
      activeLog = null;
      activeLogText = "";
    } catch (e) {
      onToast(String(e));
    }
  }

  async function refresh() {
    try {
      applyStatus(await invoke("minecraft_refresh"));
    } catch (e) {
      onToast(String(e));
    }
  }

  async function saveSettings() {
    try {
      const settings = {
        root: formRoot.trim() || null,
        version: status?.settings?.version ?? current ?? null,
        username: formUsername.trim() || status?.settings?.username || "Player",
        jvm_args: formJvm,
        game_args: formGame,
        java: formJava.trim(),
      };
      const next = await invoke("minecraft_set_settings", { settings });
      applyStatus(next);
      onToast($t("minecraft.saved"));
    } catch (e) {
      onToast(String(e));
    }
  }

  async function pickRoot() {
    const path = await open({ directory: true, multiple: false, title: $t("minecraft.root") });
    if (typeof path === "string") formRoot = path;
  }

  async function pickJava() {
    const path = await open({ multiple: false, title: $t("minecraft.java") });
    if (typeof path === "string") formJava = path;
  }

  function resetRoot() {
    formRoot = "";
    saveSettings();
  }

  function changeKind(value) {
    kind = value;
    catalog = [];
    selectedCatalog = "";
    filter = "";
    progress = null;
  }

  async function loadCatalog() {
    catalogBusy = true;
    catalog = [];
    selectedCatalog = "";
    try {
      const entries = await invoke("minecraft_catalog", {
        kind,
        gameVersion: kind === "vanilla" ? null : gameVersion.trim(),
      });
      catalog = entries ?? [];
      if (kind !== "vanilla" && catalog.length) {
        loaderVersion = catalog[0].id;
        selectedCatalog = catalog[0].id;
      }
    } catch (e) {
      onToast(String(e));
    } finally {
      catalogBusy = false;
    }
  }

  function selectCatalog(entry) {
    selectedCatalog = entry.id;
    if (kind === "vanilla") gameVersion = entry.game_version ?? entry.id;
    else {
      loaderVersion = entry.id;
      if (!gameVersion.trim() && entry.game_version) gameVersion = entry.game_version;
    }
  }

  async function install() {
    if (!canInstall) return;
    installBusy = true;
    progress = { stage: "start", current: 0, total: 1, message: $t("minecraft.installing") };
    try {
      const request = {
        kind,
        game_version: kind === "vanilla" ? target : gameVersion.trim(),
        loader_version: kind === "vanilla" ? "" : target,
      };
      const next = await invoke("minecraft_install", { request });
      applyStatus(next);
      progress = { stage: "done", current: 1, total: 1, message: $t("minecraft.installDone", { values: { name: target } }) };
      onToast(progress.message);
      if (mode === "logs") loadLogs();
    } catch (e) {
      progress = null;
      onToast(String(e));
    } finally {
      installBusy = false;
    }
  }

  function openFolder() {
    if (!status?.root) return;
    invoke("open_path", { path: status.root }).catch((e) => onToast(String(e)));
  }

  function openLogsFolder() {
    if (!status?.root) return;
    const path = `${status.root.replace(/[\\/]+$/, "")}/logs`;
    invoke("open_path", { path }).catch((e) => onToast(String(e)));
  }

  async function loadLogs() {
    logsBusy = true;
    try {
      logs = (await invoke("minecraft_logs")) ?? [];
    } catch (e) {
      onToast(String(e));
    } finally {
      logsBusy = false;
    }
  }

  async function readLog(entry) {
    activeLog = entry.path;
    activeLogText = "";
    try {
      activeLogText = await invoke("minecraft_read_log", { path: entry.path });
    } catch (e) {
      onToast(String(e));
    }
  }

  function prettySize(bytes) {
    if (!bytes) return "0 B";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1048576) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1048576).toFixed(1)} MB`;
  }

  function prettyDate(seconds) {
    if (!seconds) return "";
    return new Date(seconds * 1000).toLocaleString();
  }
</script>

<div class="mc-panel">
  {#if mode === "versions"}
    <section class="side-section">
      <div class="mc-section-head">
        <h4><Icon name="package" size={16} />{$t("minecraft.installed")}</h4>
        <button class="ghost mc-mini" onclick={refresh}>{$t("minecraft.refresh")}</button>
      </div>
      <div class="mc-installed">
        {#each installed as version (version.id)}
          <div class="mc-version" class:active={version.id === current}>
            <div class="mc-version-main">
              <strong>{version.id}</strong>
              <span>{version.loader}{version.parent ? ` · ${version.parent}` : ""}</span>
            </div>
            <div class="mc-version-actions">
              {#if version.id === current}
                <span class="mc-pill">{$t("minecraft.inUse")}</span>
              {:else}
                <button class="ghost mc-mini" onclick={() => useVersion(version.id)}>{$t("minecraft.use")}</button>
              {/if}
              <button
                class="ghost mc-mini danger"
                onclick={() => removeVersion(version.id)}
                title={$t("minecraft.remove")}
              >
                {removeId === version.id ? $t("minecraft.confirmShort") : $t("minecraft.remove")}
              </button>
            </div>
          </div>
        {:else}
          <p class="side-hint">{$t("minecraft.noVersions")}</p>
        {/each}
      </div>
    </section>

    <section class="side-section">
      <h4><Icon name="hard-drive" size={16} />{$t("minecraft.root")}</h4>
      <p class="side-path" class:empty={!status?.root}>{status?.root ?? "—"}</p>
      <div class="mc-field">
        <input bind:value={formRoot} placeholder={status?.root ?? $t("minecraft.rootHint")} spellcheck="false" />
        <button class="ghost" onclick={pickRoot}>{$t("minecraft.browse")}</button>
      </div>
      <div class="side-row">
        <button class="ghost" onclick={resetRoot}>{$t("minecraft.detect")}</button>
        <button class="ghost" onclick={openFolder}>{$t("minecraft.openFolder")}</button>
      </div>
      <p class="side-hint">{$t("minecraft.rootHint")}</p>
    </section>

    <section class="side-section">
      <h4><Icon name="user" size={16} />{$t("minecraft.account")}</h4>
      <label class="mc-label">
        <span>{$t("minecraft.username")}</span>
        <input bind:value={formUsername} maxlength="16" spellcheck="false" />
      </label>
      <label class="mc-label">
        <span>{$t("minecraft.java")}</span>
        <div class="mc-field">
          <input bind:value={formJava} placeholder={status?.java ?? $t("minecraft.javaHint")} spellcheck="false" />
          <button class="ghost" onclick={pickJava}>{$t("minecraft.browse")}</button>
        </div>
      </label>
      <p class="side-hint">{$t("minecraft.usernameHint")}</p>
      <p class="side-hint">{$t("minecraft.javaHint")}</p>
    </section>

    <section class="side-section">
      <h4><Icon name="file-terminal" size={16} />{$t("minecraft.arguments")}</h4>
      <label class="mc-label">
        <span>{$t("minecraft.jvmArgs")}</span>
        <input bind:value={formJvm} placeholder="-Xmx4G" spellcheck="false" />
      </label>
      <label class="mc-label">
        <span>{$t("minecraft.gameArgs")}</span>
        <input bind:value={formGame} placeholder="--fullscreen" spellcheck="false" />
      </label>
      <div class="side-row">
        <button class="ghost" onclick={saveSettings}>{$t("minecraft.save")}</button>
      </div>
    </section>

    <section class="side-section">
      <h4><Icon name="download" size={16} />{$t("minecraft.install")}</h4>
      <div class="mc-install-grid">
        <Dropdown value={kind} options={kindOptions} onChange={changeKind} />
        <input
          bind:value={gameVersion}
          placeholder={$t("minecraft.gameVersionHint")}
          spellcheck="false"
          oninput={() => { selectedCatalog = ""; }}
        />
      </div>
      <div class="side-row">
        <button class="ghost" onclick={loadCatalog} disabled={catalogBusy || (kind !== "vanilla" && kind !== "neoforge" && !gameVersion.trim())}>
          {$t("minecraft.searchVersions")}
        </button>
      </div>
      {#if catalogBusy}
        <p class="side-hint">{$t("minecraft.loading")}</p>
      {:else if catalog.length}
        <input class="mc-filter" bind:value={filter} placeholder={$t("minecraft.filter")} spellcheck="false" />
        <div class="mc-catalog">
          {#each filteredCatalog as entry (entry.id)}
            <button class="mc-catalog-item" class:active={selectedCatalog === entry.id} onclick={() => selectCatalog(entry)}>
              <span>{entry.label}</span>
              {#if entry.game_version && kind !== "vanilla"}<em>{entry.game_version}</em>{/if}
            </button>
          {/each}
        </div>
      {:else}
        <p class="side-hint">{$t("minecraft.noCatalog")}</p>
      {/if}
      {#if kind !== "vanilla"}
        <label class="mc-label">
          <span>{$t("minecraft.loaderVersion")}</span>
          <input bind:value={loaderVersion} placeholder={$t("minecraft.loaderVersionHint")} spellcheck="false" oninput={() => { selectedCatalog = ""; }} />
        </label>
      {/if}
      <div class="side-row">
        <button class="ghost mc-install" onclick={install} disabled={!canInstall}>
          {installBusy ? $t("minecraft.installing") : $t("minecraft.install")}
        </button>
      </div>
      {#if progress}
        <div class="mc-progress">
          <div class="mc-progress-bar"><i style={`width:${percent ?? 100}%`}></i></div>
          <span>{progress.message}</span>
        </div>
      {/if}
    </section>
  {:else}
    <section class="side-section">
      <div class="mc-section-head">
        <h4><Icon name="scroll-text" size={16} />{$t("minecraft.logs")}</h4>
        <div class="side-row">
          <button class="ghost mc-mini" onclick={loadLogs}>{$t("minecraft.refresh")}</button>
          <button class="ghost mc-mini" onclick={openLogsFolder}>{$t("minecraft.openFolder")}</button>
        </div>
      </div>
      <p class="side-hint">{$t("minecraft.logsHint")}</p>
      {#if logsBusy}
        <p class="side-hint">{$t("minecraft.loading")}</p>
      {:else if logs.length}
        <div class="mc-logs">
          {#each logs as entry (entry.path)}
            <button class="mc-log" class:active={activeLog === entry.path} onclick={() => readLog(entry)}>
              <span class="mc-log-name">
                {#if entry.crash}<b class="mc-crash">{$t("minecraft.crash")}</b>{/if}
                {entry.name}
              </span>
              <span class="mc-log-meta">{prettySize(entry.size)} · {prettyDate(entry.modified)}</span>
            </button>
          {/each}
        </div>
      {:else}
        <p class="side-hint">{$t("minecraft.noLogs")}</p>
      {/if}
    </section>

    <section class="side-section">
      <h4><Icon name="file-terminal" size={16} />{$t("minecraft.logContent")}</h4>
      {#if activeLogText}
        <pre class="mc-log-text">{activeLogText}</pre>
      {:else}
        <p class="side-hint">{$t("minecraft.logEmpty")}</p>
      {/if}
    </section>
  {/if}
</div>

<style>
  .mc-panel {
    display: flex;
    flex-direction: column;
    gap: 18px;
    min-width: 0;
  }

  .mc-section-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
  }

  .mc-section-head h4 {
    margin: 0;
  }

  .mc-mini {
    padding: 5px 9px;
    font-size: 12px;
  }

  .mc-installed {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .mc-version {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 10px;
    background: rgba(0, 0, 0, 0.22);
  }

  .mc-version.active {
    background: rgba(255, 255, 255, 0.07);
  }

  .mc-version-main {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 2px;
  }

  .mc-version-main strong {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mc-version-main span {
    font-size: 11px;
    color: var(--muted);
  }

  .mc-version-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 0 0 auto;
  }

  .mc-pill {
    padding: 4px 8px;
    border-radius: 999px;
    background: rgba(80, 220, 140, 0.12);
    color: var(--ok);
    font-size: 11px;
    font-weight: 600;
  }

  .mc-field {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .mc-field input {
    flex: 1 1 auto;
    min-width: 0;
  }

  .mc-label {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-bottom: 8px;
  }

  .mc-label > span {
    font-size: 12px;
    color: var(--muted);
  }

  .mc-panel input {
    width: 100%;
    padding: 8px 10px;
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 9px;
    background: rgba(0, 0, 0, 0.35);
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }

  .mc-panel input:focus {
    outline: none;
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  }

  .mc-install-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-bottom: 8px;
  }

  .mc-install-grid :global(.dropdown),
  .mc-install-grid :global(.dropdown-toggle) {
    width: 100%;
  }

  .mc-catalog {
    display: flex;
    flex-direction: column;
    gap: 3px;
    max-height: 190px;
    overflow: auto;
    margin: 6px 0 10px;
    padding-right: 2px;
  }

  .mc-catalog-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 9px;
    border: none;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.03);
    color: var(--text);
    font: inherit;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }

  .mc-catalog-item:hover {
    background: rgba(255, 255, 255, 0.08);
  }

  .mc-catalog-item.active {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
  }

  .mc-catalog-item em {
    font-style: normal;
    font-size: 11px;
    color: var(--muted);
  }

  .mc-filter {
    margin-bottom: 2px;
  }

  .mc-progress {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 10px;
    font-size: 11px;
    color: var(--muted);
  }

  .mc-progress-bar {
    height: 5px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
    overflow: hidden;
  }

  .mc-progress-bar i {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
    transition: width 0.2s ease;
  }

  .mc-logs {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 220px;
    overflow: auto;
  }

  .mc-log {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 7px 9px;
    border: none;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.03);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .mc-log:hover {
    background: rgba(255, 255, 255, 0.08);
  }

  .mc-log.active {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
  }

  .mc-log-name {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
  }

  .mc-log-meta {
    font-size: 10px;
    color: var(--muted);
  }

  .mc-crash {
    padding: 2px 5px;
    border-radius: 5px;
    background: rgba(255, 90, 90, 0.16);
    color: var(--danger);
    font-size: 9px;
    text-transform: uppercase;
  }

  .mc-log-text {
    max-height: 280px;
    overflow: auto;
    margin: 0;
    padding: 10px;
    border-radius: 10px;
    background: rgba(0, 0, 0, 0.38);
    color: var(--muted);
    font-family: ui-monospace, "Cascadia Code", monospace;
    font-size: 11px;
    line-height: 1.45;
    white-space: pre-wrap;
    word-break: break-word;
    user-select: text;
  }

  .danger {
    color: var(--danger);
  }
</style>
