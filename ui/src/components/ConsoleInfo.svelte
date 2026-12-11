<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { fade, fly } from "svelte/transition";
  import { mediaUrl, warmMedia } from "../lib/tauri";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let game;
  export let mediaBase = "";
  export let running = null;
  export let linux = false;
  export let onToast = () => {};
  export let gallery = false;
  export let onGalleryClose = () => {};

  const LOGO_WIDTH = 480;
  const SHOT_WIDTH = 640;
  const GALLERY_WIDTH = 1600;
  const SHOT_DELAY = 220;
  const TIERS = {
    platinum: "Platinum",
    gold: "Gold",
    silver: "Silver",
    bronze: "Bronze",
    borked: "Borked",
  };

  let logoPath = null;
  let logoUrl = null;
  let shots = [];
  let shotsId = null;
  let shotsTimer = 0;
  let thumbUrls = {};
  let thumbWarm = 0;
  let stopping = false;
  let lightboxOpen = false;
  let galleryIndex = 0;
  let gallerySrc = null;
  let galleryWarm = 0;

  // Las capturas llegan por tandas; se ignoran las del juego anterior.
  onMount(() => {
    let off = null;
    listen("game-shots", (event) => {
      if (event.payload.id !== game.id) return;
      shots = event.payload.shots ?? [];
      if (galleryIndex >= shots.length) galleryIndex = Math.max(0, shots.length - 1);
    }).then((stop) => {
      off = stop;
    });
    const onKey = (event) => {
      if (event.key === "Escape" && gallery && !lightboxOpen) {
        onGalleryClose();
        return;
      }
      if (!lightboxOpen) return;
      if (event.key === "Escape") closeGallery();
      else if (event.key === "ArrowLeft") stepGallery(-1);
      else if (event.key === "ArrowRight") stepGallery(1);
    };
    window.addEventListener("keydown", onKey);
    return () => {
      off?.();
      clearTimeout(shotsTimer);
      window.removeEventListener("keydown", onKey);
    };
  });

  $: if (gallery && game) scheduleShots(game.id);
  $: if (gallery) warmThumbs(shots, mediaBase);
  $: if (game?.art?.logo !== logoPath) loadLogo(game?.art?.logo);
  $: playtime =
    game.playtime_min === 0
      ? "—"
      : game.playtime_min < 60
        ? `${game.playtime_min} min`
        : `${Math.floor(game.playtime_min / 60)} h ${game.playtime_min % 60} min`;
  $: size = game.size_bytes ? `${(game.size_bytes / 1073741824).toFixed(1)} GB` : "—";
  $: isNativeLinux = game.platform === "linux" && !/\.exe$/i.test(game.executable ?? "");
  $: tier = (() => {
    const label = TIERS[game.tier ?? ""];
    if (label) return label;
    if (isNativeLinux) return $t("detail.tierNative");
    return "—";
  })();
  $: isRunning = running?.id === game.id;

  // La galería solo se carga cuando se abre; así navegar por las tarjetas no
  // dispara descargas ni decodifica capturas del juego enfocado.
  function scheduleShots(id) {
    if (!id || id === shotsId) return;
    shotsId = id;
    shots = [];
    lightboxOpen = false;
    galleryWarm++;
    clearTimeout(shotsTimer);
    shotsTimer = setTimeout(() => {
      shotsTimer = 0;
      invoke("game_screenshots", { id }).catch(() => {});
    }, SHOT_DELAY);
  }

  // Cada miniatura se muestra cuando su copia reducida ya está en caché.
  function warmThumbs(list, base) {
    const token = ++thumbWarm;
    for (const path of list) {
      if (thumbUrls[path]) continue;
      warmMedia(path, SHOT_WIDTH).then(() => {
        if (token !== thumbWarm || !gallery) return;
        thumbUrls = { ...thumbUrls, [path]: mediaUrl(base, path, SHOT_WIDTH) };
      });
    }
  }

  // El logo entra cuando su miniatura ya está en caché.
  async function loadLogo(path) {
    logoPath = path;
    logoUrl = null;
    if (!path) return;
    await warmMedia(path, LOGO_WIDTH);
    if (logoPath !== path) return;
    logoUrl = mediaUrl(mediaBase, path, LOGO_WIDTH);
  }

  async function showGallery(index) {
    const path = shots[index];
    const token = ++galleryWarm;
    gallerySrc = null;
    if (!path) return;
    await warmMedia(path, GALLERY_WIDTH);
    if (token !== galleryWarm || !lightboxOpen || galleryIndex !== index) return;
    gallerySrc = mediaUrl(mediaBase, path, GALLERY_WIDTH);
  }

  function openGallery(index) {
    if (!shots[index]) return;
    galleryIndex = index;
    lightboxOpen = true;
    showGallery(index);
  }

  function closeGallery() {
    lightboxOpen = false;
    galleryWarm++;
  }

  function stepGallery(step) {
    if (shots.length < 2) return;
    galleryIndex = (galleryIndex + step + shots.length) % shots.length;
    showGallery(galleryIndex);
  }

  async function stopGame() {
    if (stopping) return;
    stopping = true;
    try {
      await invoke("stop_game");
    } catch (e) {
      onToast(String(e));
    } finally {
      stopping = false;
    }
  }
