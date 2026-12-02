<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { mediaUrl, accentInk, glowRgb, warmMedia } from "../lib/tauri";
  import Icon from "./Icon.svelte";

  export let game;
  export let mediaBase = "";
  export let accent = "#e6e6ec";
  export let accentRgb = { r: 230, g: 230, b: 236 };
  export let onChanged = () => {};
  export let onToast = () => {};
  export let onAdjustBackground = () => {};
  export let protons = [];
  export let running = null;
  // Se puede abrir desde el menú contextual de una tarjeta.
  export let optionsOpen = false;
  let optionsTab = "compat";

  const LOGO_WIDTH = 512;

  let busy = false;
  let stopping = false;

  // Cada tipo de arte tiene su hueco: banner (hero), panel (grid), logo e icono.
  const ART_SLOTS = [
    { key: "hero", label: "Banner", hint: "Fondo ancho" },
    { key: "cover", label: "Panel", hint: "600x900" },
    { key: "logo", label: "Logo", hint: "Título transparente" },
    { key: "icon", label: "Icono", hint: "Cuadrado" },
  ];

  let artOpen = false;
  let artQuery = "";
  let artGames = [];
  let artAssets = [];
  let artPicked = null;
  let artBusy = false;
  let artTab = ART_SLOTS[0].key;
  let artApplied = null;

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
  $: artLabel = (ART_SLOTS.find((slot) => slot.key === artTab)?.label ?? "").toLowerCase();

  onMount(() => {
    const stops = [];
    (async () => {
      stops.push(await listen("art-games", (e) => {
        if (e.payload.id !== game.id) return;
        artGames = e.payload.results;
        artBusy = false;
        if (artGames.length === 1) loadAssets(artGames[0][0]);
      }));
      stops.push(await listen("art-assets", (e) => {
        if (e.payload.id !== game.id) return;
        artAssets = e.payload.assets;
        artPicked = e.payload.sgdb_id;
        artBusy = false;
        // Si el tipo abierto no tiene nada, se salta al primero con resultados.
        if (!artAssets.some((asset) => asset.slot === artTab)) {
          const first = ART_SLOTS.find((slot) => artAssets.some((asset) => asset.slot === slot.key));
          if (first) artTab = first.key;
        }
      }));
    })();
    return () => stops.forEach((stop) => stop());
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
    const label = ART_SLOTS.find((entry) => entry.key === slot)?.label ?? slot;
    const path = await open({
      multiple: false,
      title: `Elegir ${label.toLowerCase()} del disco`,
      filters: [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp"] }],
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
    for (const slot of ART_SLOTS) {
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
    const path = await open({ directory: true, multiple: false, title: "Elegir prefijo Wine" });
    if (typeof path !== "string") return;
    await invoke("pick_prefix", { id: game.id, path });
    onChanged();
  }

  async function pickExecutable() {
    const path = await open({ multiple: false, title: "Elegir ejecutable del juego" });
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
  $: isRunning = running?.id === game.id;
  $: otherRunning = running && !isRunning ? running : null;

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
        title={otherRunning ? `En juego: ${otherRunning.title}` : undefined}
        onclick={play}
      >
        {isRunning ? (running.launching ? "Iniciando…" : "En juego") : "Jugar"}
      </button>
      {#if isRunning && !running.launching}
        <button
          class="detail-stop"
          aria-label="Cerrar juego"
          title={`Cerrar ${game.title}`}
          disabled={stopping}
          onclick={stopGame}
        >
          <Icon name="stop" size={18} />
        </button>
      {/if}
      <button class="detail-options" onclick={openOptions} aria-label="Opciones">
        <Icon name="settings" size={20} />
      </button>
    </div>
    {#if otherRunning}
      <div class="detail-running-hint"><i class="running-dot"></i>{otherRunning.launching ? "Iniciando" : "En juego"}: {otherRunning.title}</div>
    {/if}
  </div>

  <div class="detail-info glass">
    <div><span>Horas jugadas</span><b>{playtime}</b></div>
    <div><span>Peso</span><b>{size}</b></div>
    <div><span>Plataforma</span><b class="detail-platform">{game.platform === "linux" ? "Linux" : "Windows"}</b></div>
  </div>
</div>

{#if optionsOpen}
  <div class="modal-backdrop" onclick={() => (optionsOpen = false)}>
    <div class="modal glass options-modal" onclick={(e) => e.stopPropagation()}>
      <h3 style="margin:0 0 14px;">Ajustes de «{game.title}»</h3>
      <div class="side-layout">
        <nav class="side-nav">
          <button class:active={optionsTab === "compat"} onclick={() => openTab("compat")}>Compatibilidad</button>
          <button class:active={optionsTab === "files"} onclick={() => openTab("files")}>Archivos</button>
          <button class:active={optionsTab === "art"} onclick={() => openTab("art")}>Personalización</button>
        </nav>

        <div class="side-pane">
          {#if optionsTab === "compat"}
            <section class="side-section">
              <h4>Prefijo Wine</h4>
              <p class="side-path" class:empty={!game.prefix}>{game.prefix ?? "Sin detectar"}</p>
              <div class="side-row">
                <button class="ghost" onclick={pickPrefix}>Elegir…</button>
                <button class="ghost" onclick={detectPrefix}>Detectar</button>
                <button class="ghost" onclick={createPrefix}>Crear</button>
              </div>
            </section>

            <section class="side-section">
              <h4>Capa de compatibilidad</h4>
              <label class="side-select">
                <select value={game.proton ?? ""} onchange={(e) => setProton(e.currentTarget.value)}>
                  <option value="">Automática</option>
                  {#each protonNames as name (name)}
                    <option value={name}>{name}</option>
                  {/each}
                </select>
                <Icon name="chevron" size={12} />
              </label>
              <p class="side-hint">Proton con el que se lanza el juego. «Automática» usa el que indique el prefijo.</p>
            </section>

            <section class="side-section">
              <h4>Plataforma</h4>
              <label class="side-select">
                <select
                  value={game.platform_locked ? game.platform : ""}
                  onchange={(e) => setPlatform(e.currentTarget.value)}
                >
                  <option value="">Automática</option>
                  <option value="windows">Windows</option>
                  <option value="linux">Linux</option>
                </select>
                <Icon name="chevron" size={12} />
              </label>
              <p class="side-hint">
                «Automática» la deduce del ejecutable. Fijada a mano, los escaneos no la cambian y los .exe siguen
                lanzándose con Proton.
              </p>
            </section>
          {:else if optionsTab === "files"}
            <section class="side-section">
              <h4>Ejecutable</h4>
              <p class="side-path" class:empty={!game.executable}>{game.executable ?? "Sin detectar"}</p>
              <button class="ghost" onclick={pickExecutable}>Elegir ejecutable…</button>
            </section>

            <section class="side-section">
              <h4>Carpeta de instalación</h4>
              <p class="side-path">{game.install_dir}</p>
              <div class="side-row">
                <button class="ghost" onclick={openFolder}>Ver carpeta</button>
                <button class="ghost" onclick={createShortcut}>Crear atajo</button>
              </div>
            </section>

            <section class="side-section">
              <h4>Tamaño</h4>
              <p class="side-path">{size}</p>
              <button class="ghost" onclick={recalcSize}>Calcular tamaño</button>
            </section>
          {:else}
            <section class="side-section">
              <h4>Arte actual</h4>
              <p class="side-hint">Toca una imagen para cambiarla manualmente desde el disco.</p>
              <div class="art-previews">
                {#each ART_SLOTS as slot}
                  <button
                    class="art-preview"
                    data-slot={slot.key}
                    title={`Cambiar ${slot.label.toLowerCase()} desde el disco`}
                    onclick={() => pickArtFile(slot.key)}
                  >
                    {#if artPreview[slot.key]}
                      <img src={artPreview[slot.key]} alt={slot.label} />
                    {:else}
                      <span class="empty">Sin {slot.label.toLowerCase()}</span>
                    {/if}
                    <em>{slot.label}</em>
                  </button>
                {/each}
              </div>
            </section>

            <section class="side-section">
              <h4>Buscar arte</h4>
              <p class="side-hint">Resultados de Steam y SteamGridDB por tipo.</p>
              <button class="ghost" onclick={() => openArt()}>Buscar arte…</button>
            </section>

            <section class="side-section">
              <h4>Fondo</h4>
              <p class="side-hint">Mueve y amplía la imagen de fondo del juego.</p>
              <button
                class="ghost"
                onclick={() => { optionsOpen = false; onAdjustBackground(game); }}
                disabled={!game.art?.hero && !game.art?.cover}
              >
                Ajustar fondo…
              </button>
            </section>
          {/if}
        </div>
      </div>

      <div class="side-footer">
        <button class="ghost" onclick={() => (optionsOpen = false)}>Cerrar</button>
      </div>
    </div>
  </div>
{/if}

{#if artOpen}
  <div class="modal-backdrop" onclick={closeArt}>
    <div class="modal glass art-modal" onclick={(e) => e.stopPropagation()}>
      <h3 style="margin-top:0;">Arte de «{game.title}»</h3>
      <div class="art-search">
        <input bind:value={artQuery} placeholder={game.title} onkeydown={(e) => e.key === "Enter" && searchArt()} />
        <button class="ghost" onclick={searchArt}>Buscar</button>
      </div>

      {#if artBusy}
        <div class="art-hint">Cargando…</div>
      {:else if artGames.length > 1}
        <div class="art-games">
          {#each artGames as [id, name]}
            <button class="ghost" class:active={id === artPicked} onclick={() => loadAssets(id)}>{name}</button>
          {/each}
        </div>
      {/if}

      <div class="art-tabs">
        {#each ART_SLOTS as slot}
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
        <button class="art-file" onclick={() => pickArtFile(artTab)}>Archivo…</button>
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
          Sin {artLabel} para este juego. Puedes elegir una imagen del disco con «Archivo…».
        </div>
      {/if}

      <div style="margin-top:16px;text-align:right;">
        <button class="ghost" onclick={closeArt}>Cerrar</button>
      </div>
    </div>
  </div>
{/if}
