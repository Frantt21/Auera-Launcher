<script>
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";
  import { focusElement } from "../lib/gamepad";
  import { buttonGlyph } from "../lib/gamepad-labels";
  import { t } from "../lib/i18n";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";

  export let value = "";
  export let caret = 0;
  export let family = "generic";
  export let onInput = () => {};
  export let onClose = () => {};
  export let open = true;

  const ROWS = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
    ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
    ["a", "s", "d", "f", "g", "h", "j", "k", "l", "ñ"],
    ["z", "x", "c", "v", "b", "n", "m", "-", "'", "."],
  ];

  let panel = null;
  let text = value;
  let cursor = Math.max(0, Math.min(caret, value.length));
  let shift = false;

  function emit() {
    onInput(text, cursor);
  }

  function focusFirstKey() {
    tick().then(() => {
      if (open) focusElement(panel?.querySelector(".virtual-keyboard-key"));
    });
  }

  function displayKey(key) {
    return shift && /^[a-zñ]$/.test(key) ? key.toUpperCase() : key;
  }

  function press(key) {
    const char = displayKey(key);
    text = `${text.slice(0, cursor)}${char}${text.slice(cursor)}`;
    cursor += char.length;
    emit();
  }

  export function deleteChar() {
    if (cursor <= 0) return;
    text = `${text.slice(0, cursor - 1)}${text.slice(cursor)}`;
    cursor -= 1;
    emit();
  }

  export function moveCursor(delta) {
    const next = Math.max(0, Math.min(text.length, cursor + delta));
    if (next === cursor) return;
    cursor = next;
    emit();
  }

  export function toggleShift() {
    shift = !shift;
  }

  function clear() {
    text = "";
    cursor = 0;
    emit();
  }

  $: if (open) {
    text = value;
    cursor = Math.max(0, Math.min(caret, value.length));
  }
  $: if (open) focusFirstKey();
</script>

{#if open}
<div
  class="modal-backdrop virtual-keyboard-backdrop"
  onclick={(e) => { if (e.target === e.currentTarget) onClose(); }}
  data-gamepad-action="back"
  data-gamepad-label={$t("common.close")}
  transition:modalBackdrop
>
  <div
    class="virtual-keyboard glass"
    in:modalPanelIn out:modalPanelOut
    role="dialog"
    aria-modal="true"
    aria-label={$t("keyboard.title")}
    tabindex="-1"
    bind:this={panel}
  >
    <div class="virtual-keyboard-head">
      <div class="virtual-keyboard-value" class:empty={!text}>
        {#if text}
          <span class="virtual-keyboard-text">{text.slice(0, cursor)}<span class="virtual-keyboard-caret" aria-hidden="true"></span>{text.slice(cursor)}</span>
        {:else}
          <span class="virtual-keyboard-caret" aria-hidden="true"></span>
          <span>{$t("keyboard.empty")}</span>
        {/if}
      </div>
      <button
        class="virtual-keyboard-shift"
        class:active={shift}
        aria-pressed={shift}
        data-gamepad-label={$t("keyboard.shift")}
        onclick={toggleShift}
      >
        {$t("keyboard.shift")}
      </button>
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
              data-gamepad-label={displayKey(key).toUpperCase()}
            >
              {displayKey(key)}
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
          onclick={deleteChar}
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

    <div class="virtual-keyboard-actions">
      <span>
        <kbd>{buttonGlyph("left_trigger", family)}</kbd>/<kbd>{buttonGlyph("right_trigger", family)}</kbd>
        {$t("keyboard.cursor")}
      </span>
      <span>
        <kbd>{buttonGlyph("west", family)}</kbd>
        {$t("keyboard.deleteChar")}
      </span>
      <span>
        <kbd>{buttonGlyph("left_trigger2", family)}</kbd>
        {$t("keyboard.shift")}
      </span>
    </div>
  </div>
</div>
{/if}
