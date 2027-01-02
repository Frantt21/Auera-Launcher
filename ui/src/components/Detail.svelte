<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { fade, fly } from "svelte/transition";
  import { mediaUrl, accentInk, glowRgb, warmMedia, warmedMediaUrl, preloadImage, mediaBox, fitBox } from "../lib/tauri";
  import Icon from "./Icon.svelte";
  import GameOptions from "./GameOptions.svelte";
  import AchievementsDialog from "./AchievementsDialog.svelte";
  import Spinner from "./Spinner.svelte";
  import { t } from "../lib/i18n";

  export let game;
  export let mediaBase = "";
  export let accent = "#e6e6ec";
  export let accentRgb = { r: 230, g: 230, b: 236 };
  export let onChanged = () => {};
  export let onToast = () => {};
  export let onAdjustBackground = () => {};
  export let protons = [];
  export let running = null;
  export let linux = false;
  export let minecraft = null;
  export let onMinecraftChanged = () => {};
  // Se puede abrir desde el menú contextual de una tarjeta.
  export let optionsOpen = false;
  export let optionsStartTab = null;

  const LOGO_WIDTH = 512;
  const LOGO_MAX_W = 320;
  const LOGO_MAX_H = 190;

  let busy = false;
  let repairBusy = false;
  let stopping = false;
  let launchError = null;
  let mc = minecraft;
  let mcLoading = false;
  let versionMenuOpen = false;
  let achievementsOpen = false;
  let optionsTab = null;
  let appliedOptionsTab = null;
  $: if (optionsOpen && optionsStartTab && optionsStartTab !== appliedOptionsTab) {
    appliedOptionsTab = optionsStartTab;
    optionsTab = optionsStartTab;
  }
  $: if (!optionsOpen) {
    optionsTab = null;
    appliedOptionsTab = null;
  }

  // Capturas de RAWG: se sirven desde la caché local del backend.
  let shots = [];
  let shotIndex = 0;
  // Hasta que responde RAWG se reserva el hueco del carrusel.
  let shotsReady = false;
  // URL visible: solo se asigna cuando su miniatura ya está en caché.
  let shotSrc = null;
  // Galería: la captura pulsada se abre a pantalla completa.
  let galleryOpen = false;
  let galleryIndex = 0;

  onMount(() => {
    const stops = [];
    (async () => {
      // Llegan por tandas: la primera se pinta sin esperar a las demás.
      stops.push(await listen("game-shots", (e) => {
        if (e.payload.id !== game.id) return;
        shots = e.payload.shots ?? [];
        if (!shotSrc && shots.length) showShot(0);
        if (e.payload.done) shotsReady = true;
      }));
      invoke("game_screenshots", { id: game.id }).catch(() => {});
    })();
    const onKey = (event) => {
      if (!galleryOpen) return;
      if (event.key === "Escape") closeGallery();
      else if (event.key === "ArrowLeft") prevGalleryShot();
      else if (event.key === "ArrowRight") nextGalleryShot();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      stops.forEach((stop) => stop());
      window.removeEventListener("keydown", onKey);
    };
  });

  let logoPath = null;
  let logoUrl = null;
  let logoSlot = null;
  let logoToken = 0;

  // El título solo se usa cuando el juego no tiene logo. Si existe, se reserva
  // su hueco y entra la imagen sin mostrar texto entre medias.
  $: if (game.art.logo !== logoPath) loadLogo(game.art.logo);

  async function loadLogo(path) {
    logoPath = path;
    logoUrl = null;
    logoSlot = fitBox(mediaBox(path, LOGO_WIDTH), LOGO_MAX_W, LOGO_MAX_H);
    const token = ++logoToken;
    if (!path) return;
    const cached = warmedMediaUrl(mediaBase, path, LOGO_WIDTH);
    if (!cached) await warmMedia(path, LOGO_WIDTH);
    if (token !== logoToken) return;
    const url = cached ?? mediaUrl(mediaBase, path, LOGO_WIDTH);
    logoUrl = url;
    const box = await preloadImage(url, `${path}|${LOGO_WIDTH}`);
    if (token !== logoToken) return;
    if (!box.ok) {
      logoUrl = null;
      return;
    }
    logoSlot = fitBox(box, LOGO_MAX_W, LOGO_MAX_H) ?? logoSlot;
  }

  function openOptions(tab = null) {
    optionsTab = tab ?? (isMinecraft ? "general" : null);
    optionsOpen = true;
  }

  function closeVersionMenu(event) {
    if (!versionMenuOpen) return;
    if (event.target instanceof Element && event.target.closest(".detail-play-group, .mc-version-menu")) return;
    versionMenuOpen = false;
  }

  async function loadMinecraft() {
    mcLoading = true;
    try {
      mc = await invoke("minecraft_status");
      onMinecraftChanged(mc);
    } catch (e) {
      onToast(String(e));
    } finally {
      mcLoading = false;
    }
  }

  async function selectVersion(id) {
    try {
      mc = await invoke("minecraft_set_version", { version: id });
      onMinecraftChanged(mc);
      versionMenuOpen = false;
      launchError = null;
    } catch (e) {
      onToast(String(e));
    }
  }

  async function manageVersions() {
    versionMenuOpen = false;
    openOptions("versions");
  }

  function applyMinecraft(status) {
    mc = status;
    onMinecraftChanged(status);
  }

  // Mismo color que el halo de las tarjetas, para que el botón no herede acentos apagados.
  $: glowRgbValue = /^#[0-9a-f]{6}$/i.test(accent) ? glowRgb(accent) : accentRgb;
  $: glow = `rgb(${glowRgbValue.r}, ${glowRgbValue.g}, ${glowRgbValue.b})`;
  $: glowInk = accentInk(glowRgbValue);
  $: playtime =
    game.playtime_min === 0
      ? "—"
      : game.playtime_min < 60
        ? `${game.playtime_min} min`
        : `${Math.floor(game.playtime_min / 60)} h ${game.playtime_min % 60} min`;
  $: size = game.size_bytes ? `${(game.size_bytes / 1073741824).toFixed(1)} GB` : "—";
  $: isNativeLinux =
    game.platform === "linux" && !/\.exe$/i.test(game.executable ?? "");
  $: compat = (() => {
    const labels = {
      platinum: "Platinum",
      gold: "Gold",
      silver: "Silver",
      bronze: "Bronze",
      borked: "Borked",
    };
    if (isNativeLinux) return { key: "native", label: $t("detail.tierNative"), title: undefined };
    const key = game.tier ?? "unknown";
    if (labels[key]) return { key, label: labels[key], title: `ProtonDB: ${labels[key]}` };
    return { key: "unknown", label: "—", title: $t("detail.noTier") };
  })();
  $: isRunning = running?.id === game.id;
  $: otherRunning = running && !isRunning ? running : null;
  $: isMinecraft = game.source === "minecraft";
  $: isEmulation = game.source === "emulation";
  $: hasAchievements = !isMinecraft && !isEmulation;
  $: if (!hasAchievements) achievementsOpen = false;
  $: selectedVersion = mc?.selected ?? mc?.settings?.version ?? null;
  $: if (isMinecraft && !mc && !mcLoading) loadMinecraft();
  $: if (!isMinecraft) {
    versionMenuOpen = false;
    mc = null;
  }

  // Sin ancho pedido no se redimensiona: el webview escala el archivo ya
  // descargado y el protocolo solo lo lee.
  function showShot(index) {
    const path = shots[index];
    if (!path) return;
    shotIndex = index;
    shotSrc = mediaUrl(mediaBase, path);
  }

  function stepShot(step) {
    if (!shots.length) return;
    showShot((shotIndex + step + shots.length) % shots.length);
  }

  function goToShot(index) {
    showShot(index);
  }

  function openGallery(index) {
    galleryIndex = index;
    galleryOpen = true;
  }

  function closeGallery() {
    galleryOpen = false;
  }

  function goToGalleryShot(index) {
    galleryIndex = index;
    showShot(index);
  }

  function prevGalleryShot() {
    if (!shots.length) return;
    goToGalleryShot((galleryIndex - 1 + shots.length) % shots.length);
  }

  function nextGalleryShot() {
    if (!shots.length) return;
    goToGalleryShot((galleryIndex + 1) % shots.length);
  }

  async function play() {
    if (isMinecraft && mc && !selectedVersion) {
      onToast($t("minecraft.noVersions"));
      return;
    }
    busy = true;
    launchError = null;
    try {
      await invoke("play", { id: game.id });
      if (isMinecraft) {
        mc = await invoke("minecraft_status");
        onMinecraftChanged(mc);
      }
    }
    catch (e) {
      launchError = String(e);
      onToast(launchError);
    }
    finally { busy = false; onChanged(); }
  }

  async function stop() {
    if (stopping) return;
    stopping = true;
    try {
      await invoke("stop_game");
      onChanged();
    } catch (e) {
      onToast(String(e));
    } finally {
      stopping = false;
    }
  }

  async function repairMinecraft() {
    if (!selectedVersion) {
      onToast($t("minecraft.noVersions"));
      return;
    }
    repairBusy = true;
    try {
      mc = await invoke("minecraft_repair");
      onMinecraftChanged(mc);
      launchError = null;
      onToast($t("minecraft.repairDone"));
    } catch (e) {
      onToast(String(e));
    } finally {
      repairBusy = false;
    }
  }

