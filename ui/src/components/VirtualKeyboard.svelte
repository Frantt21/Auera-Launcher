<script>
  import { onMount, tick } from "svelte";
  import Icon from "./Icon.svelte";
  import { focusElement } from "../lib/gamepad";
  import { t } from "../lib/i18n";

  export let value = "";
  export let onInput = () => {};
  export let onClose = () => {};

  const ROWS = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ñ"],
    ["z", "x", "c", "v", "b", "n", "m", "-", "'", "."],
  ];

  let panel = null;

  function press(key) {
    onInput(`${value}${key}`);
  }

  function backspace() {
    onInput(value.slice(0, -1));
  }

  function clear() {
    onInput("");
  }

  onMount(async () => {
    await tick();
    focusElement(panel?.querySelector(".virtual-keyboard-key"));
  });
</script>

<div
  class="modal-backdrop virtual-keyboard-backdrop"
  onclick={(e) => { if (e.target === e.currentTarget) onClose(); }}
  data-gamepad-action="back"
  data-gamepad-label={$t("common.close")}
>
  <div
    class="virtual-keyboard glass"
    role="dialog"
    aria-modal="true"
    aria-label={$t("keyboard.title")}
    tabindex="-1"
    bind:this={panel}
  >
    <div class="virtual-keyboard-head">
      <div class="virtual-keyboard-value" class:empty={!value}>
        {value || $t("keyboard.empty")}
      </div>
      <button class="ghost" onclick={onClose} data-gamepad-label={$t("common.close")}>
        {$t("common.close")}
      </button>
    </div>

    <div class="virtual-keyboard-grid">
      {#each ROWS as row}
        <div class="virtual-keyboard-row">
          {#each row as key}
            <button
              class="virtual-keyboard-key"
              onclick={() => press(key)}
              data-gamepad-label={key.toUpperCase()}
            >
              {key}
            </button>
          {/each}
        </div>
      {/each}
      <div class="virtual-keyboard-row">
        <button
          class="virtual-keyboard-key wide"
          onclick={() => press(" ")}
          data-gamepad-label={$t("keyboard.space")}
        >
          {$t("keyboard.space")}
        </button>
        <button
          class="virtual-keyboard-key"
          aria-label={$t("keyboard.backspace")}
          data-gamepad-label={$t("keyboard.backspace")}
          onclick={backspace}
        >
          <Icon name="back" size={18} />
        </button>
        <button
          class="virtual-keyboard-key"
          data-gamepad-label={$t("keyboard.clear")}
          onclick={clear}
        >
          {$t("keyboard.clear")}
        </button>
      </div>
    </div>
  </div>
</div>
