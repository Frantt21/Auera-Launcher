<script>
  import { onDestroy } from "svelte";
  import GameCard from "./GameCard.svelte";
  import { t } from "../lib/i18n";

  export let games = [];
  export let mediaBase = "";
  export let running = null;
  export let accentFor = () => "#e6e6ec";
  export let onSelect = () => {};
  export let onHover = () => {};
  export let onContext = () => {};
  export let query = "";
  export let filtersActive = false;
  export let onClearFilters = () => {};
  // Carpetas del usuario: con una activa solo se ven sus juegos.
  export let folders = [];
  export let activeFolder = null;
  // En modo consola la tarjeta lanza el juego en vez de abrir la ficha.
  export let console = false;
  export let onReorder = () => {};

  const SCOPE = "library";
  let dragId = null;
  let overId = null;
  let overAfter = false;
  let pointerDrag = null;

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
    drag.ghost.style.transform = `translate(${event.clientX - drag.offsetX}px, ${event.clientY - drag.offsetY}px) scale(1.03)`;
  }

  function startDrag(game, event) {
    if (console || pointerDrag || event.button !== 0 || !event.isPrimary) return;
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
    overAfter = event.clientX > rect.left + rect.width / 2;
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

  $: filtered = games.filter((g) =>
    g.title.toLowerCase().includes(query.toLowerCase())
  );
  $: activeName = folders.find((folder) => folder.id === activeFolder)?.name ?? "";
  $: empty = activeFolder ? $t("folders.empty", { values: { name: activeName } }) : filtersActive ? $t("library.noMatches") : $t("library.empty");
</script>

<div class="scroll" style={`height:103.5%;padding:8px ${console ? "26px" : "20px"} 30px ${console ? "26px" : "20px"};`}>
  <div class="card-grid" data-reorder-scope={SCOPE}>
    {#each filtered as game (game.id)}
      <GameCard
        {game}
        {mediaBase}
        accent={accentFor(game)}
        {running}
        onClick={onSelect}
        {onHover}
        {onContext}
        actionLabel={console ? $t("detail.play") : null}
        dragging={dragId === game.id}
        dropTarget={overId === game.id}
        dropAfter={overAfter}
        onPointerDown={(event) => startDrag(game, event)}
      />
    {/each}
  </div>
  {#if filtered.length === 0}
    <div class="library-empty">
      <span>{empty}</span>
      {#if filtersActive && !activeFolder}
        <button class="ghost" onclick={onClearFilters}>{$t("library.clearFilters")}</button>
      {/if}
    </div>
  {/if}
</div>
