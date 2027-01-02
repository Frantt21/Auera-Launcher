<script>
  import Icon from "./Icon.svelte";
  import Spinner from "./Spinner.svelte";
  import { portal } from "../lib/portal";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";
  import { t } from "../lib/i18n";

  export let open = false;
  export let items = [];
  export let adding = "";
  export let onAdd = () => {};
  export let onClose = () => {};

  function close() {
    if (adding) return;
    onClose();
  }
</script>

{#if open}
  <div
    class="modal-backdrop"
    use:portal
    transition:modalBackdrop
    role="presentation"
    onclick={close}
    data-gamepad-action="back"
    data-gamepad-label={$t("common.close")}
  >
    <div
      class="modal glass ignored-modal has-head"
      in:modalPanelIn
      out:modalPanelOut
      role="dialog"
      aria-modal="true"
      aria-labelledby="ignored-scan-title"
      tabindex="-1"
      onclick={(event) => event.stopPropagation()}
      onkeydown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          close();
        }
      }}
    >
      <header class="modal-head">
        <div class="ignored-heading">
          <span class="ignored-icon"><Icon name="info" size={18} /></span>
          <div>
            <h3 id="ignored-scan-title">{$t("ignoredScan.title")}</h3>
            <p>{$t("ignoredScan.hint")}</p>
          </div>
        </div>
        <button
          type="button"
          class="modal-close"
          data-gamepad-skip
          onclick={close}
          aria-label={$t("common.close")}
          title={$t("common.close")}
        >
          <Icon name="close" size={18} />
        </button>
      </header>
      <div class="modal-body">
        <ul class="ignored-list">
          {#each items as item (item.executable)}
            <li class="ignored-item">
              <div class="ignored-info">
                <div class="ignored-title-row">
                  <strong>{item.title}</strong>
                  <span class="ignored-reason">{$t(`ignoredScan.reasons.${item.reason}`)}</span>
                </div>
                <code class="ignored-path" title={item.executable}>{item.executable}</code>
              </div>
              <button
                type="button"
                class="ghost ignored-add"
                disabled={Boolean(adding)}
                aria-busy={adding === item.executable}
                onclick={() => onAdd(item)}
              >
                {#if adding === item.executable}<Spinner size={13} />{/if}
                {$t("ignoredScan.add")}
              </button>
            </li>
          {/each}
        </ul>
      </div>
      <div class="side-footer">
        <button type="button" class="ghost" disabled={Boolean(adding)} onclick={close}>
          {$t("common.close")}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .ignored-modal {
    width: min(760px, 94vw);
  }

  .ignored-heading {
    display: flex;
    align-items: flex-start;
    gap: 12px;
  }

  .ignored-heading h3 {
    margin: 0;
    font-size: 17px;
  }

  .ignored-heading p {
    margin: 4px 0 0;
    color: var(--muted);
    font-size: 13px;
    line-height: 1.45;
  }

  .ignored-icon {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 11px;
    background: rgba(255, 255, 255, 0.09);
    color: var(--text);
  }

  .ignored-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .ignored-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 12px 14px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.045);
  }

  .ignored-info {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .ignored-title-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }

  .ignored-title-row strong {
    font-size: 14px;
  }

  .ignored-reason {
    padding: 2px 8px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--muted);
    font-size: 11px;
    white-space: nowrap;
  }

  .ignored-path {
    display: block;
    overflow: hidden;
    color: var(--muted);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ignored-add {
    flex: 0 0 auto;
  }
</style>