</script>

<div class="detail">
  <div class="detail-main">
    {#if logoUrl || game.art.logo}
      <span
        class="detail-logo-slot"
        style={logoSlot ? `width:${logoSlot.width}px;height:${logoSlot.height}px;` : undefined}
      >
        {#if logoUrl}
          <img class="detail-logo" src={logoUrl} alt={game.title} decoding="async" draggable="false" />
        {:else}
          <span class="detail-logo-placeholder" aria-hidden="true"></span>
        {/if}
      </span>
    {:else}
      <h1 class="detail-title">{game.title}</h1>
    {/if}
    <div class="detail-actions">
      <div class="detail-play-group" class:split={isMinecraft && !isRunning}>
        <button
          class="detail-play"
          class:in-game={isRunning}
          class:btn-loading={busy || (isRunning && (running.launching || stopping))}
          style={`--glow:${glow};--glow-ink:${glowInk};`}
          disabled={busy || repairBusy || game.blocked || (isRunning
            ? stopping || running.launching
            : Boolean(running) || (isMinecraft && mc && !selectedVersion))}
          title={isRunning
            ? $t("detail.closeGameTitle", { values: { name: game.title } })
            : otherRunning
              ? $t("detail.inGameTitle", { values: { name: otherRunning.title } })
              : undefined}
          onclick={isRunning ? stop : play}
        >
          {#if busy || (isRunning && (running.launching || stopping))}<Spinner size={16} />{/if}
          {isRunning
            ? running.launching
              ? running.creating_prefix
                ? $t("detail.creatingPrefix")
                : $t("detail.launching")
              : stopping
                ? $t("detail.stopping")
                : $t("detail.closeGame")
            : $t("detail.play")}
        </button>
        {#if isMinecraft && !isRunning}
          <button
            class="detail-play-arrow"
            style={`--glow:${glow};--glow-ink:${glowInk};`}
            disabled={busy || repairBusy || Boolean(running)}
            aria-label={$t("minecraft.chooseVersion")}
            aria-expanded={versionMenuOpen}
            onclick={() => (versionMenuOpen = !versionMenuOpen)}
          >
            <Icon name="chevron" size={16} />
          </button>
        {/if}
      </div>
      {#if hasAchievements}
        <button
          class="detail-options detail-trophy"
          onclick={() => (achievementsOpen = true)}
          aria-label={$t("detail.achievements.open")}
          title={$t("detail.achievements.open")}
        >
          <Icon name="trophy" size={20} />
        </button>
      {/if}
      <button class="detail-options" onclick={() => openOptions()} aria-label={$t("detail.options")}>
        <Icon name="settings" size={20} />
      </button>
      {#if versionMenuOpen && isMinecraft}
        <div class="mc-version-menu glass" role="menu" transition:fly={{ y: -6, duration: 150 }}>
          <div class="mc-version-menu-head">{$t("minecraft.version")}</div>
          {#each mc?.versions ?? [] as version (version.id)}
            <button
              class="mc-version-menu-item"
              class:active={version.id === selectedVersion}
              role="menuitem"
              onclick={() => selectVersion(version.id)}
            >
              <span>{version.id}</span>
              <em>{version.loader}</em>
            </button>
          {:else}
            <p class="mc-version-menu-empty">{$t("minecraft.noVersions")}</p>
          {/each}
          <button class="mc-version-menu-manage" onclick={manageVersions}>{$t("minecraft.manage")}</button>
        </div>
      {/if}
    </div>
    {#if isMinecraft && selectedVersion}
      <div class="detail-version">{$t("minecraft.currentVersion")}: <b>{selectedVersion}</b></div>
    {/if}
    {#if launchError}
      <div class="launch-error">
        <Icon name="info" size={18} />
        <div>
          <strong>{$t("detail.launchFailed")}</strong>
          <p>{launchError}</p>
          <div class="side-row">
            <button class="ghost" onclick={play} disabled={busy || repairBusy}>{$t("detail.retry")}</button>
            {#if isMinecraft}
              <button class="ghost" onclick={repairMinecraft} disabled={repairBusy || !selectedVersion}>
                {repairBusy ? $t("minecraft.repairing") : $t("minecraft.repair")}
              </button>
              <button class="ghost" onclick={() => openOptions("versions")}>{$t("detail.manageVersions")}</button>
            {:else}
              <button class="ghost" onclick={() => openOptions()}>{$t("detail.options")}</button>
            {/if}
          </div>
        </div>
      </div>
    {/if}
    {#if otherRunning}
      <div class="detail-running-hint"><i class="running-dot"></i>{otherRunning.launching ? $t("detail.launchingTitle", { values: { name: otherRunning.title } }) : $t("detail.inGameTitle", { values: { name: otherRunning.title } })}</div>
    {/if}
  </div>

  <div class="detail-side">
    {#if shotSrc || !shotsReady}
      <div class="shots" class:pending={!shotSrc}>
        {#if shotSrc}
          <button class="shots-open" aria-label={$t("detail.openShot", { values: { index: shotIndex + 1 } })} onclick={() => openGallery(shotIndex)}>
            <img
              class="shots-image"
              src={shotSrc}
              alt={$t("detail.shotAlt", { values: { name: game.title, current: shotIndex + 1, total: shots.length } })}
            />
          </button>
          {#if shots.length > 1}
            <button class="shots-arrow prev" aria-label={$t("detail.previousShot")} onclick={() => stepShot(-1)}>
              <Icon name="back" size={18} />
            </button>
            <button class="shots-arrow next" aria-label={$t("detail.nextShot")} onclick={() => stepShot(1)}>
              <Icon name="next" size={18} />
            </button>
            <div class="shots-dots">
              {#each shots as shot, index (shot)}
                <button
                  class="shots-dot"
                  class:active={index === shotIndex}
                  aria-label={$t("detail.goToShot", { values: { index: index + 1 } })}
                  onclick={() => goToShot(index)}
                ></button>
              {/each}
            </div>
          {/if}
        {/if}
      </div>
    {/if}

    <div class="detail-info">
      <div><span>{$t("detail.playtime")}</span><b>{playtime}</b></div>
      <div><span>{$t("detail.weight")}</span><b>{size}</b></div>
      {#if isEmulation}
        <div>
          <span>{$t("detail.console")}</span>
          <b class="detail-platform">{game.console || (game.emulator === "pcsx2" ? "PCSX2" : "Dolphin")}</b>
        </div>
      {:else}
        <div><span>{$t("detail.platform")}</span><b class="detail-platform">{game.platform === "linux" ? "Linux" : "Windows"}</b></div>
        {#if linux}
          <div>
            <span>{$t("detail.compatibility")}</span>
            <b class="detail-tier" data-tier={compat.key} title={compat.title}>{compat.label}</b>
          </div>
        {/if}
      {/if}
    </div>
  </div>
</div>

{#if galleryOpen && shots.length}
  <div
    class="gallery"
    transition:fade={{ duration: 180 }}
    role="dialog"
    aria-modal="true"
    aria-label={$t("detail.galleryLabel", { values: { name: game.title } })}
  >
    <button class="gallery-backdrop" aria-label={$t("common.close")} onclick={closeGallery}></button>
    <div class="gallery-frame">
      <button class="gallery-close" aria-label={$t("common.close")} onclick={closeGallery}>
        <img
          class="gallery-image"
          src={mediaUrl(mediaBase, shots[galleryIndex])}
          alt={$t("detail.shotAlt", { values: { name: game.title, current: galleryIndex + 1, total: shots.length } })}
        />
      </button>
      {#if shots.length > 1}
        <button class="gallery-arrow prev" aria-label={$t("detail.previousShot")} onclick={prevGalleryShot}>
          <Icon name="back" size={20} />
        </button>
        <button class="gallery-arrow next" aria-label={$t("detail.nextShot")} onclick={nextGalleryShot}>
          <Icon name="next" size={20} />
        </button>
        <div class="gallery-dots">
          {#each shots as shot, index (shot)}
            <button
              class="shots-dot"
              class:active={index === galleryIndex}
              aria-label={$t("detail.goToShot", { values: { index: index + 1 } })}
              onclick={() => goToGalleryShot(index)}
            ></button>
          {/each}
        </div>
      {/if}
    </div>
  </div>
{/if}


<svelte:window onclick={closeVersionMenu} />

<GameOptions
  bind:opened={optionsOpen}
  {game}
  {mediaBase}
  {protons}
  {linux}
  startTab={optionsTab}
  minecraft={mc}
  onMinecraftChanged={applyMinecraft}
  {onToast}
  {onChanged}
  {onAdjustBackground}
/>

<AchievementsDialog {game} open={achievementsOpen && hasAchievements} onClose={() => (achievementsOpen = false)} />
