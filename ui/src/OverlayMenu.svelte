<script>
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy, onMount, tick } from "svelte";
  import GameOptions from "./components/GameOptions.svelte";
  import { locale, t } from "./lib/i18n";

  let cfg = null;
  let game = null;
  let running = null;
  let mediaBase = "";
  let loading = true;
  let dialogOpen = false;
  let saveTimer = 0;
  let saveBusy = false;
  let saveQueued = false;
  let saveState = "idle";
  let toastMessage = "";
  let toastTimer = 0;

  onMount(() => {
    loadState();
    let stopOpen = null;
    let stopRunning = null;
    listen("overlay-menu-opened", async () => {
      await loadState();
      await tick();
      requestAnimationFrame(syncMenuBlur);
    }).then((stop) => (stopOpen = stop));
    listen("running", (event) => {
      running = event.payload ?? null;
      if (!running) {
        dialogOpen = false;
        clearMenuBlur();
        invoke("hide_overlay_menu").catch(() => {});
      }
    }).then((stop) => (stopRunning = stop));
    return () => {
      stopOpen?.();
      stopRunning?.();
      clearTimeout(saveTimer);
      clearTimeout(toastTimer);
    };
  });

  onDestroy(() => {
    clearTimeout(saveTimer);
    clearTimeout(toastTimer);
  });

  async function loadState() {
    try {
      const state = await invoke("overlay_menu_state");
      cfg = state.cfg ?? null;
      game = state.game ?? null;
      running = state.running ?? null;
      mediaBase = state.media_base ?? "";
      if (cfg?.lang) locale.set(cfg.lang);
      saveState = "idle";
      dialogOpen = Boolean(cfg && game);
    } catch (error) {
      showToast(String(error));
      dialogOpen = false;
    } finally {
      loading = false;
    }
  }

  function showToast(message) {
    toastMessage = message;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toastMessage = ""), 2600);
  }

  function patch(partial) {
    if (!cfg) return;
    cfg = { ...cfg, ...partial };
    saveState = "saving";
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = 0;
      saveNow();
    }, 160);
  }

  async function saveNow() {
    if (!cfg) return;
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = 0;
    }
    if (saveBusy) {
      saveQueued = true;
      return;
    }
    saveBusy = true;
    saveState = "saving";
    const next = cfg;
    try {
      await invoke("set_config", { cfg: next });
      saveState = saveQueued ? "saving" : "saved";
    } catch (error) {
      saveState = "error";
      showToast(String(error));
    } finally {
      saveBusy = false;
      if (saveQueued) {
        saveQueued = false;
        saveNow();
      }
    }
  }

  async function flushPendingSave() {
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = 0;
      await saveNow();
    }
    while (saveBusy) {
      await new Promise((resolve) => setTimeout(resolve, 40));
    }
  }

  function syncMenuBlur() {
    if (!dialogOpen) return;
    const card = document.querySelector(".om-root .options-modal.overlay-mode");
    if (!card) return;
    const rect = card.getBoundingClientRect();
    invoke("overlay_menu_blur", {
      region: {
        x: rect.left,
        y: rect.top,
        width: rect.width,
        height: rect.height,
      },
    }).catch(() => {});
  }

  function clearMenuBlur() {
    invoke("overlay_menu_blur", { region: null }).catch(() => {});
  }

  function closeMenu() {
    dialogOpen = false;
    clearMenuBlur();
    flushPendingSave();
    invoke("hide_overlay_menu").catch(() => {});
  }

  async function captureNow() {
    if (!cfg?.screenshots_enabled || !game) return;
    await flushPendingSave();
    clearMenuBlur();
    try {
      await invoke("overlay_menu_capture");
    } catch (error) {
      showToast(String(error));
    }
  }

  function onKeydown(event) {
    if (event.key !== "Escape") return;
    if (document.querySelector(".shot-preview-modal, .confirm-modal")) return;
    event.preventDefault();
    closeMenu();
  }
</script>

<svelte:window onkeydown={onKeydown} oncontextmenu={(e) => e.preventDefault()} onresize={syncMenuBlur} />

<div class="om-root" role="application" aria-label={$t("overlayMenu.title")}>
  {#if loading}
    <div class="om-state">{$t("overlayMenu.loading")}</div>
  {:else if cfg && game}
    <GameOptions
      {game}
      {mediaBase}
      overlayMode
      overlayCfg={cfg}
      overlaySaveState={saveState}
      opened={dialogOpen}
      onOverlayPatch={patch}
      onOverlayCapture={captureNow}
      onToast={showToast}
      onClose={closeMenu}
    />
  {:else}
    <div class="om-state">
      <p>{$t("overlayMenu.noGame")}</p>
      <button type="button" class="ghost" onclick={loadState}>
        {$t("settings.screenshotRefresh")}
      </button>
    </div>
  {/if}

  {#if toastMessage}
    <div class="om-toast" role="status">{toastMessage}</div>
  {/if}
</div>

<style>
  :global(html),
  :global(body) {
    background: transparent !important;
  }

  .om-root {
    position: fixed;
    inset: 0;
    background: transparent;
    color: var(--text);
    font-family: var(--font);
  }

  .om-root :global(.modal-backdrop) {
    border-radius: 0;
    background: transparent !important;
  }

  .om-root :global(.options-modal.overlay-mode) {
    width: min(920px, 92vw);
    height: min(84vh, 760px);
  }

  .om-root :global(.options-modal.overlay-mode .side-layout) {
    min-height: 0;
  }

  .om-state {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    color: var(--muted);
    font-size: 13px;
  }

  .om-state p {
    margin: 0;
  }

  .om-toast {
    position: fixed;
    left: 50%;
    bottom: 36px;
    transform: translateX(-50%);
    max-width: min(560px, 80vw);
    padding: 10px 16px;
    border-radius: 12px;
    border: 1px solid rgba(255, 255, 255, 0.14);
    background: rgba(11, 18, 29, 0.94);
    box-shadow: 0 14px 40px rgba(0, 0, 0, 0.45);
    color: #f0f6ff;
    font-size: 12px;
    z-index: 200;
  }
</style>
