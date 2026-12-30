<script>
  import { convertFileSrc, invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import Spinner from "./Spinner.svelte";
  import { mediaUrl, warmMedia } from "../lib/tauri";
  import { portal } from "../lib/portal";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";
  import { t } from "../lib/i18n";

  export let gameId = null;
  export let mediaBase = "";
  export let onToast = () => {};
  export let heading = null;
  export let hint = null;
  export let emptyText = null;

  let shots = [];
  let shotsBusy = false;
  let shotToDelete = null;
  let shotPreview = null;
  let loadedFor;
  let loadToken = 0;
  let lazyObserver = null;
  let visibleShots = new Set();
  let loadedShots = new Set();
  let thumbUrls = {};
  let warmToken = 0;

  $: if (gameId !== loadedFor) {
    loadedFor = gameId;
    loadScreenshots();
  }

  $: if (shots.length) warmVisible(shots, visibleShots);

  onMount(() => {
    let unlisten = null;
    listen("screenshot-saved", () => loadScreenshots()).then((stop) => (unlisten = stop));
    return () => unlisten?.();
  });

  onDestroy(() => {
    lazyObserver?.disconnect();
    lazyObserver = null;
  });

  function observeShot(node, path) {
    node.dataset.shotPath = path;
    if (typeof IntersectionObserver === "undefined") {
      visibleShots = new Set(visibleShots).add(path);
      return { destroy() {} };
    }
    if (!lazyObserver) {
      lazyObserver = new IntersectionObserver(
        (entries) => {
          let next = visibleShots;
          let changed = false;
          for (const entry of entries) {
            if (!entry.isIntersecting) continue;
            const shotPath = entry.target.dataset.shotPath;
            if (!shotPath) continue;
            if (!next.has(shotPath)) {
              if (next === visibleShots) next = new Set(visibleShots);
              next.add(shotPath);
              changed = true;
            }
            lazyObserver.unobserve(entry.target);
          }
          if (changed) visibleShots = next;
        },
        { rootMargin: "360px 0px" },
      );
    }
    lazyObserver.observe(node);
    return {
      update(nextPath) {
        node.dataset.shotPath = nextPath;
      },
      destroy() {
        lazyObserver?.unobserve(node);
      },
    };
  }

  function markLoaded(path) {
    if (loadedShots.has(path)) return;
    const next = new Set(loadedShots);
    next.add(path);
    loadedShots = next;
  }

  async function loadScreenshots() {
    const token = ++loadToken;
    shotsBusy = true;
    try {
      const next = await invoke("list_screenshots", { gameId: gameId ?? null });
      if (token !== loadToken) return;
      warmToken++;
      thumbUrls = {};
      loadedShots = new Set();
      shots = Array.isArray(next) ? next : [];
    } catch (error) {
      if (token === loadToken) onToast(String(error));
    } finally {
      if (token === loadToken) shotsBusy = false;
    }
  }

  async function warmVisible(list, visible) {
    const token = ++warmToken;
    for (const shot of list) {
      if (token !== warmToken) return;
      if (!visible.has(shot.path) || thumbUrls[shot.path]) continue;
      const ok = await warmMedia(shot.path, 360);
      if (token !== warmToken) return;
      if (ok) {
        thumbUrls = { ...thumbUrls, [shot.path]: mediaUrl(mediaBase, shot.path, 360) };
      } else {
        markLoaded(shot.path);
      }
    }
  }

  function shotDate(seconds) {
    if (!seconds) return "";
    return new Date(seconds * 1000).toLocaleString();
  }

  async function openFolder() {
    try {
      await invoke("open_screenshot_folder", { id: gameId ?? null });
    } catch (error) {
      onToast(String(error));
    }
  }

  async function confirmDeleteShot() {
    const shot = shotToDelete;
    shotToDelete = null;
    if (!shot) return;
    try {
      await invoke("delete_screenshot", { path: shot.path });
      if (shotPreview?.path === shot.path) shotPreview = null;
      shots = shots.filter((entry) => entry.path !== shot.path);
      onToast($t("settings.screenshotDeleted"));
    } catch (error) {
      onToast(String(error));
    }
  }
</script>

<svelte:window
  onkeydown={(event) => {
    if (event.key !== "Escape" || !shotPreview) return;
    event.stopPropagation();
    shotPreview = null;
  }}
/>

<section class="side-section">
  <h4><Icon name="image" size={16} />{heading ?? $t("settings.screenshotGallery")}</h4>
  {#if hint}
    <p class="side-hint">{hint}</p>
  {/if}
  <div class="side-row" style="margin-top:10px;">
    <button
      class="ghost btn-loading"
      onclick={loadScreenshots}
      disabled={shotsBusy}
      aria-busy={shotsBusy}
    >
      {#if shotsBusy}<Spinner size={14} />{/if}
      {shotsBusy ? $t("settings.screenshotLoading") : $t("settings.screenshotRefresh")}
    </button>
    <button class="ghost" onclick={openFolder}>{$t("settings.screenshotOpenFolder")}</button>
  </div>
  {#if shots.length}
    <div class="shots-grid">
      {#each shots as shot (shot.path)}
        <div class="shot-card">
          <button
            class="shot-thumb"
            type="button"
            use:observeShot={shot.path}
            onclick={() => (shotPreview = shot)}
            title={shot.title}
          >
            {#if visibleShots.has(shot.path) && thumbUrls[shot.path]}
              <img
                src={thumbUrls[shot.path]}
                alt={shot.title}
                decoding="async"
                onload={() => markLoaded(shot.path)}
                onerror={(event) => {
                  event.currentTarget.style.display = "none";
                  markLoaded(shot.path);
                }}
              />
            {/if}
            {#if !loadedShots.has(shot.path)}
              <span class="shot-skeleton" aria-hidden="true"></span>
            {/if}
          </button>
          <div class="shot-meta">
            <strong>{shot.title}</strong>
            <span>{shotDate(shot.createdAt)}</span>
          </div>
          <button
            type="button"
            class="icon-btn shot-folder"
            title={$t("settings.screenshotOpenFolder")}
            aria-label={$t("settings.screenshotOpenFolder")}
            onclick={openFolder}
          >
            <Icon name="folder" size={13} />
          </button>
          <button
            type="button"
            class="icon-btn danger-icon shot-delete"
            title={$t("settings.screenshotDelete")}
            aria-label={$t("settings.screenshotDelete")}
            onclick={() => (shotToDelete = shot)}
          >
            <Icon name="trash" size={13} />
          </button>
        </div>
      {/each}
    </div>
  {:else}
    <p class="side-hint">{emptyText ?? $t("settings.screenshotEmpty")}</p>
  {/if}
</section>

<ConfirmDialog
  open={Boolean(shotToDelete)}
  title={$t("settings.screenshotDeleteTitle")}
  message={$t("settings.screenshotDeleteBody", { values: { name: shotToDelete?.title ?? "" } })}
  confirmLabel={$t("common.delete")}
  onConfirm={confirmDeleteShot}
  onCancel={() => (shotToDelete = null)}
/>

{#if shotPreview}
  <div
    class="modal-backdrop"
    use:portal
    transition:modalBackdrop
    role="presentation"
    onclick={() => (shotPreview = null)}
    data-gamepad-action="back"
    data-gamepad-label={$t("common.close")}
  >
    <div
      class="modal glass shot-preview-modal has-head"
      in:modalPanelIn out:modalPanelOut
      role="dialog"
      aria-modal="true"
      tabindex="-1"
      onclick={(event) => event.stopPropagation()}
      onkeydown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          shotPreview = null;
        }
      }}
    >
      <header class="modal-head">
        <div class="shot-preview-head">
          <strong>{shotPreview.title}</strong>
          <span>{shotDate(shotPreview.createdAt)}</span>
        </div>
        <button
          type="button"
          class="modal-close"
          data-gamepad-skip
          onclick={() => (shotPreview = null)}
          aria-label={$t("common.close")}
          title={$t("common.close")}
        >
          <Icon name="close" size={18} />
        </button>
      </header>
      <div class="modal-body">
        <img src={convertFileSrc(shotPreview.path)} alt={shotPreview.title} />
      </div>
      <div class="side-footer">
        <button class="ghost" onclick={openFolder}>
          <Icon name="folder" size={15} />
          {$t("settings.screenshotOpenFolder")}
        </button>
        <button class="danger2" onclick={() => { shotToDelete = shotPreview; shotPreview = null; }}>
          {$t("common.delete")}
        </button>
      </div>
    </div>
  </div>
{/if}
