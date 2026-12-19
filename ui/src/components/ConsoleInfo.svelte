<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { fly } from "svelte/transition";
  import { mediaUrl, warmMedia, warmedMediaUrl, preloadImage, mediaBox, fitBox } from "../lib/tauri";
  import { navLog } from "../lib/navlog";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let game;
  export let mediaBase = "";
  export let linux = false;
  export let gallery = false;
  export let onGalleryClose = () => {};

  const LOGO_WIDTH = 512;
  const LOGO_MAX_W = 360;
  const LOGO_MAX_H = 84;
  const SHOT_WIDTH = 480;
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
  let logoSlot = null;
  let logoWarm = 0;
  let shots = [];
  let shotsId = null;
  let shotsTimer = 0;
  let thumbUrls = {};
  let thumbWarm = 0;
  let lightboxOpen = false;
  let galleryIndex = 0;
  let gallerySrc = null;

  // Las capturas llegan por tandas; se ignoran las del juego anterior.
  onMount(() => {
    let off = null;
    listen("game-shots", (event) => {
      if (event.payload.id !== game.id) return;
      navLog("shots:event", `${game.id} count=${event.payload.shots?.length ?? 0} done=${event.payload.done}`);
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
    const onFocusIn = (event) => {
      if (!lightboxOpen || !gallery) return;
      const target = event.target;
      if (!(target instanceof Element)) return;
      const thumb = target.closest(".console-shot-thumb");
      if (!thumb) return;
      const index = Number(thumb.dataset.index);
      if (!Number.isInteger(index) || index === galleryIndex || !shots[index]) return;
      galleryIndex = index;
      showGallery(index);
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("focusin", onFocusIn);
    return () => {
      off?.();
      clearTimeout(shotsTimer);
      logoWarm++;
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("focusin", onFocusIn);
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
  $: isNativeLinux =
    game.platform === "linux" && !game.prefix && !/\.exe$/i.test(game.executable ?? "");
  $: tier = (() => {
    const label = TIERS[game.tier ?? ""];
    if (label) return label;
    if (isNativeLinux) return $t("detail.tierNative");
    return "—";
  })();

  // La galería solo se carga cuando se abre; así navegar por las tarjetas no
  // dispara descargas ni decodifica capturas del juego enfocado.
  function scheduleShots(id) {
    if (!gallery || !id || id === shotsId) return;
    shotsId = id;
    shots = [];
    lightboxOpen = false;
    clearTimeout(shotsTimer);
    navLog("shots:schedule", `${id} ${SHOT_DELAY}ms`);
    shotsTimer = setTimeout(() => {
      shotsTimer = 0;
      navLog("shots:invoke", id);
      invoke("game_screenshots", { id }).catch(() => {});
    }, SHOT_DELAY);
  }

  // Las miniaturas se preparan de una en una: abrir la galería no debe lanzar
  // todas las decodificaciones a la vez y bloquear la interfaz.
  async function warmThumbs(list, base) {
    if (!gallery) return;
    const token = ++thumbWarm;
    navLog("thumbs:warm", `count=${list.length}`);
    for (const path of list) {
      if (thumbUrls[path]) continue;
      const started = performance.now();
      await warmMedia(path, SHOT_WIDTH);
      if (token !== thumbWarm || !gallery) return;
      navLog("thumb:ready", `${(performance.now() - started).toFixed(0)}ms ${path.split("/").pop()}`);
      thumbUrls = { ...thumbUrls, [path]: mediaUrl(base, path, SHOT_WIDTH) };
    }
  }

  function loadLogo(path) {
    logoPath = path;
    logoUrl = null;
    logoSlot = fitBox(mediaBox(path, LOGO_WIDTH), LOGO_MAX_W, LOGO_MAX_H);
    const token = ++logoWarm;
    if (!path) return;
    const started = performance.now();
    const cached = warmedMediaUrl(mediaBase, path, LOGO_WIDTH);
    navLog("logo:load", path.split("/").pop());
    (cached ? Promise.resolve() : warmMedia(path, LOGO_WIDTH))
      .then(() => {
        if (token !== logoWarm) return;
        const url = cached ?? mediaUrl(mediaBase, path, LOGO_WIDTH);
        logoUrl = url;
        return preloadImage(url, `${path}|${LOGO_WIDTH}`).then((box) => {
          if (token !== logoWarm) return;
          if (!box.ok) {
            logoUrl = null;
            return;
          }
          logoSlot = fitBox(box, LOGO_MAX_W, LOGO_MAX_H) ?? logoSlot;
          navLog("logo:ready", `${(performance.now() - started).toFixed(0)}ms ${path.split("/").pop()}`);
        });
      })
      .catch(() => {});
  }

  function showGallery(index) {
    const path = shots[index];
    if (!path) {
      gallerySrc = null;
      return;
    }
    navLog("lightbox:load", `${index + 1}/${shots.length} ${path.split("/").pop()}`);
    gallerySrc = mediaUrl(mediaBase, path);
  }

  function openGallery(index) {
    if (!shots[index]) return;
    navLog("lightbox:open", `${index + 1}/${shots.length}`);
    galleryIndex = index;
    lightboxOpen = true;
    showGallery(index);
  }

  function closeGallery() {
    navLog("lightbox:close");
    lightboxOpen = false;
  }

  function closeGalleryAndCarousel() {
    closeGallery();
    onGalleryClose();
  }

  function stepGallery(step) {
    if (shots.length < 2) return;
    galleryIndex = (galleryIndex + step + shots.length) % shots.length;
    showGallery(galleryIndex);
  }

</script>

<div class="console-side">
  {#key game.id}
    <div class="console-head" in:fly={{ y: 16, duration: 450 }}>
      {#if logoUrl || game.art?.logo}
        <span
          class="console-logo-slot"
          style={logoSlot ? `width:${logoSlot.width}px;height:${logoSlot.height}px;` : undefined}
        >
          {#if logoUrl}
            <img class="console-logo" src={logoUrl} alt={game.title} decoding="async" draggable="false" />
          {:else}
            <span class="console-logo-placeholder" aria-hidden="true"></span>
          {/if}
        </span>
      {:else}
        <h2 class="console-name">{game.title}</h2>
      {/if}
    </div>

    <div class="console-panel" in:fly={{ y: 14, duration: 450 }}>
      <div class="console-details">
        <div class="console-meta">
          <span>{$t("detail.playtime")} <b>{playtime}</b></span>
          <span>{$t("detail.weight")} <b>{size}</b></span>
          <span>{$t("detail.platform")} <b>{game.platform === "linux" ? "Linux" : "Windows"}</b></span>
          {#if linux}
            <span>{$t("detail.compatibility")} <b>{tier}</b></span>
          {/if}
        </div>

      </div>
    </div>
  {/key}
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
            data-index={index}
            aria-label={$t("detail.openShot", { values: { index: index + 1 } })}
            onclick={() => openGallery(index)}
          >
            {#if thumbUrls[shot]}
              <img
                src={thumbUrls[shot]}
                alt={$t("detail.shotAlt", { values: { name: game.title, current: index + 1, total: shots.length } })}
                loading="lazy"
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
    <button class="gallery-backdrop" aria-label={$t("common.close")} onclick={closeGalleryAndCarousel}></button>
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
