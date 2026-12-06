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

  $: filtered = games.filter((g) =>
    g.title.toLowerCase().includes(query.toLowerCase())
  );
</script>

<div class="scroll" style="height:103.5%;padding:8px 20px 30px 20px;">
  <div class="card-grid">
    {#each filtered as game (game.id)}
      <GameCard {game} {mediaBase} accent={accentFor(game)} running={running} onClick={onSelect} {onHover} {onContext} />
    {/each}
  </div>
  {#if filtered.length === 0}
    <div class="library-empty">
      <span>{filtersActive ? $t("library.noMatches") : $t("library.empty")}</span>
      {#if filtersActive}
        <button class="ghost" onclick={onClearFilters}>{$t("library.clearFilters")}</button>
      {/if}
    </div>
  {/if}
</div>
