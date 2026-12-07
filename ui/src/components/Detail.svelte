<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { mediaUrl, accentInk, glowRgb, warmMedia } from "../lib/tauri";
  import Icon from "./Icon.svelte";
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
  // Se puede abrir desde el menú contextual de una tarjeta.
  export let optionsOpen = false;
  let optionsTab = "compat";

  const LOGO_WIDTH = 512;

  let busy = false;
  let stopping = false;

  // Cada tipo de arte tiene su hueco: banner (hero), panel (grid), logo e icono.
  $: artSlots = [
    { key: "hero", label: $t("detail.art.banner"), hint: $t("detail.art.bannerHint") },
    { key: "cover", label: $t("detail.art.panel"), hint: $t("detail.art.panelHint") },
    { key: "logo", label: $t("detail.art.logo"), hint: $t("detail.art.logoHint") },
    { key: "icon", label: $t("detail.art.icon"), hint: $t("detail.art.iconHint") },
  ];

  let artOpen = false;
  let artQuery = "";
  let artGames = [];
  let artAssets = [];
  let artPicked = null;
  let artBusy = false;
  let artTab = "hero";
  let artApplied = null;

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

  // Cada tipo tiene su forma: el panel es vertical, el logo muy ancho.
  const ART_SHAPES = {
    hero: { ratio: "16 / 9", min: 160 },
    cover: { ratio: "3 / 4", min: 132 },
    logo: { ratio: "3 / 1", min: 160 },
    icon: { ratio: "1 / 1", min: 96 },
  };
  $: artShape = ART_SHAPES[artTab] ?? ART_SHAPES.hero;
  $: protonNames = [...new Set([...(game.proton ? [game.proton] : []), ...protons.map((proton) => proton.name)])];
  $: artList = artAssets.filter((asset) => asset.slot === artTab);
  $: artLabel = (artSlots.find((slot) => slot.key === artTab)?.label ?? "").toLowerCase();

  onMount(() => {
    const stops = [];
    (async () => {
      stops.push(await listen("art-games", (e) => {
        if (e.payload.id !== game.id) return;
        artGames = e.payload.results;
        artBusy = false;
        if (artGames.length === 1) loadAssets(artGames[0][0]);
      }));
      // Llegan por tandas: la primera se pinta sin esperar a las demás.
      stops.push(await listen("game-shots", (e) => {
        if (e.payload.id !== game.id) return;
        shots = e.payload.shots ?? [];
        if (!shotSrc && shots.length) showShot(0);
        if (e.payload.done) shotsReady = true;
      }));
      invoke("game_screenshots", { id: game.id }).catch(() => {});
      stops.push(await listen("art-assets", (e) => {
        if (e.payload.id !== game.id) return;
        artAssets = e.payload.assets;
        artPicked = e.payload.sgdb_id;
        artBusy = false;
        // Si el tipo abierto no tiene nada, se salta al primero con resultados.
        if (!artAssets.some((asset) => asset.slot === artTab)) {
          const first = artSlots.find((slot) => artAssets.some((asset) => asset.slot === slot.key));
          if (first) artTab = first.key;
        }
      }));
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

  function openArt(slot = artTab) {
    artTab = slot;
    artOpen = true;
    artQuery = game.title;
    artGames = [];
    artAssets = [];
    artPicked = null;
    searchArt();
  }

  async function closeArt() {
    artOpen = false;
    if (optionsOpen && optionsTab === "art") await loadPreviews();
  }

  async function searchArt() {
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
    await invoke("art_apply", { id: game.id, slot: asset.slot, url: asset.url });
    artApplied = asset.url;
    onChanged();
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
    if (optionsOpen && optionsTab === "art") await loadPreviews();
  }
  let logoPath = null;
  let logoUrl = null;

  // El título se muestra al instante y el logo entra cuando su miniatura ya
  // está en caché; pedirla sin preparar congelaba la interfaz.
  $: if (game.art.logo !== logoPath) loadLogo(game.art.logo);

  async function loadLogo(path) {
    logoPath = path;
    logoUrl = null;
    if (!path) return;
    await warmMedia(path, LOGO_WIDTH);
    if (logoPath !== path) return;
    logoUrl = mediaUrl(mediaBase, path, LOGO_WIDTH);
  }

  function openOptions() {
    optionsTab = "compat";
    optionsOpen = true;
  }

  async function openTab(tab) {
    optionsTab = tab;
    if (tab === "art") await loadPreviews();
  }

  // Miniaturas de lo que tiene puesto el juego; se preparan antes de pedirlas
  // para que el protocolo no tenga que redimensionar en el hilo de la interfaz.
  let artPreview = {};
  async function loadPreviews() {
    const widths = { hero: 480, cover: 320, logo: 420, icon: 96 };
    const next = {};
    for (const slot of artSlots) {
      const path = game.art?.[slot.key];
      if (!path) continue;
      await warmMedia(path, widths[slot.key]);
      next[slot.key] = mediaUrl(mediaBase, path, widths[slot.key]);
    }
    artPreview = next;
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

  async function createPrefix() {
    await invoke("create_prefix", { id: game.id, protonLabel: game.proton ?? "" });
    onChanged();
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

  // Editables a mano: el selector nativo devuelve la ruta y el backend la valida.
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
  $: isNativeLinux = game.platform === "linux" && !/\.exe$/i.test(game.executable ?? "");
  $: compat = (() => {
    const labels = {
      platinum: "Platinum",
      gold: "Gold",
      silver: "Silver",
      bronze: "Bronze",
      borked: "Borked",
    };
    const key = game.tier ?? "unknown";
    if (labels[key]) return { key, label: labels[key], title: `ProtonDB: ${labels[key]}` };
    if (isNativeLinux) return { key: "native", label: $t("detail.tierNative"), title: undefined };
    return { key: "unknown", label: "—", title: $t("detail.noTier") };
  })();
  $: isRunning = running?.id === game.id;
  $: otherRunning = running && !isRunning ? running : null;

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
    busy = true;
    try { await invoke("play", { id: game.id }); }
    catch (e) { onToast(String(e)); }
    finally { busy = false; onChanged(); }
  }

  async function stopGame() {
    if (stopping) return;
    stopping = true;
    try { await invoke("stop_game"); }
    catch (e) { onToast(String(e)); }
    finally { stopping = false; }
  }
</script>

<div class="detail">
  <div class="detail-main">
    {#if logoUrl}
      <img class="detail-logo" src={logoUrl} alt={game.title} />
    {:else}
      <h1 class="detail-title">{game.title}</h1>
    {/if}
    <div class="detail-actions">
      <button
        class="detail-play"
        class:in-game={isRunning}
        style={`--glow:${glow};--glow-ink:${glowInk};`}
        disabled={busy || game.blocked || Boolean(running)}
        title={otherRunning ? $t("detail.inGameTitle", { values: { name: otherRunning.title } }) : undefined}
        onclick={play}
      >
        {isRunning ? (running.launching ? $t("detail.launching") : $t("detail.inGame")) : $t("detail.play")}
      </button>
      {#if isRunning && !running.launching}
        <button
          class="detail-stop"
          aria-label={$t("detail.closeGame")}
          title={$t("detail.closeGameTitle", { values: { name: game.title } })}
          disabled={stopping}
          onclick={stopGame}
        >
          <Icon name="stop" size={18} />
        </button>
      {/if}
      <button class="detail-options" onclick={openOptions} aria-label={$t("detail.options")}>
        <Icon name="settings" size={20} />
      </button>
    </div>
    {#if otherRunning}
      <div class="detail-running-hint"><i class="running-dot"></i>{otherRunning.launching ? $t("detail.launchingTitle", { values: { name: otherRunning.title } }) : $t("detail.inGameTitle", { values: { name: otherRunning.title } })}</div>
    {/if}
  </div>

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
    <div><span>{$t("detail.platform")}</span><b class="detail-platform">{game.platform === "linux" ? "Linux" : "Windows"}</b></div>
    {#if linux}
      <div>
        <span>{$t("detail.compatibility")}</span>
        <b class="detail-tier" data-tier={compat.key} title={compat.title}>{compat.label}</b>
      </div>
    {/if}
  </div>
</div>

{#if galleryOpen && shots.length}
  <div
    class="gallery"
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

{#if optionsOpen}
  <div class="modal-backdrop" onclick={() => (optionsOpen = false)} data-gamepad-action="back" data-gamepad-label={$t("common.close")}>
    <div class="modal glass options-modal" onclick={(e) => e.stopPropagation()}>
      <h3 style="margin:0 0 14px;">{$t("detail.optionsTitle", { values: { name: game.title } })}</h3>
      <div class="side-layout">
        <nav class="side-nav">
          <button class:active={optionsTab === "compat"} onclick={() => openTab("compat")}>{$t("detail.tabCompat")}</button>
          <button class:active={optionsTab === "files"} onclick={() => openTab("files")}>{$t("detail.tabFiles")}</button>
          <button class:active={optionsTab === "art"} onclick={() => openTab("art")}>{$t("detail.tabArt")}</button>
        </nav>

        <div class="side-pane">
          {#if optionsTab === "compat"}
            <section class="side-section">
              <h4>{$t("detail.winePrefix")}</h4>
              <p class="side-path" class:empty={!game.prefix}>{game.prefix ?? $t("common.notDetected")}</p>
              <div class="side-row">
                <button class="ghost" onclick={pickPrefix}>{$t("detail.choose")}</button>
                <button class="ghost" onclick={detectPrefix}>{$t("detail.detect")}</button>
                <button class="ghost" onclick={createPrefix}>{$t("detail.create")}</button>
              </div>
            </section>

            <section class="side-section">
              <h4>{$t("detail.compatLayer")}</h4>
              <label class="side-select">
                <select value={game.proton ?? ""} onchange={(e) => setProton(e.currentTarget.value)}>
                  <option value="">{$t("common.automatic")}</option>
                  {#each protonNames as name (name)}
                    <option value={name}>{name}</option>
                  {/each}
                </select>
                <Icon name="chevron" size={12} />
              </label>
              <p class="side-hint">{$t("detail.protonHint")}</p>
            </section>

            <section class="side-section">
              <h4>{$t("detail.platform")}</h4>
              <label class="side-select">
                <select
                  value={game.platform_locked ? game.platform : ""}
                  onchange={(e) => setPlatform(e.currentTarget.value)}
                >
                  <option value="">{$t("common.automatic")}</option>
                  <option value="windows">Windows</option>
                  <option value="linux">Linux</option>
                </select>
                <Icon name="chevron" size={12} />
              </label>
              <p class="side-hint">{$t("detail.platformHint")}</p>
            </section>
          {:else if optionsTab === "files"}
            <section class="side-section">
              <h4>{$t("detail.executable")}</h4>
              <p class="side-path" class:empty={!game.executable}>{game.executable ?? $t("common.notDetected")}</p>
              <button class="ghost" onclick={pickExecutable}>{$t("detail.pickExecutable")}</button>
            </section>

            <section class="side-section">
              <h4>{$t("detail.installFolder")}</h4>
              <p class="side-path">{game.install_dir}</p>
              <div class="side-row">
                <button class="ghost" onclick={openFolder}>{$t("detail.openFolder")}</button>
                <button class="ghost" onclick={createShortcut}>{$t("detail.createShortcut")}</button>
              </div>
            </section>

            <section class="side-section">
              <h4>{$t("detail.size")}</h4>
              <p class="side-path">{size}</p>
              <button class="ghost" onclick={recalcSize}>{$t("detail.recalcSize")}</button>
            </section>
          {:else}
            <section class="side-section">
              <h4>{$t("detail.currentArt")}</h4>
              <p class="side-hint">{$t("detail.artHint")}</p>
              <div class="art-previews">
                {#each artSlots as slot}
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
                {/each}
              </div>
            </section>

            <section class="side-section">
              <h4>{$t("detail.searchArt")}</h4>
              <p class="side-hint">{$t("detail.searchArtHint")}</p>
              <button class="ghost" onclick={() => openArt()}>{$t("detail.searchArtButton")}</button>
            </section>

            <section class="side-section">
              <h4>{$t("detail.background")}</h4>
              <p class="side-hint">{$t("detail.backgroundHint")}</p>
              <button
                class="ghost"
                onclick={() => { optionsOpen = false; onAdjustBackground(game); }}
                disabled={!game.art?.hero && !game.art?.cover}
              >
                {$t("detail.adjustBackground")}
              </button>
            </section>
          {/if}
        </div>
      </div>

      <div class="side-footer">
        <button class="ghost" onclick={() => (optionsOpen = false)}>{$t("common.close")}</button>
      </div>
    </div>
  </div>
{/if}

{#if artOpen}
  <div class="modal-backdrop" onclick={closeArt} data-gamepad-action="back" data-gamepad-label={$t("common.close")}>
    <div class="modal glass art-modal" onclick={(e) => e.stopPropagation()}>
      <h3 style="margin-top:0;">{$t("detail.artTitle", { values: { name: game.title } })}</h3>
      <div class="art-search">
        <input bind:value={artQuery} placeholder={game.title} onkeydown={(e) => e.key === "Enter" && searchArt()} />
        <button class="ghost" onclick={searchArt}>{$t("common.search")}</button>
      </div>

      {#if artBusy}
        <div class="art-hint">{$t("detail.loading")}</div>
      {:else if artGames.length > 1}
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
            onclick={() => (artTab = slot.key)}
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
              title={`${asset.source} · ${asset.width}×${asset.height}`}
              onclick={() => applyArt(asset)}
            >
              <img src={asset.thumb} alt="" loading="lazy" />
            </button>
          {/each}
        </div>
      {:else}
        <div class="art-hint">
          {$t("detail.noArtHint", { values: { name: artLabel } })}
        </div>
      {/if}

      <div style="margin-top:16px;text-align:right;">
        <button class="ghost" onclick={closeArt}>{$t("common.close")}</button>
      </div>
    </div>
  </div>
{/if}