</script>

<div class="console-side">
  <div class="console-head">
    {#if logoUrl}
      {#key logoUrl}
        <img
          class="console-logo"
          src={logoUrl}
          alt={game.title}
          decoding="async"
          in:fade={{ duration: 450 }}
          out:fade={{ duration: 450 }}
        />
      {/key}
    {:else}
      {#key game.id}
        <h2 class="console-name" in:fade={{ duration: 450 }} out:fade={{ duration: 450 }}>{game.title}</h2>
      {/key}
    {/if}
  </div>

  <div class="console-panel">
    <div class="console-details">
      <div class="console-meta">
        <span>{$t("detail.playtime")} <b>{playtime}</b></span>
        <span>{$t("detail.weight")} <b>{size}</b></span>
        <span>{$t("detail.platform")} <b>{game.platform === "linux" ? "Linux" : "Windows"}</b></span>
        {#if linux}
          <span>{$t("detail.compatibility")} <b>{tier}</b></span>
        {/if}
      </div>

      {#if isRunning && !running.launching}
        <div class="console-actions">
          <button
            class="ghost console-stop"
            aria-label={$t("detail.closeGame")}
            title={$t("detail.closeGameTitle", { values: { name: game.title } })}
            disabled={stopping}
            onclick={stopGame}
          >
            <Icon name="stop" size={16} />
            {$t("detail.closeGame")}
          </button>
        </div>
      {/if}
    </div>
  </div>
</div>

{#if gallery}
  <div
    class="console-gallery"
    role="region"
    aria-label={$t("detail.galleryLabel", { values: { name: game.title } })}
    tabindex="-1"
    in:fly={{ y: 220, duration: 220 }}
    out:fly={{ y: 220, duration: 160 }}
  >
    <div class="console-gallery-head">
      <span>{$t("detail.galleryLabel", { values: { name: game.title } })}</span>
      <button class="console-gallery-close" aria-label={$t("common.close")} onclick={onGalleryClose}>
        <Icon name="chevron" size={16} />
      </button>
    </div>

    <div class="console-gallery-row">
      {#if shots.length}
        {#each shots as shot, index (shot)}
          <button
            class="console-shot-thumb"
            class:active={index === galleryIndex}
            aria-label={$t("detail.openShot", { values: { index: index + 1 } })}
            onclick={() => openGallery(index)}
          >
            {#if thumbUrls[shot]}
              <img
                src={thumbUrls[shot]}
                alt={$t("detail.shotAlt", { values: { name: game.title, current: index + 1, total: shots.length } })}
                decoding="async"
              />
            {:else}
              <span class="console-shot-skeleton"></span>
            {/if}
          </button>
        {/each}
      {:else}
        <div class="console-gallery-empty">{$t("detail.loading")}</div>
      {/if}
    </div>
  </div>
{/if}

{#if lightboxOpen && shots.length}
  <div
    class="gallery"
    role="dialog"
    aria-modal="true"
    aria-label={$t("detail.galleryLabel", { values: { name: game.title } })}
  >
    <button class="gallery-backdrop" aria-label={$t("common.close")} onclick={closeGallery}></button>
    <div class="gallery-frame">
      <button class="gallery-close" aria-label={$t("common.close")} onclick={closeGallery}>
        {#if gallerySrc}
          <img
            class="gallery-image"
            src={gallerySrc}
            alt={$t("detail.shotAlt", { values: { name: game.title, current: galleryIndex + 1, total: shots.length } })}
            decoding="async"
          />
        {/if}
      </button>
      {#if shots.length > 1}
        <button class="gallery-arrow prev" aria-label={$t("detail.previousShot")} onclick={() => stepGallery(-1)}>
          <Icon name="back" size={20} />
        </button>
        <button class="gallery-arrow next" aria-label={$t("detail.nextShot")} onclick={() => stepGallery(1)}>
          <Icon name="next" size={20} />
        </button>
        <div class="gallery-dots">
          {#each shots as shot, index (shot)}
            <button
              class="shots-dot"
              class:active={index === galleryIndex}
              aria-label={$t("detail.goToShot", { values: { index: index + 1 } })}
              onclick={() => { galleryIndex = index; showGallery(index); }}
            ></button>
          {/each}
        </div>
      {/if}
    </div>
  </div>
{/if}
