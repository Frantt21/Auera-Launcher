<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { mediaUrl, warmMedia } from "../lib/tauri";
  import Dropdown from "./Dropdown.svelte";
  import Icon from "./Icon.svelte";
  import MinecraftPanel from "./MinecraftPanel.svelte";
  import OverlayAchievementsPanel from "./OverlayAchievementsPanel.svelte";
  import OverlayScreenshotsPanel from "./OverlayScreenshotsPanel.svelte";
  import OverlaySettingsPanel from "./OverlaySettingsPanel.svelte";
  import ScreenshotGallery from "./ScreenshotGallery.svelte";
  import Spinner from "./Spinner.svelte";
  import { t } from "../lib/i18n";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";

  export let game;
  export let mediaBase = "";
  export let protons = [];
  export let linux = false;
  export let opened = false;
  export let startTab = null;
  export let minecraft = null;
  export let onMinecraftChanged = () => {};
  export let onToast = () => {};
  export let onChanged = () => {};
  export let onAdjustBackground = () => {};
  export let overlayMode = false;
  export let overlayCfg = null;
  export let overlaySaveState = "idle";
  export let onOverlayPatch = () => {};
  export let onOverlayCapture = () => {};
  export let onClose = null;

  const ART_SHAPES = {
    hero: { ratio: "16 / 9", min: 160 },
    cover: { ratio: "3 / 4", min: 132 },
    logo: { ratio: "3 / 1", min: 160 },
    icon: { ratio: "1 / 1", min: 96 },
    background: { ratio: "16 / 9", min: 160 },
  };

  let tab = "compat";
  let lastOpen = false;
  let titleDraft = "";
  let titleSaving = false;

  let artOpen = false;
  let artQuery = "";
  let artGames = [];
  let artAssets = [];
  let artPicked = null;
  let artBusy = false;
  let artTab = "hero";
  let artApplied = null;
  let artApplying = null;
  let artPreview = {};
  let previewKey = "";
  let backgroundFetched = false;
  let artTimer = null;

  $: artSlots = [
    { key: "hero", label: $t("detail.art.banner"), hint: $t("detail.art.bannerHint") },
    { key: "cover", label: $t("detail.art.panel"), hint: $t("detail.art.panelHint") },
    { key: "logo", label: $t("detail.art.logo"), hint: $t("detail.art.logoHint") },
    { key: "icon", label: $t("detail.art.icon"), hint: $t("detail.art.iconHint") },
    { key: "background", label: $t("detail.art.background"), hint: $t("detail.art.backgroundHint") },
  ];
  $: slotByKey = Object.fromEntries(artSlots.map((slot) => [slot.key, slot]));
  $: artShape = ART_SHAPES[artTab] ?? ART_SHAPES.hero;
  $: artList = artAssets.filter((asset) => asset.slot === artTab);
  $: artLabel = (artSlots.find((slot) => slot.key === artTab)?.label ?? "").toLowerCase();
  $: protonNames = [...new Set([...(game.proton ? [game.proton] : []), ...protons.map((proton) => proton.name)])];
  $: protonOptions = [
    { value: "", label: $t("common.automatic") },
    ...protonNames.map((name) => ({ value: name, label: name })),
  ];
  $: platformOptions = [
    { value: "", label: $t("common.automatic") },
    { value: "windows", label: "Windows" },
    { value: "linux", label: "Linux" },
  ];
  $: size = game.size_bytes ? `${(game.size_bytes / 1073741824).toFixed(1)} GB` : "—";
  $: isMinecraft = game.source === "minecraft";
  $: isEmulation = game.source === "emulation";
  $: hasAchievements = !isMinecraft && !isEmulation;

  $: if (opened !== lastOpen) {
    lastOpen = opened;
    if (opened) {
      if (overlayMode) {
        const overlayTabs = ["overlay", "screenshots", ...(hasAchievements ? ["achievements"] : [])];
        tab = overlayTabs.includes(startTab) ? startTab : "overlay";
      } else {
        const mc = game.source === "minecraft";
        const emulation = game.source === "emulation";
        const available = mc
          ? ["general", "skins", "content", "versions", "logs", "art", "screenshots"]
          : emulation
            ? ["art", "screenshots"]
            : linux
              ? ["compat", "files", "art", "screenshots"]
              : ["files", "art", "screenshots"];
        const requested = available.includes(startTab) ? startTab : null;
        tab = mc
          ? requested ?? "general"
          : emulation
            ? requested ?? "art"
            : linux
              ? requested ?? "compat"
              : requested ?? "files";
      }
      titleDraft = game.title;
    }
  }

  $: if (overlayMode) {
    const overlayTabs = ["overlay", "screenshots", ...(hasAchievements ? ["achievements"] : [])];
    if (!overlayTabs.includes(tab)) tab = "overlay";
  }
  $: if (!overlayMode && !linux && tab === "compat") tab = "files";

  // Resultados de arte de Steam y SteamGridDB, por tandas.
  onMount(() => {
    const stops = [];
    (async () => {
      stops.push(await listen("art-games", (e) => {
        if (e.payload.id !== game.id) return;
        artGames = e.payload.results;
        artBusy = false;
        if (artGames.length) loadAssets(artGames[0][0]);
      }));
      stops.push(await listen("art-assets", (e) => {
        if (e.payload.id !== game.id) return;
        artAssets = [...artAssets.filter((asset) => asset.slot === "background"), ...e.payload.assets];
        artPicked = e.payload.sgdb_id;
        artBusy = false;
        if (!artAssets.some((asset) => asset.slot === artTab)) {
          const first = artSlots.find((slot) => artAssets.some((asset) => asset.slot === slot.key));
          if (first) artTab = first.key;
        }
      }));
      stops.push(await listen("art-backgrounds", (e) => {
        if (e.payload.id !== game.id) return;
        artAssets = [...artAssets.filter((asset) => asset.slot !== "background"), ...e.payload.assets];
        backgroundFetched = true;
        artBusy = false;
      }));
    })();
    return () => stops.forEach((stop) => stop());
  });

  onDestroy(() => clearTimeout(artTimer));

  function openArt(slot = artTab) {
    artTab = slot;
    artOpen = true;
    artQuery = game.title;
    artGames = [];
    artAssets = [];
    artPicked = null;
    backgroundFetched = false;
    if (slot === "background") loadBackgrounds();
    else searchArt();
  }

  function selectArtTab(slot) {
    artTab = slot;
    if (slot === "background" && !backgroundFetched) loadBackgrounds();
  }

  async function loadBackgrounds() {
    backgroundFetched = true;
    artBusy = true;
    await invoke("art_backgrounds", { id: game.id });
  }

  async function closeArt() {
    clearTimeout(artTimer);
    artTimer = null;
    artOpen = false;
    if (opened && tab === "art") await loadPreviews();
  }

  function scheduleArtSearch() {
    clearTimeout(artTimer);
    const query = artQuery.trim();
    if (!query) {
      artTimer = null;
      return;
    }
    artTimer = setTimeout(() => {
      artTimer = null;
      searchArt();
    }, 500);
  }

  function onArtInput(event) {
    artQuery = event.currentTarget.value;
    scheduleArtSearch();
  }

  function submitArtSearch() {
    clearTimeout(artTimer);
    artTimer = null;
    searchArt();
  }

  async function searchArt() {
    clearTimeout(artTimer);
    artTimer = null;
    artBusy = true;
    artAssets = [];
    artPicked = null;
    await invoke("art_games", { id: game.id, query: artQuery.trim() || game.title });
  }

  async function loadAssets(sgdbId) {
    artPicked = sgdbId;
    artAssets = [];
    artBusy = true;
    await invoke("art_assets", { id: game.id, sgdbId });
  }

  async function applyArt(asset) {
    if (artApplying) return;
    artApplying = asset.url;
    try {
      await invoke("art_apply", { id: game.id, slot: asset.slot, url: asset.url });
      artApplied = asset.url;
      onChanged();
    } finally {
      artApplying = null;
    }
  }

  // Imagen del disco para el tipo abierto; el backend la copia y la valida.
  async function pickArtFile(slot) {
    const label = artSlots.find((entry) => entry.key === slot)?.label ?? slot;
    const path = await open({
      multiple: false,
      title: $t("detail.pickArtTitle", { values: { name: label.toLowerCase() } }),
      filters: [{ name: $t("detail.imageFilter"), extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
    if (typeof path !== "string") return;
    await invoke("art_file", { id: game.id, slot, path });
    artApplied = null;
    await onChanged();
    if (opened && tab === "art") await loadPreviews();
  }

  // Miniaturas de lo que tiene puesto el juego, ya redimensionadas.
  async function loadPreviews(force = false) {
    const key = JSON.stringify({
      id: game.id,
      mediaBase,
      rev: game.art_rev ?? 0,
      paths: artSlots.map((slot) => [slot.key, game.art?.[slot.key] ?? null]),
    });
    if (!force && key === previewKey) return;
    previewKey = key;
    const widths = { hero: 480, cover: 320, logo: 420, icon: 96, background: 480 };
    const next = {};
    for (const slot of artSlots) {
      const path = game.art?.[slot.key];
      if (!path) continue;
      await warmMedia(path, widths[slot.key]);
      next[slot.key] = mediaUrl(mediaBase, path, widths[slot.key]);
    }
    artPreview = next;
  }

  async function setBannerBackground(enabled) {
    await invoke("set_banner_background", { id: game.id, enabled });
    await onChanged();
  }

  async function setProton(label) {
    await invoke("set_proton", { id: game.id, label });
    onChanged();
  }

  async function setPlatform(platform) {
    await invoke("set_platform", { id: game.id, platform: platform || null });
    onChanged();
  }

  async function detectPrefix() {
    await invoke("detect_prefix", { id: game.id });
    onChanged();
  }

  let prefixBusy = false;

  async function createPrefix() {
    if (prefixBusy || game.prefix) return;
    prefixBusy = true;
    try {
      await invoke("create_prefix", { id: game.id, protonLabel: game.proton ?? "" });
      onChanged();
    } catch (error) {
      onToast(String(error));
    } finally {
      prefixBusy = false;
    }
  }

  async function openFolder() {
    await invoke("open_path", { path: game.install_dir });
  }

  async function createShortcut() {
    await invoke("create_shortcut", { id: game.id });
  }

  async function recalcSize() {
    await invoke("compute_size", { id: game.id });
    onChanged();
  }

  async function pickPrefix() {
    const path = await open({ directory: true, multiple: false, title: $t("detail.pickPrefixTitle") });
    if (typeof path !== "string") return;
    await invoke("pick_prefix", { id: game.id, path });
    onChanged();
  }

  async function pickExecutable() {
    const path = await open({ multiple: false, title: $t("detail.pickExecutableTitle") });
    if (typeof path !== "string") return;
    await invoke("pick_executable", { id: game.id, path });
    onChanged();
  }

  async function detectExecutable() {
    await invoke("detect_executable", { id: game.id });
    onChanged();
  }

  async function clearField(field) {
    await invoke("clear_game_field", { id: game.id, field });
    onChanged();
  }

  async function renameGame() {
    const title = titleDraft.trim();
    if (!title || title === game.title || titleSaving) return;
    titleSaving = true;
    try {
      titleDraft = await invoke("rename_game", { id: game.id, title });
      await onChanged();
      onToast($t("detail.nameSaved"));
    } catch (error) {
      onToast(String(error));
    } finally {
      titleSaving = false;
    }
  }

  async function openTab(next) {
    if (next === "compat" && !linux) next = "files";
    tab = next;
    if (next === "art") await loadPreviews();
  }

  function closeOptions() {
    if (opened) opened = false;
    if (onClose) onClose();
  }
</script>

{#snippet artPreviewTile(slot)}
  <button
    class="art-preview"
    data-slot={slot.key}
    title={$t("detail.changeArt", { values: { name: slot.label.toLowerCase() } })}
    onclick={() => pickArtFile(slot.key)}
  >
    {#if artPreview[slot.key]}
      <img src={artPreview[slot.key]} alt={slot.label} />
    {:else}
      <span class="empty">{$t("detail.noArt", { values: { name: slot.label.toLowerCase() } })}</span>
    {/if}
    <em>{slot.label}</em>
  </button>
{/snippet}

{#if opened}
  <div class="modal-backdrop" onclick={closeOptions} data-gamepad-action="back" data-gamepad-label={$t("common.close")} transition:modalBackdrop>
    <div class="modal glass options-modal has-head" class:overlay-mode={overlayMode} onclick={(e) => e.stopPropagation()} in:modalPanelIn out:modalPanelOut>
      <header class="modal-head">
        <h3>{$t("detail.optionsTitle", { values: { name: game.title } })}</h3>
        <button
          type="button"
          class="modal-close"
          data-gamepad-skip
          onclick={closeOptions}
          aria-label={$t("common.close")}
          title={$t("common.close")}
        >
          <Icon name="close" size={18} />
        </button>
      </header>
      <div class="modal-body">
      <div class="side-layout">
        <nav class="side-nav">
          {#if overlayMode}
            <button class:active={tab === "overlay"} onclick={() => openTab("overlay")}>
              <Icon name="monitor" size={16} />
              {$t("settings.tabScreenshots")}
            </button>
            {#if hasAchievements}
              <button class:active={tab === "achievements"} onclick={() => openTab("achievements")}>
                <Icon name="trophy" size={16} />
                {$t("overlayMenu.achievementsHeading")}
              </button>
            {/if}
            <button class:active={tab === "screenshots"} onclick={() => openTab("screenshots")}>
              <Icon name="camera" size={16} />
              {$t("detail.tabScreenshots")}
            </button>
          {:else if isMinecraft}
            <button class:active={tab === "general"} onclick={() => openTab("general")}>
              <Icon name="settings" size={16} />
              {$t("minecraft.tabGeneral")}
            </button>
            <button class:active={tab === "skins"} onclick={() => openTab("skins")}>
              <Icon name="user" size={16} />
              {$t("minecraft.tabSkins")}
            </button>
            <button class:active={tab === "content"} onclick={() => openTab("content")}>
              <Icon name="layers" size={16} />
              {$t("minecraft.tabContent")}
            </button>
            <button class:active={tab === "versions"} onclick={() => openTab("versions")}>
              <Icon name="package" size={16} />
              {$t("minecraft.tabVersions")}
            </button>
            <button class:active={tab === "logs"} onclick={() => openTab("logs")}>
              <Icon name="scroll-text" size={16} />
              {$t("minecraft.tabLogs")}
            </button>
            <button class:active={tab === "art"} onclick={() => openTab("art")}>
              <Icon name="image" size={16} />
              {$t("detail.tabArt")}
            </button>
            <button class:active={tab === "screenshots"} onclick={() => openTab("screenshots")}>
              <Icon name="camera" size={16} />
              {$t("detail.tabScreenshots")}
            </button>
          {:else}
            {#if linux && !isEmulation}
              <button class:active={tab === "compat"} onclick={() => openTab("compat")}>
                <Icon name="wine" size={16} />
                {$t("detail.tabCompat")}
              </button>
            {/if}
            {#if !isEmulation}
              <button class:active={tab === "files"} onclick={() => openTab("files")}>
                <Icon name="folder" size={16} />
                {$t("detail.tabFiles")}
              </button>
            {/if}
            <button class:active={tab === "art"} onclick={() => openTab("art")}>
              <Icon name="image" size={16} />
              {$t("detail.tabArt")}
            </button>
            <button class:active={tab === "screenshots"} onclick={() => openTab("screenshots")}>
              <Icon name="camera" size={16} />
              {$t("detail.tabScreenshots")}
            </button>
          {/if}
        </nav>

        <div class="side-pane">
          {#if overlayMode && tab === "overlay"}
            <OverlaySettingsPanel
              cfg={overlayCfg}
              saveState={overlaySaveState}
              onPatch={onOverlayPatch}
            />
          {:else if overlayMode && tab === "achievements" && hasAchievements}
            <OverlayAchievementsPanel {game} />
          {:else if overlayMode && tab === "screenshots"}
            <OverlayScreenshotsPanel
              cfg={overlayCfg}
              {game}
              {mediaBase}
              saveState={overlaySaveState}
              onPatch={onOverlayPatch}
              onCapture={onOverlayCapture}
              {onToast}
            />
          {:else if isMinecraft && ["general", "skins", "content", "versions", "logs"].includes(tab)}
            <MinecraftPanel
              mode={tab}
              status={minecraft}
              {mediaBase}
              onUpdated={onMinecraftChanged}
              {onToast}
            />
          {:else if tab === "screenshots"}
            <ScreenshotGallery
              gameId={game.id}
              {mediaBase}
              {onToast}
              emptyText={$t("detail.screenshotEmpty")}
              hint={$t("detail.screenshotsHint")}
            />
          {:else if tab === "compat" && linux && !isMinecraft}
            <section class="side-section">
              <h4><Icon name="folder" size={16} />{$t("detail.winePrefix")}</h4>
              <p class="side-path" class:empty={!game.prefix}>{game.prefix ?? $t("common.notDetected")}</p>
              <div class="side-row">
                <button class="ghost" onclick={pickPrefix}>{$t("detail.choose")}</button>
                <button class="ghost" onclick={detectPrefix}>{$t("detail.detect")}</button>
                <button
                  class="ghost"
                  onclick={createPrefix}
                  disabled={prefixBusy || Boolean(game.prefix)}
                  title={game.prefix ? $t("detail.prefixExists") : undefined}
                >
                  {$t("detail.create")}
                </button>
                <button class="ghost mc-remove" onclick={() => clearField("prefix")} disabled={!game.prefix}>
                  {$t("common.delete")}
                </button>
              </div>
              {#if game.prefix}
                <p class="side-hint">{$t("detail.prefixExistsHint")}</p>
              {/if}
            </section>

            <section class="side-section">
              <h4><Icon name="wine" size={16} />{$t("detail.compatLayer")}</h4>
              <Dropdown value={game.proton ?? ""} options={protonOptions} onChange={setProton} />
              <p class="side-hint">{$t("detail.protonHint")}</p>
            </section>

            <section class="side-section">
              <h4><Icon name="monitor" size={16} />{$t("detail.platform")}</h4>
              <Dropdown
                value={game.platform_locked ? game.platform : ""}
                options={platformOptions}
                onChange={setPlatform}
              />
              <p class="side-hint">{$t("detail.platformHint")}</p>
            </section>
          {:else if tab === "files" && !isMinecraft}
            <section class="side-section">
              <h4><Icon name="sliders" size={16} />{$t("detail.gameName")}</h4>
              <div class="side-row">
                <input
                  class="settings-input"
                  style="flex:1;min-width:180px;width:auto;"
                  bind:value={titleDraft}
                  onkeydown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      renameGame();
                    }
                  }}
                />
                <button
                  class="ghost"
                  onclick={renameGame}
                  disabled={titleSaving || !titleDraft.trim() || titleDraft.trim() === game.title}
                >
                  {$t("common.save")}
                </button>
              </div>
              <p class="side-hint">{$t("detail.gameNameHint")}</p>
            </section>

            <section class="side-section">
              <h4><Icon name="file-terminal" size={16} />{$t("detail.executable")}</h4>
              <p class="side-path" class:empty={!game.executable}>{game.executable || $t("common.notDetected")}</p>
              <div class="side-row">
                <button class="ghost" onclick={pickExecutable}>{$t("detail.pickExecutable")}</button>
                <button class="ghost" onclick={detectExecutable} disabled={!game.install_dir}>{$t("detail.detect")}</button>
                <button class="ghost mc-remove" onclick={() => clearField("executable")} disabled={!game.executable}>
                  {$t("common.delete")}
                </button>
              </div>
            </section>

            <section class="side-section">
              <h4><Icon name="hard-drive" size={16} />{$t("detail.installFolder")}</h4>
              <p class="side-path" class:empty={!game.install_dir}>{game.install_dir || $t("common.notDetected")}</p>
              <div class="side-row">
                <button class="ghost" onclick={openFolder} disabled={!game.install_dir}>{$t("detail.openFolder")}</button>
                <button class="ghost" onclick={createShortcut} disabled={!game.install_dir}>{$t("detail.createShortcut")}</button>
                <button class="ghost mc-remove" onclick={() => clearField("install_dir")} disabled={!game.install_dir}>
                  {$t("common.delete")}
                </button>
              </div>
            </section>

            <section class="side-section">
              <h4><Icon name="hard-drive" size={16} />{$t("detail.size")}</h4>
              <p class="side-path">{size}</p>
              <button class="ghost" onclick={recalcSize}>{$t("detail.recalcSize")}</button>
            </section>
          {:else}
            <section class="side-section">
              <h4><Icon name="image" size={16} />{$t("detail.currentArt")}</h4>
              <p class="side-hint">{$t("detail.artHint")}</p>
              <div class="art-previews">
                {@render artPreviewTile(slotByKey.hero)}
                {@render artPreviewTile(slotByKey.background)}
                {@render artPreviewTile(slotByKey.cover)}
                <div class="art-preview-side">
                  {@render artPreviewTile(slotByKey.logo)}
                  {@render artPreviewTile(slotByKey.icon)}
                </div>
              </div>
              <button
                type="button"
                class="switch-row art-banner-toggle"
                role="switch"
                aria-checked={Boolean(game.banner_background)}
                disabled={!game.art?.hero}
                onclick={() => setBannerBackground(!game.banner_background)}
              >
                <span class="switch" aria-hidden="true"></span>
                <span>{$t("detail.useBannerBackground")}</span>
              </button>
              {#if game.art?.hero}
                <p class="side-hint">{$t("detail.useBannerBackgroundHint")}</p>
              {:else}
                <p class="side-hint">{$t("detail.useBannerBackgroundEmpty")}</p>
              {/if}
            </section>

            <section class="side-section">
              <h4><Icon name="search" size={16} />{$t("detail.searchArt")}</h4>
              <p class="side-hint">{$t("detail.searchArtHint")}</p>
              <button class="ghost" onclick={() => openArt()}>{$t("detail.searchArtButton")}</button>
            </section>

            <section class="side-section">
              <h4><Icon name="wallpaper" size={16} />{$t("detail.background")}</h4>
              <p class="side-hint">{$t("detail.backgroundHint")}</p>
              <button
                class="ghost"
                onclick={() => { opened = false; onAdjustBackground(game); }}
                disabled={!game.art?.background && !game.art?.hero && !game.art?.cover && game.rawg_id == null}
              >
                {$t("detail.adjustBackground")}
              </button>
            </section>
          {/if}
        </div>
      </div>
      </div>
    </div>
  </div>
{/if}

{#if artOpen}
  <div class="modal-backdrop" onclick={closeArt} data-gamepad-action="back" data-gamepad-label={$t("common.close")} transition:modalBackdrop>
    <div class="modal glass art-modal has-head" onclick={(e) => e.stopPropagation()} in:modalPanelIn out:modalPanelOut>
      <header class="modal-head">
        <h3>{$t("detail.artTitle", { values: { name: game.title } })}</h3>
        <button
          type="button"
          class="modal-close"
          data-gamepad-skip
          onclick={closeArt}
          aria-label={$t("common.close")}
          title={$t("common.close")}
        >
          <Icon name="close" size={18} />
        </button>
      </header>
      <div class="modal-body">
      {#if artTab !== "background"}
        <div class="art-search">
          <input
            bind:value={artQuery}
            placeholder={game.title}
            disabled={artBusy}
            oninput={onArtInput}
            onkeydown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                submitArtSearch();
              }
            }}
          />
          <button
            type="button"
            class="ghost btn-loading"
            disabled={artBusy}
            aria-busy={artBusy}
            onclick={submitArtSearch}
          >
            {#if artBusy}<Spinner size={14} />{/if}
            {$t("common.search")}
          </button>
        </div>
      {/if}

      {#if artBusy}
        <div class="art-hint art-loading"><Spinner size={14} />{$t("detail.loading")}</div>
      {:else if artTab !== "background" && artGames.length > 1}
        <div class="art-games">
          {#each artGames as [id, name]}
            <button class="ghost" class:active={id === artPicked} onclick={() => loadAssets(id)}>{name}</button>
          {/each}
        </div>
      {/if}

      <div class="art-tabs">
        {#each artSlots as slot}
          {@const count = artAssets.filter((asset) => asset.slot === slot.key).length}
          <button
            class="art-tab"
            class:active={artTab === slot.key}
            title={slot.hint}
            onclick={() => selectArtTab(slot.key)}
          >
            {slot.label}<span>{count}</span>
          </button>
        {/each}
        <button class="art-file" onclick={() => pickArtFile(artTab)}>{$t("detail.file")}</button>
      </div>

      {#if artList.length}
        <div class="art-grid" style={`--tile-ratio:${artShape.ratio};--tile-min:${artShape.min}px;`}>
          {#each artList as asset}
            <button
              class="art-tile"
              class:applied={asset.url === artApplied}
              class:applying={asset.url === artApplying}
              disabled={Boolean(artApplying)}
              aria-busy={asset.url === artApplying}
              title={asset.width ? `${asset.source} · ${asset.width}×${asset.height}` : asset.source}
              onclick={() => applyArt(asset)}
            >
              <img src={asset.thumb} alt="" loading="lazy" />
              {#if asset.url === artApplying}
                <span class="art-tile-busy"><Spinner size={20} /></span>
              {/if}
            </button>
          {/each}
        </div>
      {:else}
        <div class="art-hint">
          {$t("detail.noArtHint", { values: { name: artLabel } })}
        </div>
      {/if}
      </div>
    </div>
  </div>
{/if}
