<script>
  import GamepadKey from "./GamepadKey.svelte";

  export let info = null;
  export let items = [];
  export let detail = false;

  $: visible = Boolean(info?.name) && items.length > 0;
</script>

{#if visible}
  <div class="gamepad-hints" class:in-detail={detail} aria-hidden="true">
    {#each items as item (item.action)}
      <span class="gamepad-hint">
        <GamepadKey button={item.button} family={info.family} size={28} />
        <span>{item.label}</span>
      </span>
    {/each}
  </div>
{/if}
