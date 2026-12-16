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
    <div class="overlay-card" transition:fade={{ duration: 160 }}>
      <div class="overlay-icon"><Icon name="camera" size={20} /></div>
      <div class="overlay-copy">
        <strong>{notice.title}</strong>
        {#if notice.message}<span>{notice.message}</span>{/if}
      </div>
      {#if notice.image}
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
    padding: 8px;
  }

  .overlay-card {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px;
    border: none;
    border-radius: 14px;
    background: rgba(13, 13, 19, 0.92);
    backdrop-filter: blur(18px);
    -webkit-backdrop-filter: blur(18px);
  }

  .overlay-icon {
    flex: 0 0 auto;
    width: 38px;
    height: 38px;
    display: grid;
    place-items: center;
    border-radius: 10px;
    background: rgba(230, 230, 236, 0.14);
    color: #f0f0f5;
  }

  .overlay-copy {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .overlay-copy strong {
    color: #ffffff;
    font-size: 13px;
    line-height: 1.25;
  }

  .overlay-copy span {
    overflow: hidden;
    color: #9494a2;
    font-size: 12px;
    line-height: 1.25;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .overlay-thumb {
    flex: 0 0 auto;
    width: 60px;
    height: 60px;
    border-radius: 8px;
    object-fit: cover;
    background: #1a1a22;
  }
</style>
