<script>
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Icon from "./components/Icon.svelte";

  const overlayWindow = getCurrentWindow();
  const EXIT_MS = 220;
  const DEFAULT_DURATION = 3500;
  let notice = null;
  let seq = 0;
  let hideTimer;
  let exitTimer;

  function iconFor(title) {
    const value = String(title || "").toLowerCase();
    if (value.includes("bater")) return "battery-low";
    if (value.includes("mando") || value.includes("controller")) return "gamepad";
    return "camera";
  }

  function beginHide() {
    if (!notice || notice.leaving) return;
    clearTimeout(exitTimer);
    notice = { ...notice, leaving: true };
    exitTimer = setTimeout(() => {
      notice = null;
      overlayWindow.hide().catch(() => {});
    }, EXIT_MS);
  }

  onMount(() => {
    const pending = listen("overlay-notify", (event) => {
      const payload = event.payload ?? {};
      clearTimeout(hideTimer);
      clearTimeout(exitTimer);
      seq += 1;
      const requested = Number(payload.duration);
      const duration = Math.max(
        1000,
        Math.min(10000, Number.isFinite(requested) && requested > 0 ? requested : DEFAULT_DURATION),
      );
      notice = {
        id: seq,
        title: payload.title || "Captura guardada",
        message: payload.message || "",
        image: payload.image || null,
        style: payload.style || "glass",
        leaving: false,
      };
      hideTimer = setTimeout(beginHide, Math.max(0, duration - EXIT_MS));
    });
    pending.catch(() => {});
    return () => {
      clearTimeout(hideTimer);
      clearTimeout(exitTimer);
      pending.then((unlisten) => unlisten()).catch(() => {});
    };
  });
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<div class="overlay" aria-live="polite">
  {#if notice}
    {#key notice.id}
      <div class="overlay-card style-{notice.style}" class:leaving={notice.leaving}>
        {#if notice.title === "GameMode" && notice.image}
          <img class="overlay-icon-image" src={notice.image} alt="" draggable="false" />
        {:else}
          <div class="overlay-icon"><Icon name={iconFor(notice.title)} size={17} /></div>
        {/if}
        <div class="overlay-copy">
          <strong>{notice.title}</strong>
          {#if notice.message}<span>{notice.message}</span>{/if}
        </div>
        {#if notice.image && notice.title !== "GameMode"}
          <img class="overlay-thumb" src={notice.image} alt="" draggable="false" />
        {/if}
      </div>
    {/key}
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
    -webkit-user-select: none;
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
    animation: overlay-card-in 180ms cubic-bezier(0.2, 0.8, 0.2, 1) both;
    will-change: opacity, transform;
  }

  .overlay-card.leaving {
    animation: overlay-card-out 220ms cubic-bezier(0.4, 0, 1, 1) both;
  }

  @keyframes overlay-card-in {
    from {
      opacity: 0;
      transform: translateY(-10px) scale(0.98);
    }
    to {
      opacity: 1;
      transform: translateY(0) scale(1);
    }
  }

  @keyframes overlay-card-out {
    from {
      opacity: 1;
      transform: translateY(0) scale(1);
    }
    to {
      opacity: 0;
      transform: translateY(-10px) scale(0.98);
    }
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
