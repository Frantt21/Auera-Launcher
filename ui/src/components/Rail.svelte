<script>
  import Icon from "./Icon.svelte";
  import { mediaUrl } from "../lib/tauri";
  import { t } from "../lib/i18n";

  export let view;
  export let onNavigate;
  export let gamepadName = null;
  export let favorites = [];
  export let mediaBase = "";
  export let running = null;
  export let onOpen = () => {};
  export let onHover = () => {};
  export let onContext = () => {};
</script>

<div class="rail glass">
  <button class="ghost" onclick={() => onNavigate("library")} class:active={view === "library"}>
    <Icon name="library" size={20} />
  </button>
  <div class="rail-favorites">
    {#each favorites as game (game.id)}
      <button
        class="rail-fav"
        onclick={() => onOpen(game)}
        onmouseenter={() => onHover(game)}
        onmouseleave={() => onHover(null)}
        oncontextmenu={(e) => { e.preventDefault(); onContext(e, game); }}
        title={game.title}
      >
        {#if game.art.icon}
          <img src={mediaUrl(mediaBase, game.art.icon, 104)} alt={game.title} loading="lazy" />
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
  {#if gamepadName}
    <div title={gamepadName} style="opacity:.8;"><Icon name="gamepad" size={18} /></div>
  {/if}
</div>
