<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import Dropdown from "./Dropdown.svelte";
  import Icon from "./Icon.svelte";
  import Spinner from "./Spinner.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import SkinPreview from "./SkinPreview.svelte";
  import { glowOf, mediaUrl, warmMedia } from "../lib/tauri";
  import { t } from "../lib/i18n";

  export let mode = "general";
  export let mediaBase = "";
  export let status = null;
  export let onUpdated = () => {};
  export let onToast = () => {};

  let kind = "vanilla";
  let gameVersion = "";
  let loaderVersion = "";
  let mcVersions = [];
  let loaderOptions = [];
  let versionsBusy = true;
  let versionsError = "";
  let loaderBusy = false;
  let loaderError = "";
  let versionFilter = "all";
  let showAllVersions = false;
  let versionsLoaded = false;
  let installBusy = false;
  let progress = null;
  let removeTarget = null;
  let loaderRequest = 0;
  let versionsRequest = 0;

  let logs = [];
  let logsBusy = false;
  let logsRequest = 0;
  let logsLoadedRoot = "";
  let activeLog = null;
  let activeLogText = "";
  let logBusy = false;
  let logRequest = 0;
  let logRoot = "";

  let formRoot = "";
  let formUsername = "";
  let formJava = "";
  let formJvm = "";
  let formGame = "";
  let formReady = false;

  let skinBusy = false;
  let skinToDelete = null;
  let hoverSkin = null;

  let contentKind = "resourcepacks";
  let contentItems = [];
  let contentBusy = true;
  let contentError = "";
  let contentKey = "";
  let contentLoadedKey = "";
  let contentRequest = 0;
  let coverToken = 0;
  let coverUrls = {};
  const contentSkeleton = Array.from({ length: 8 });

  $: current = status?.selected ?? status?.settings?.version ?? null;
  $: installed = status?.versions ?? [];
  $: orderedVersions = [...installed].sort(
    (a, b) => Number(b.id === current) - Number(a.id === current),
  );
  $: visibleVersions = showAllVersions ? orderedVersions : orderedVersions.slice(0, 1);
  $: canInstall = !installBusy
    && !versionsBusy
    && !versionsError
    && !loaderBusy
    && Boolean(gameVersion)
    && (kind === "vanilla" || Boolean(loaderVersion));
  $: kindOptions = [
    { value: "vanilla", label: $t("minecraft.vanilla") },
    { value: "fabric", label: $t("minecraft.fabric") },
    { value: "quilt", label: $t("minecraft.quilt") },
    { value: "forge", label: $t("minecraft.forge") },
    { value: "neoforge", label: $t("minecraft.neoforge") },
  ];
  $: filteredMcVersions = filterVersions(mcVersions, versionFilter);
  $: mcVersionOptions = filteredMcVersions.map((entry) => ({
    value: entry.id,
    label: entry.label || entry.id,
  }));
  $: loaderSelectOptions = loaderOptions.map((entry) => ({
    value: entry.id,
    label: entry.label || entry.id,
  }));
  $: versionFilterOptions = [
    { value: "snapshot", label: $t("minecraft.filterSnapshots") },
    { value: "release", label: $t("minecraft.filterRelease") },
    { value: "all", label: $t("minecraft.filterAll") },
  ];
  $: percent = progress?.total
    ? Math.min(100, Math.round((progress.current / progress.total) * 100))
    : null;
  $: skins = status?.skins ?? [];
  $: contentPending = mode === "content" && Boolean(status?.root) && contentKey !== contentLoadedKey;
  $: contentLoading = Boolean(status?.root) && (contentBusy || contentPending);
  $: logsPending = mode === "logs" && Boolean(status?.root) && logsLoadedRoot !== status.root;
  $: logsLoading = Boolean(status?.root) && (logsBusy || logsPending);
  $: contentKindOptions = [
    { value: "resourcepacks", label: $t("minecraft.contentResourcepacks") },
    { value: "mods", label: $t("minecraft.contentMods") },
    { value: "shaderpacks", label: $t("minecraft.contentShaderpacks") },
    { value: "saves", label: $t("minecraft.contentSaves") },
  ];
  $: contentIcon = {
    resourcepacks: "image",
    mods: "package",
    shaderpacks: "sparkles",
    saves: "folder",
  }[contentKind] ?? "package";

  $: if (status?.settings && !formReady) {
    fillForm(status);
    formReady = true;
  }

  $: if (mode === "logs" && status?.root && logRoot !== status.root) {
    logRoot = status.root;
    loadLogs();
  }

  $: if (mode === "versions" && !versionsLoaded) {
    versionsLoaded = true;
    loadMinecraftVersions();
  }

  $: if (mode === "content" && status?.root) {
    const key = `${status.root}|${contentKind}`;
    if (contentKey !== key) {
      contentKey = key;
      loadContent();
    }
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

  function kindLabel(value) {
    return kindOptions.find((option) => option.value === value)?.label ?? value;
  }

  function versionKind(entry) {
    const match = /\(([^)]+)\)\s*$/.exec(entry.label ?? "");
    return match ? match[1].toLowerCase() : "";
  }

  function filterVersions(entries, filter) {
    if (filter === "all") return entries;
    return entries.filter((entry) => versionKind(entry) === filter);
  }

  function preferredGameVersion(entries) {
    const active = installed.find((version) => version.id === current);
    const preferred = active?.parent ?? active?.id ?? "";
    if (entries.some((entry) => entry.id === preferred)) return preferred;
    return (entries.find((entry) => versionKind(entry) === "release") ?? entries[0])?.id ?? "";
  }

  function changeVersionFilter(value) {
    versionFilter = value;
    const entries = filterVersions(mcVersions, value);
    if (!entries.some((entry) => entry.id === gameVersion)) {
      gameVersion = preferredGameVersion(entries);
    }
  }

  async function loadMinecraftVersions() {
    const request = ++versionsRequest;
    versionsBusy = true;
    versionsError = "";
    const cached = await invoke("minecraft_catalog_cached", { kind: "vanilla", gameVersion: null })
      .catch(() => null);
    if (request !== versionsRequest) return;
    if (cached?.length) {
      mcVersions = cached;
      versionsBusy = false;
      const visible = filterVersions(cached, versionFilter);
      if (!visible.some((entry) => entry.id === gameVersion)) {
        gameVersion = preferredGameVersion(visible);
      }
    }
    try {
      const entries = await invoke("minecraft_catalog", { kind: "vanilla", gameVersion: null });
      if (request !== versionsRequest) return;
      mcVersions = entries ?? [];
      const visible = filterVersions(mcVersions, versionFilter);
      if (!visible.some((entry) => entry.id === gameVersion)) {
        gameVersion = preferredGameVersion(visible);
      }
      if (kind !== "vanilla" && gameVersion) await loadLoaderVersions();
    } catch (e) {
      if (request !== versionsRequest) return;
      if (!mcVersions.length) {
        versionsError = String(e);
        onToast(versionsError);
      }
    } finally {
      if (request === versionsRequest) versionsBusy = false;
    }
  }

  async function loadLoaderVersions() {
    if (kind === "vanilla" || !gameVersion) {
      loaderOptions = [];
      loaderVersion = "";
      loaderError = "";
      loaderBusy = false;
      return;
    }
    const request = ++loaderRequest;
    loaderBusy = true;
    loaderError = "";
    loaderOptions = [];
    loaderVersion = "";
    const cached = await invoke("minecraft_catalog_cached", { kind, gameVersion })
      .catch(() => null);
    if (request !== loaderRequest) return;
    if (cached?.length) {
      loaderOptions = cached;
      loaderVersion = cached[0]?.id ?? "";
      loaderBusy = false;
    }
    try {
      const entries = await invoke("minecraft_catalog", { kind, gameVersion });
      if (request !== loaderRequest) return;
      loaderOptions = entries ?? [];
      loaderVersion = loaderOptions[0]?.id ?? "";
      if (!loaderOptions.length) {
        loaderError = $t("minecraft.noLoaderVersions", {
          values: { client: kindLabel(kind), version: gameVersion },
        });
      }
    } catch (e) {
      if (request !== loaderRequest) return;
      if (!loaderOptions.length) {
        loaderError = String(e);
        onToast(String(e));
      }
    } finally {
      if (request === loaderRequest) loaderBusy = false;
    }
  }

  function changeKind(value) {
    kind = value;
    loaderRequest += 1;
    loaderBusy = false;
    loaderOptions = [];
    loaderVersion = "";
    loaderError = "";
    progress = null;
    if (kind !== "vanilla" && gameVersion) loadLoaderVersions();
  }

  function changeGameVersion(value) {
    gameVersion = value;
    loaderRequest += 1;
    loaderBusy = false;
    loaderOptions = [];
    loaderVersion = "";
    loaderError = "";
    if (kind !== "vanilla" && value) loadLoaderVersions();
  }

  async function useVersion(id) {
    try {
      const next = await invoke("minecraft_set_version", { version: id });
      applyStatus(next);
    } catch (e) {
      onToast(String(e));
    }
  }

  function removeVersion(version) {
    removeTarget = version;
  }

  async function confirmRemoveVersion() {
    const version = removeTarget;
    removeTarget = null;
    if (!version) return;
    try {
      const next = await invoke("minecraft_remove_version", { version: version.id });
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
        version: current ?? null,
        username: formUsername.trim() || status?.settings?.username || "Player",
        jvm_args: formJvm,
        game_args: formGame,
        java: formJava.trim(),
        skin: status?.settings?.skin ?? null,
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

  async function install() {
    if (!canInstall) return;
    installBusy = true;
    progress = { stage: "start", current: 0, total: 1, message: $t("minecraft.installing") };
    const name = kind === "vanilla"
      ? gameVersion
      : `${kindLabel(kind)} ${gameVersion} ${loaderVersion}`;
    try {
      const request = {
        kind,
        game_version: gameVersion.trim(),
        loader_version: kind === "vanilla" ? "" : loaderVersion,
      };
      const next = await invoke("minecraft_install", { request });
      applyStatus(next);
      progress = {
        stage: "done",
        current: 1,
        total: 1,
        message: $t("minecraft.installDone", { values: { name } }),
      };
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
    const request = ++logsRequest;
    const targetRoot = status?.root ?? logRoot;
    logsBusy = true;
    try {
      const next = (await invoke("minecraft_logs")) ?? [];
      if (request !== logsRequest) return;
      logs = next;
    } catch (e) {
      if (request === logsRequest) onToast(String(e));
    } finally {
      if (request === logsRequest) {
        logsLoadedRoot = targetRoot;
        logsBusy = false;
      }
    }
  }

  async function readLog(entry) {
    const request = ++logRequest;
    activeLog = entry.path;
    activeLogText = "";
    logBusy = true;
    try {
      const text = await invoke("minecraft_read_log", { path: entry.path });
      if (request !== logRequest) return;
      activeLogText = text ?? "";
    } catch (e) {
      if (request === logRequest) onToast(String(e));
    } finally {
      if (request === logRequest) logBusy = false;
    }
  }

  function prettySize(bytes) {
    if (!bytes) return "0 B";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1048576) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1048576).toFixed(1)} MB`;
  }

  function skinGlow(skin) {
    const accent = skin?.accent;
    return /^#[0-9a-f]{6}$/i.test(accent ?? "") ? glowOf(accent) : "var(--accent)";
  }

  function prettyDate(seconds) {
    if (!seconds) return "";
    return new Date(seconds * 1000).toLocaleString();
  }

  async function pickSkin() {
    const source = await open({
      multiple: false,
      title: $t("minecraft.importSkin"),
      filters: [{ name: "PNG", extensions: ["png"] }],
    });
    if (typeof source !== "string") return;
    skinBusy = true;
    try {
      const next = await invoke("minecraft_import_skin", { source });
      applyStatus(next);
      onToast($t("minecraft.skinImported"));
    } catch (e) {
      onToast(String(e));
    } finally {
      skinBusy = false;
    }
  }

  async function setSkin(file) {
    skinBusy = true;
    try {
      const next = await invoke("minecraft_set_skin", { file });
      applyStatus(next);
    } catch (e) {
      onToast(String(e));
    } finally {
      skinBusy = false;
    }
  }

  async function exportSkin(skin) {
    const destination = await save({
      title: $t("minecraft.exportSkin"),
      defaultPath: `${skin.name}.png`,
      filters: [{ name: "PNG", extensions: ["png"] }],
    });
    if (typeof destination !== "string") return;
    try {
      await invoke("minecraft_export_skin", { file: skin.file, destination });
      onToast($t("minecraft.skinExported"));
    } catch (e) {
      onToast(String(e));
    }
  }

  async function confirmDeleteSkin() {
    const skin = skinToDelete;
    skinToDelete = null;
    if (!skin) return;
    skinBusy = true;
    try {
      const next = await invoke("minecraft_remove_skin", { file: skin.file });
      applyStatus(next);
      onToast($t("minecraft.skinRemoved"));
    } catch (e) {
      onToast(String(e));
    } finally {
      skinBusy = false;
    }
  }

  async function loadContent(refresh = false) {
    const request = ++contentRequest;
    const kind = contentKind;
    const key = `${status?.root ?? ""}|${kind}`;
    contentBusy = true;
    contentError = "";
    coverToken += 1;
    coverUrls = {};
    try {
      const items = (await invoke("minecraft_content", { kind, refresh })) ?? [];
      if (request !== contentRequest) return;
      contentItems = items;
      contentLoadedKey = key;
      warmCovers(items, coverToken);
    } catch (e) {
      if (request !== contentRequest) return;
      contentItems = [];
      contentError = String(e);
      contentLoadedKey = key;
    } finally {
      if (request === contentRequest) contentBusy = false;
    }
  }

  async function warmCovers(items, token) {
    for (const item of items) {
      if (token !== coverToken) return;
      if (!item.cover || coverUrls[item.cover]) continue;
      const ok = await warmMedia(item.cover, 256);
      if (token !== coverToken) return;
      if (ok) {
        coverUrls = { ...coverUrls, [item.cover]: mediaUrl(mediaBase, item.cover, 256) };
      }
    }
  }

  async function openContentFolder() {
    if (!status?.root) return;
    const separator = status.root.includes("\\") ? "\\" : "/";
    const base = status.root.replace(/[\\/]+$/, "");
    try {
      await invoke("open_path", { path: `${base}${separator}${contentKind}` });
    } catch (e) {
      onToast(String(e));
    }
  }

  async function openContentItemFolder(item) {
    const parent = item.path.replace(/[\\/][^\\/]*$/, "");
    try {
      await invoke("open_path", { path: parent });
    } catch (e) {
      onToast(String(e));
    }
  }
</script>

<div class="mc-panel">
  {#if mode === "general"}
    <section class="side-section">
      <h4><Icon name="hard-drive" size={16} />{$t("minecraft.root")}</h4>
      <p style="display: none;" class="side-path" class:empty={!status?.root}>{status?.root ?? "—"}</p>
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
  {:else if mode === "versions"}
    <section class="side-section">
      <div class="mc-section-head">
        <h4><Icon name="package" size={16} />{$t("minecraft.installed")}</h4>
        <button class="ghost mc-mini" onclick={refresh}>{$t("minecraft.refresh")}</button>
      </div>
      <div class="mc-installed">
        {#each visibleVersions as version (version.id)}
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
                class="ghost mc-mini mc-icon mc-remove"
                aria-label={$t("minecraft.remove")}
                title={$t("minecraft.remove")}
                onclick={() => removeVersion(version)}
              >
                <Icon name="trash" size={13} />
              </button>
            </div>
          </div>
        {:else}
          <p class="side-hint">{$t("minecraft.noVersions")}</p>
        {/each}
      </div>
      {#if installed.length > 1}
        <button class="mc-toggle-list" onclick={() => (showAllVersions = !showAllVersions)}>
          {showAllVersions
            ? $t("minecraft.hideVersions")
            : $t("minecraft.showAllVersions", { values: { count: installed.length } })}
        </button>
      {/if}
    </section>

    <section class="side-section">
      <h4><Icon name="download" size={16} />{$t("minecraft.install")}</h4>
      <label class="mc-label">
        <span>{$t("minecraft.client")}</span>
        <Dropdown value={kind} options={kindOptions} onChange={changeKind} busy={versionsBusy} />
      </label>
      {#if versionsBusy}
        <label class="mc-label">
          <span>{$t("minecraft.gameVersion")}</span>
          <div class="dropdown-toggle mc-loading-control" aria-hidden="true">
            <span>{$t("minecraft.loading")}</span>
            <Spinner size={12} />
          </div>
        </label>
        {#if kind !== "vanilla"}
          <label class="mc-label">
            <span>{$t("minecraft.loaderVersion")}</span>
            <div class="dropdown-toggle mc-loading-control" aria-hidden="true">
              <span>{$t("minecraft.loading")}</span>
              <Spinner size={12} />
            </div>
          </label>
        {/if}
      {:else if versionsError}
        <p class="side-hint">{versionsError}</p>
        <div class="side-row">
          <button class="ghost mc-mini" onclick={loadMinecraftVersions}>{$t("minecraft.refresh")}</button>
        </div>
      {:else}
        <label class="mc-label">
          <span>{$t("minecraft.gameVersion")}</span>
          {#if mcVersions.length}
            <Dropdown
              value={gameVersion}
              options={mcVersionOptions}
              onChange={changeGameVersion}
              searchable
              searchPlaceholder={$t("minecraft.searchVersions")}
              filters={versionFilterOptions}
              activeFilter={versionFilter}
              onFilterChange={changeVersionFilter}
              emptyLabel={$t("minecraft.noVersionsFiltered")}
            />
          {:else}
            <div class="dropdown-toggle mc-loading-control mc-control-message">
              {$t("minecraft.noVersionsFiltered")}
            </div>
          {/if}
        </label>
        {#if kind !== "vanilla"}
          <label class="mc-label">
            <span>{$t("minecraft.loaderVersion")}</span>
            {#if loaderBusy}
              <div class="dropdown-toggle mc-loading-control" aria-hidden="true">
                <span>{$t("minecraft.loading")}</span>
                <Spinner size={12} />
              </div>
            {:else if loaderSelectOptions.length}
              <Dropdown
                value={loaderVersion}
                options={loaderSelectOptions}
                onChange={(value) => (loaderVersion = value)}
                searchable
                searchPlaceholder={$t("minecraft.searchVersions")}
              />
            {:else}
              <div class="dropdown-toggle mc-loading-control mc-control-message">
                {loaderError || $t("minecraft.noCatalog")}
              </div>
            {/if}
          </label>
        {/if}
      {/if}
      <div class="side-row">
        <button
          class="ghost mc-install btn-loading"
          onclick={install}
          disabled={!canInstall}
          aria-busy={installBusy}
        >
          {#if installBusy}<Spinner size={14} />{/if}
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
  {:else if mode === "logs"}
    <section class="side-section">
      <div class="mc-section-head">
        <h4><Icon name="scroll-text" size={16} />{$t("minecraft.logs")}</h4>
        <div class="side-row">
          <button class="ghost mc-mini" onclick={loadLogs}>{$t("minecraft.refresh")}</button>
          <button class="ghost mc-mini" onclick={openLogsFolder}>{$t("minecraft.openFolder")}</button>
        </div>
      </div>
      <p class="side-hint">{$t("minecraft.logsHint")}</p>
      {#if logsLoading}
        <div class="mc-logs mc-logs-state" aria-busy="true">
          <Spinner size={13} />
          <span>{$t("minecraft.loading")}</span>
        </div>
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
        <div class="mc-logs mc-logs-state">
          <span>{$t("minecraft.noLogs")}</span>
        </div>
      {/if}
    </section>

    <section class="side-section">
      <h4><Icon name="file-terminal" size={16} />{$t("minecraft.logContent")}</h4>
      <div class="mc-log-view">
        {#if logBusy}
          <div class="mc-log-state" aria-busy="true">
            <Spinner size={13} />
            <span>{$t("minecraft.loading")}</span>
          </div>
        {:else if activeLogText}
          <pre class="mc-log-text">{activeLogText}</pre>
        {:else}
          <div class="mc-log-state">
            <span>{$t("minecraft.logEmpty")}</span>
          </div>
        {/if}
      </div>
    </section>
  {:else if mode === "skins"}
    <section class="side-section">
      <div class="mc-section-head">
        <h4><Icon name="user" size={16} />{$t("minecraft.skins")}</h4>
        <button class="ghost mc-mini btn-loading" onclick={pickSkin} disabled={skinBusy}>
          {#if skinBusy}<Spinner size={12} />{/if}
          {$t("minecraft.importSkin")}
        </button>
      </div>
      <p class="side-hint">{$t("minecraft.skinsHint")}</p>
      {#if skins.length}
        <div class="mc-skin-grid">
          {#each skins as skin (skin.file)}
            <div
              class="mc-skin-card"
              class:active={skin.active}
              style={`--glow:${skinGlow(skin)};`}
            >
              <button
                type="button"
                class="mc-skin-main"
                disabled={skinBusy}
                aria-pressed={skin.active}
                title={skin.active ? $t("minecraft.disableSkin") : $t("minecraft.useSkin")}
                onpointerenter={() => (hoverSkin = skin.file)}
                onpointerleave={() => {
                  if (hoverSkin === skin.file) hoverSkin = null;
                }}
                onfocus={() => (hoverSkin = skin.file)}
                onblur={() => {
                  if (hoverSkin === skin.file) hoverSkin = null;
                }}
                onclick={() => setSkin(skin.active ? null : skin.file)}
              >
                <div class="mc-skin-preview">
                  <SkinPreview
                    src={mediaUrl(mediaBase, skin.path)}
                    label={`${$t("minecraft.skinPreview")}: ${skin.name}`}
                    spin={skin.active || hoverSkin === skin.file}
                  />
                </div>
                <div class="mc-skin-name">
                  <strong>{skin.name}</strong>
                  <span>{skin.active ? $t("minecraft.inUse") : prettySize(skin.size)}</span>
                </div>
              </button>
              <div class="mc-skin-tools">
                <button
                  type="button"
                  class="ghost mc-mini mc-icon"
                  title={$t("minecraft.exportSkin")}
                  aria-label={$t("minecraft.exportSkin")}
                  onclick={() => exportSkin(skin)}
                >
                  <Icon name="download" size={13} />
                </button>
                <button
                  type="button"
                  class="ghost mc-mini mc-icon mc-remove"
                  title={$t("minecraft.remove")}
                  aria-label={$t("minecraft.remove")}
                  onclick={() => (skinToDelete = skin)}
                >
                  <Icon name="trash" size={13} />
                </button>
              </div>
            </div>
          {/each}
        </div>
      {:else}
        <p class="side-hint">{$t("minecraft.noSkins")}</p>
      {/if}
    </section>
  {:else if mode === "content"}
    <section class="side-section">
      <div class="mc-section-head">
        <h4><Icon name="layers" size={16} />{$t("minecraft.content")}</h4>
        <div class="side-row">
          <button class="ghost mc-mini" onclick={() => loadContent(true)} disabled={contentBusy}>
            {$t("minecraft.refresh")}
          </button>
          <button class="ghost mc-mini" onclick={openContentFolder}>{$t("minecraft.openFolder")}</button>
        </div>
      </div>
      <label class="mc-label">
        <span>{$t("minecraft.contentFolder")}</span>
        <Dropdown
          value={contentKind}
          options={contentKindOptions}
          onChange={(value) => (contentKind = value)}
        />
      </label>
      <p class="side-hint">{$t("minecraft.contentHint")}</p>
      {#if contentLoading}
        <div class="mc-content-grid mc-content-skeleton" aria-busy="true" aria-label={$t("minecraft.loading")}>
          {#each contentSkeleton as _, index (index)}
            <div class="mc-content-card mc-content-placeholder" aria-hidden="true"></div>
          {/each}
        </div>
      {:else if contentError}
        <p class="side-hint">{contentError}</p>
      {:else if contentItems.length}
        <div class="mc-content-grid">
          {#each contentItems as item (item.id)}
            <button
              type="button"
              class="mc-content-card"
              title={`${item.name} · ${prettySize(item.size)}`}
              onclick={() => openContentItemFolder(item)}
            >
              <span class="mc-content-cover">
                {#if item.cover && coverUrls[item.cover]}
                  <img src={coverUrls[item.cover]} alt="" loading="lazy" draggable="false" />
                {:else}
                  <Icon name={contentIcon} size={34} />
                {/if}
              </span>
              <span class="mc-content-info">
                <strong>{item.name}</strong>
                <span>{prettySize(item.size)}</span>
              </span>
            </button>
          {/each}
        </div>
      {:else}
        <p class="side-hint">{$t("minecraft.contentEmpty")}</p>
      {/if}
    </section>
  {/if}
</div>

<ConfirmDialog
  open={Boolean(removeTarget)}
  title={$t("minecraft.removeTitle")}
  message={$t("minecraft.removeBody", { values: { name: removeTarget?.id ?? "" } })}
  confirmLabel={$t("common.delete")}
  onConfirm={confirmRemoveVersion}
  onCancel={() => (removeTarget = null)}
/>

<ConfirmDialog
  open={Boolean(skinToDelete)}
  title={$t("minecraft.removeSkinTitle")}
  message={$t("minecraft.removeSkinBody", { values: { name: skinToDelete?.name ?? "" } })}
  confirmLabel={$t("common.delete")}
  onConfirm={confirmDeleteSkin}
  onCancel={() => (skinToDelete = null)}
/>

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

  .mc-icon {
    width: 28px;
    height: 28px;
    min-width: 28px;
    flex: 0 0 auto;
    padding: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .mc-remove:hover,
  .mc-remove:focus-visible {
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 18%, transparent);
  }

  .mc-toggle-list {
    align-self: flex-start;
    margin-top: 6px;
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }

  .mc-toggle-list:hover {
    text-decoration: underline;
  }

  .mc-installed {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .mc-version {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 10px;
    background: rgba(0, 0, 0, 0.22);
    margin-top: 5px;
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
    border: none;
    border-radius: 9px;
    background: rgba(255, 255, 255, 0.1);
    color: var(--text);
    font: inherit;
    font-size: 13px;
  }

  .mc-panel input:focus {
    outline: none;
    border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  }

  .mc-loading-control {
    width: 100%;
    cursor: default;
    pointer-events: none;
    color: var(--muted);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .mc-control-message {
    display: block;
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
    height: 200px;
    overflow: auto;
  }

  .mc-logs-state {
    flex-direction: row;
    align-items: center;
    justify-content: center;
    gap: 7px;
    color: var(--muted);
    font-size: 12px;
  }

  .mc-log-view {
    height: 240px;
    border-radius: 10px;
    background: rgba(0, 0, 0, 0.38);
    overflow: hidden;
  }

  .mc-log-state {
    display: flex;
    height: 100%;
    align-items: center;
    justify-content: center;
    gap: 7px;
    color: var(--muted);
    font-size: 12px;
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
    height: 100%;
    overflow: auto;
    margin: 0;
    padding: 10px;
    background: transparent;
    color: var(--muted);
    font-family: ui-monospace, "Cascadia Code", monospace;
    font-size: 11px;
    line-height: 1.45;
    white-space: pre-wrap;
    word-break: break-word;
    -webkit-user-select: none;
    user-select: none;
  }

  .mc-skin-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(152px, 1fr));
    gap: 12px;
    margin-top: 12px;
  }

  .mc-skin-card {
    position: relative;
    width: 100%;
    aspect-ratio: 168 / 246;
    border-radius: var(--radius);
    background: var(--surface-high);
    overflow: hidden;
    transition: transform 0.12s ease, filter 0.2s ease, opacity 0.2s ease, box-shadow 0.12s ease;
  }

  .mc-skin-card:not(.active) {
    filter: grayscale(1);
    opacity: 0.78;
  }

  .mc-skin-card:not(.active):hover,
  .mc-skin-card:not(.active):focus-within {
    filter: none;
    opacity: 1;
  }

  .mc-skin-card:hover,
  .mc-skin-card:focus-within {
    transform: scale(1.02);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--glow) 65%, transparent);
  }

  .mc-skin-card.active {
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--glow) 55%, transparent);
  }

  .mc-skin-main {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: block;
    width: 100%;
    height: 100%;
    padding: 0;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  .mc-skin-main:focus-visible {
    outline: none;
  }

  .mc-skin-main:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .mc-skin-preview {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--surface-high);
  }

  .mc-skin-preview :global(.skin-preview) {
    width: 100%;
    max-width: none;
    height: 100%;
    aspect-ratio: auto;
  }

  .mc-skin-preview :global(.skin-preview::before) {
    display: none;
  }

  .mc-skin-name {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 2;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    padding: 22px 9px 8px;
    background: linear-gradient(to top, rgba(0, 0, 0, 0.86), transparent);
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.15s ease;
  }

  .mc-skin-card:hover .mc-skin-name,
  .mc-skin-card:focus-within .mc-skin-name,
  .mc-skin-card.active .mc-skin-name {
    opacity: 1;
  }

  .mc-skin-name strong {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    font-weight: 600;
  }

  .mc-skin-name span {
    font-size: 10px;
    color: rgba(255, 255, 255, 0.78);
  }

  .mc-skin-card.active .mc-skin-name span {
    color: var(--ok);
    font-weight: 600;
  }

  .mc-skin-tools {
    position: absolute;
    top: 8px;
    right: 8px;
    z-index: 3;
    display: flex;
    gap: 4px;
    opacity: 0;
    transition: opacity 0.15s ease;
  }

  .mc-skin-card:hover .mc-skin-tools,
  .mc-skin-card:focus-within .mc-skin-tools {
    opacity: 1;
  }

  .mc-skin-tools button {
    background: rgba(0, 0, 0, 0.55);
    color: #fff;
  }

  .mc-skin-tools button:hover:not(:disabled) {
    background: rgba(0, 0, 0, 0.75);
  }

  .mc-content-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(124px, 1fr));
    gap: 10px;
  }

  .mc-content-card {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    padding: 0;
    border: none;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.06);
    color: inherit;
    font: inherit;
    text-align: left;
    overflow: hidden;
    cursor: pointer;
  }

  .mc-content-skeleton {
    align-content: start;
  }

  .mc-content-placeholder {
    background: rgba(255, 255, 255, 0.05);
    pointer-events: none;
  }

  .mc-content-card:hover,
  .mc-content-card:focus-visible {
    outline: none;
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 70%, transparent);
  }

  .mc-content-cover {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--muted);
  }

  .mc-content-cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .mc-content-info {
    position: absolute;
    inset: auto 0 0 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 22px 10px 9px;
    background: linear-gradient(transparent, rgba(0, 0, 0, 0.85));
    opacity: 0;
    transform: translateY(4px);
    transition: opacity 0.12s ease, transform 0.12s ease;
    pointer-events: none;
  }

  .mc-content-card:hover .mc-content-info,
  .mc-content-card:focus-visible .mc-content-info {
    opacity: 1;
    transform: none;
  }

  .mc-content-info strong {
    font-size: 12px;
    color: #fff;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .mc-content-info span {
    font-size: 10px;
    color: rgba(255, 255, 255, 0.78);
  }
</style>
