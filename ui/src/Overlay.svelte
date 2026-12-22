<script>
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { fade } from "svelte/transition";
  import Icon from "./components/Icon.svelte";

  const overlayWindow = getCurrentWindow();
  let notice = null;
  let seq = 0;
  let timer;

  onMount(() => {
    const pending = listen("overlay-notify", (event) => {
      const payload = event.payload ?? {};
      seq += 1;
      notice = {
        id: seq,
        title: payload.title || "Captura guardada",
        message: payload.message || "",
        image: payload.image || null,
        style: payload.style || "glass",
      };
      clearTimeout(timer);
      timer = setTimeout(() => {
        notice = null;
        overlayWindow.hide().catch(() => {});
      }, 3400);
    });
    pending.catch(() => {});
    return () => {
      clearTimeout(timer);
      pending.then((unlisten) => unlisten()).catch(() => {});
    };
  });
</script>

<div class="overlay" aria-live="polite">
  {#if notice}
    <div
      class="overlay-card style-{notice.style}"
      transition:fade={{ duration: 160 }}
    >
      {#if notice.title === "GameMode" && notice.image}
        <img class="overlay-icon-image" src={notice.image} alt="" draggable="false" />
      {:else}
        <div class="overlay-icon"><Icon name="camera" size={17} /></div>
      {/if}
      <div class="overlay-copy">
        <strong>{notice.title}</strong>
        {#if notice.message}<span>{notice.message}</span>{/if}
      </div>
      {#if notice.image && notice.title !== "GameMode"}
        <img class="overlay-thumb" src={notice.image} alt="" draggable="false" />
      {/if}
    </div>
  {/if}
</div>

<style>
  :global(html),
  :global(body),
  :global(#overlay) {
    margin: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: transparent;
  }

  :global(body) {
    font-family: "Segoe UI", "Inter", system-ui, sans-serif;
    color: #f0f0f5;
    user-select: none;
  }

  .overlay {
    height: 100%;
    display: flex;
    align-items: flex-start;
    justify-content: flex-start;
    padding: 6px;
  }

  .overlay-card {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 11px;
    border: none;
    border-radius: 14px;
    background: rgba(18, 20, 28, 0.52);
    -webkit-backdrop-filter: blur(24px) saturate(140%);
    backdrop-filter: blur(24px) saturate(140%);
  }

  .overlay-card.style-solid {
    background: #0c0c10;
    -webkit-backdrop-filter: none;
    backdrop-filter: none;
  }

  .overlay-card.style-outline {
    background: rgba(16, 16, 22, 0.92);
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.3);
  }

  .overlay-icon,
  .overlay-icon-image {
    flex: 0 0 auto;
    width: 32px;
    height: 32px;
    border-radius: 9px;
  }

  .overlay-icon {
    display: grid;
    place-items: center;
    background: rgba(230, 230, 236, 0.14);
    color: #f0f0f5;
  }

  .overlay-icon-image {
    object-fit: cover;
    background: #1a1a22;
  }

  .overlay-copy {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .overlay-copy strong {
    overflow: hidden;
    color: #ffffff;
    font-size: 12.5px;
    line-height: 1.25;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .overlay-copy span {
    overflow: hidden;
    color: #9494a2;
    font-size: 11px;
    line-height: 1.25;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .overlay-thumb {
    flex: 0 0 auto;
    width: 42px;
    height: 42px;
    border-radius: 8px;
    object-fit: cover;
    background: #1a1a22;
  }
</style>
