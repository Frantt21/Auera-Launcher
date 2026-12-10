<script>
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

  $: filtered = games.filter((g) =>
    g.title.toLowerCase().includes(query.toLowerCase())
  );
  $: activeName = folders.find((folder) => folder.id === activeFolder)?.name ?? "";
  $: empty = activeFolder ? $t("folders.empty", { values: { name: activeName } }) : filtersActive ? $t("library.noMatches") : $t("library.empty");
</script>

<div class="scroll" style={`height:103.5%;padding:8px ${console ? "26px" : "20px"} 30px ${console ? "26px" : "20px"};`}>
  <div class="card-grid">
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
