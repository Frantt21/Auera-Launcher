<script>
  import Icon from "./Icon.svelte";
  import Spinner from "./Spinner.svelte";
  import { portal } from "../lib/portal";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";
  import { t } from "../lib/i18n";

  export let open = false;
  export let title = "";
  export let message = "";
  export let confirmLabel = "";
  export let cancelLabel = "";
  export let danger = true;
  export let busy = false;
  export let onConfirm = () => {};
  export let onCancel = () => {};

  function cancel() {
    if (busy) return;
    onCancel();
  }
</script>

{#if open}
  <div
    class="modal-backdrop"
    use:portal
    transition:modalBackdrop
    role="presentation"
    onclick={cancel}
    data-gamepad-action="back"
    data-gamepad-label={cancelLabel || $t("common.cancel")}
  >
    <div
      class="modal glass confirm-modal"
      in:modalPanelIn out:modalPanelOut
      role="dialog"
      aria-modal="true"
      aria-labelledby="confirm-title"
      tabindex="-1"
      onclick={(event) => event.stopPropagation()}
      onkeydown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          cancel();
        }
      }}
    >
      <div class="confirm-head">
        <span class="confirm-icon" class:danger>
          <Icon name={danger ? "trash" : "info"} size={20} />
        </span>
        <h3 id="confirm-title">{title}</h3>
      </div>
      {#if message}
        <p class="confirm-message">{message}</p>
      {/if}
      <div class="side-footer">
        <button type="button" class="ghost" disabled={busy} onclick={cancel}>
          {cancelLabel || $t("common.cancel")}
        </button>
        <button
          type="button"
          class={danger ? "danger2 btn-loading" : "primary btn-loading"}
          disabled={busy}
          aria-busy={busy}
          onclick={onConfirm}
        >
          {#if busy}<Spinner size={14} />{/if}
          {confirmLabel || $t("common.confirm")}
        </button>
      </div>
    </div>
  </div>
{/if}
