<script>
  import { mediaUrl, glowOf } from "../lib/tauri";
  import { t } from "../lib/i18n";
  import PlatformIcon from "./PlatformIcon.svelte";

  export let game;
  export let mediaBase;
  export let accent = "#e6e6ec";
  export let running = null;

  export let onClick = () => {};
  export let onHover = () => {};
  export let onContext = () => {};
  export let actionLabel = null;

  $: coverUrl = game.art.cover ? mediaUrl(mediaBase, game.art.cover, 336) : null;
  $: glow = /^#[0-9a-f]{6}$/i.test(accent) ? glowOf(accent) : accent;
  $: inGame = running?.id === game.id;
</script>

<div
  class="game-card"
  class:in-game={inGame}
  style={`--glow:${glow};`}
  role="button"
  tabindex="0"
  data-game-id={game.id}
  data-gamepad-label={actionLabel ?? $t("gamepad.open")}
  data-gamepad-context="true"
  onclick={() => onClick(game)}
  onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onClick(game); } }}
  onmouseenter={() => onHover(game)}
  onmouseleave={() => onHover(null)}
  oncontextmenu={(e) => { e.preventDefault(); onContext(e, game); }}
>
  {#if coverUrl}
    <img class="cover" src={coverUrl} alt={game.title} loading="lazy" />
  {:else}
    <div class="cover" style="display:flex;align-items:center;justify-content:center;background:var(--surface-high);">
      <span style="opacity:.5;">{game.title.slice(0,2).toUpperCase()}</span>
    </div>
  {/if}
  <div class="title">
    <span class="title-name">{game.title}</span>
    <span
      class="title-platform"
      title={game.platform === "linux" ? "Linux" : "Windows"}
      aria-label={game.platform === "linux" ? "Linux" : "Windows"}
    >
      <PlatformIcon platform={game.platform} size={12} />
    </span>
  </div>
  {#if game.favorite}
    <span style="position:absolute;top:8px;left:8px;color:#ffd166;">★</span>
  {/if}
  {#if inGame}
    <span class="running-badge"><i class="running-dot"></i>{running.launching ? $t("card.launching") : $t("card.inGame")}</span>
  {/if}
</div>

