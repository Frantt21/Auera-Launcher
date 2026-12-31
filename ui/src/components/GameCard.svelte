<script>
  import { mediaUrl, glowOf } from "../lib/tauri";
  import { navLog } from "../lib/navlog";
  import { t } from "../lib/i18n";
  import SourceIcon from "./SourceIcon.svelte";
  import Icon from "./Icon.svelte";

  export let game;
  export let mediaBase;
  export let accent = "#e6e6ec";
  export let running = null;

  export let onClick = () => {};
  export let onHover = () => {};
  export let onContext = () => {};
  export let actionLabel = null;
  export let dragging = false;
  export let dropTarget = false;
  export let dropAfter = false;
  export let onPointerDown = () => {};

  $: coverUrl = game.art.cover ? mediaUrl(mediaBase, game.art.cover, 336) : null;
  $: glow = /^#[0-9a-f]{6}$/i.test(accent) ? glowOf(accent) : accent;
  $: inGame = running?.id === game.id;
  $: dimmed = Boolean(running) && !inGame;
  $: playtime = game.playtime_min < 60
    ? `${game.playtime_min} min`
    : `${Math.floor(game.playtime_min / 60)} h ${game.playtime_min % 60} min`;
  $: isEmulation = game.source === "emulation";
  $: consoleLabel = game.console
    || (game.emulator === "pcsx2" ? "PS2" : game.emulator === "dolphin" ? "Dolphin" : null);
</script>

<div
  class="game-card"
  class:in-game={inGame}
  class:dimmed
  class:dragging
  class:drop-target={dropTarget}
  class:drop-after={dropAfter}
  style={`--glow:${glow};`}
  role="button"
  tabindex="0"
  data-game-id={game.id}
  data-gamepad-label={actionLabel ?? $t("gamepad.open")}
  data-gamepad-context="true"
  onpointerdown={(event) => onPointerDown(event)}
  onclick={() => onClick(game)}
  onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onClick(game); } }}
  onmouseenter={() => onHover(game)}
  onmouseleave={() => onHover(null)}
  oncontextmenu={(e) => { e.preventDefault(); onContext(e, game); }}
>
  {#if coverUrl}
    <img
      class="cover"
      src={coverUrl}
      alt={game.title}
      decoding="async"
      draggable="false"
      onload={() => navLog("cover:load", game.id)}
      onerror={() => navLog("cover:error", game.id)}
    />
  {:else}
    <div class="cover" style="display:flex;align-items:center;justify-content:center;background:var(--surface-high);">
      <span style="opacity:.5;">{game.title.slice(0,2).toUpperCase()}</span>
    </div>
  {/if}
  {#if isEmulation && consoleLabel}
    <span class="card-console" aria-hidden="true">{consoleLabel}</span>
  {/if}
  <div class="card-stats" aria-hidden="true">
    <span class="card-playtime"><Icon name="clock" size={11} />{playtime}</span>
    {#if game.favorite}
      <span class="card-favorite">★</span>
    {/if}
  </div>
  <div class="title">
    <span class="title-name">{game.title}</span>
    <span class="title-platform">
      <SourceIcon source={game.source} size={12} />
    </span>
  </div>
</div>

