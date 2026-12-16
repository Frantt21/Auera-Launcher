<script>
  import { onDestroy } from "svelte";
  import appIcon from "../assets/app-icon.svg";
  import { mediaUrl } from "../lib/tauri";
  import { t } from "../lib/i18n";

  export let view;
  export let selectedId = null;
  export let onNavigate;
  export let favorites = [];
  export let mediaBase = "";
  export let running = null;
  export let onOpen = () => {};
  export let onHover = () => {};
  export let onContext = () => {};
  export let onReorder = () => {};

  const SCOPE = "rail";
  let dragId = null;
  let overId = null;
  let overAfter = false;
  let pointerDrag = null;

  $: selectedIsFavorite =
    !!selectedId && favorites.some((game) => game.id === selectedId);

  function itemAt(x, y) {
    const hit = document.elementFromPoint(x, y);
    const item = hit?.closest?.("[data-game-id]");
    const scope = item?.closest?.("[data-reorder-scope]");
    return scope?.dataset.reorderScope === SCOPE ? item : null;
  }

  function swallowNextClick() {
    const stop = (event) => {
      event.preventDefault();
      event.stopPropagation();
    };
    document.addEventListener("click", stop, { capture: true, once: true });
    setTimeout(() => document.removeEventListener("click", stop, true), 100);
  }

  function positionGhost(event) {
    const drag = pointerDrag;
    if (!drag?.ghost) return;
    drag.ghost.style.transform = `translate(${event.clientX - drag.offsetX}px, ${event.clientY - drag.offsetY}px) scale(1.08)`;
  }

  function startDrag(game, event) {
    if (pointerDrag || event.button !== 0 || !event.isPrimary) return;
    const el = event.currentTarget;
    const rect = el.getBoundingClientRect();
    try {
      el.setPointerCapture(event.pointerId);
    } catch {}
    pointerDrag = {
      gameId: game.id,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      offsetX: event.clientX - rect.left,
      offsetY: event.clientY - rect.top,
      el,
      ghost: null,
      active: false,
      width: rect.width,
      height: rect.height,
    };
    window.addEventListener("pointermove", moveDrag, { passive: false });
    window.addEventListener("pointerup", endDrag);
    window.addEventListener("pointercancel", cancelDrag);
    window.addEventListener("blur", cancelDrag);
  }

  function activateDrag() {
    const drag = pointerDrag;
    if (!drag) return;
    drag.active = true;
    dragId = drag.gameId;
    document.body.classList.add("reorder-dragging");
    const ghost = drag.el.cloneNode(true);
    ghost.classList.add("drag-ghost");
    ghost.classList.remove("dragging", "drop-target", "drop-after", "gp-focus");
    ghost.removeAttribute("data-game-id");
    ghost.removeAttribute("tabindex");
    ghost.setAttribute("aria-hidden", "true");
    ghost.style.width = `${drag.width}px`;
    ghost.style.height = `${drag.height}px`;
    document.body.appendChild(ghost);
    drag.ghost = ghost;
    positionGhost({ clientX: drag.startX, clientY: drag.startY });
  }

  function updateTarget(event) {
    const drag = pointerDrag;
    if (!drag) return;
    const item = itemAt(event.clientX, event.clientY);
    if (!item || item.dataset.gameId === drag.gameId) {
      overId = null;
      return;
    }
    const rect = item.getBoundingClientRect();
    overId = item.dataset.gameId;
    overAfter = event.clientY > rect.top + rect.height / 2;
  }

  function moveDrag(event) {
    const drag = pointerDrag;
    if (!drag || event.pointerId !== drag.pointerId) return;
    if (!drag.active) {
      if (Math.hypot(event.clientX - drag.startX, event.clientY - drag.startY) < 6) return;
      activateDrag();
    }
    event.preventDefault();
    positionGhost(event);
    updateTarget(event);
  }

  function endDrag(event) {
    const drag = pointerDrag;
    if (!drag || event.pointerId !== drag.pointerId) return;
    if (drag.active) {
      event.preventDefault();
      if (overId) onReorder(drag.gameId, overId, overAfter);
      swallowNextClick();
    }
    cleanupDrag();
  }

  function cancelDrag() {
    cleanupDrag();
  }

  function cleanupDrag() {
    const drag = pointerDrag;
    if (!drag) return;
    window.removeEventListener("pointermove", moveDrag);
    window.removeEventListener("pointerup", endDrag);
    window.removeEventListener("pointercancel", cancelDrag);
    window.removeEventListener("blur", cancelDrag);
    try {
      drag.el.releasePointerCapture(drag.pointerId);
    } catch {}
    drag.ghost?.remove();
    document.body.classList.remove("reorder-dragging");
    pointerDrag = null;
    dragId = null;
    overId = null;
    overAfter = false;
  }

  onDestroy(cleanupDrag);

  function open(game) {
    onOpen(game);
  }
</script>

<div class="rail glass">
  <button
    class="rail-home"
    onclick={() => onNavigate("library")}
    class:active={view === "library" || (view === "detail" && !selectedIsFavorite)}
    title={$t("rail.home")}
    aria-label={$t("rail.home")}
  >
    <img src={appIcon} alt="" draggable="false" />
  </button>
  <div class="rail-favorites" data-reorder-scope={SCOPE}>
    {#each favorites as game (game.id)}
      <button
        class="rail-fav"
        class:active={view === "detail" && selectedId === game.id}
        class:dragging={dragId === game.id}
        class:drop-target={overId === game.id}
        class:drop-after={overAfter}
        onclick={() => open(game)}
        onmouseenter={() => onHover(game)}
        onmouseleave={() => onHover(null)}
        oncontextmenu={(e) => { e.preventDefault(); onContext(e, game); }}
        onpointerdown={(event) => startDrag(game, event)}
        data-game-id={game.id}
        data-gamepad-label={$t("gamepad.open")}
        data-gamepad-context="true"
        title={game.title}
      >
        {#if game.art.icon}
          <img src={mediaUrl(mediaBase, game.art.icon, 104)} alt={game.title} loading="lazy" draggable="false" />
        {:else}
          <span>{game.title.slice(0, 2).toUpperCase()}</span>
        {/if}
      </button>
    {/each}
  </div>
  {#if running}
    <button
      class="rail-running"
      class:launching={running.launching}
      onclick={() => onOpen(running)}
      title={running.launching
        ? $t("rail.launchingTitle", { values: { name: running.title } })
        : $t("rail.inGameTitle", { values: { name: running.title } })}
    >
      {#if running.art?.icon}
        <img src={mediaUrl(mediaBase, running.art.icon, 104)} alt={running.title} loading="lazy" />
      {:else}
        <i class="running-dot"></i>
      {/if}
    </button>
  {/if}
</div>
