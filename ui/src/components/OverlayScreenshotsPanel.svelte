<script>
  import Icon from "./Icon.svelte";
  import ScreenshotGallery from "./ScreenshotGallery.svelte";
  import { t } from "../lib/i18n";

  export let cfg = null;
  export let game = null;
  export let mediaBase = "";
  export let saveState = "idle";
  export let onPatch = () => {};
  export let onCapture = () => {};
  export let onToast = () => {};
</script>

{#if cfg && game}
  <section class="side-section">
    <h4><Icon name="camera" size={16} />{$t("overlayMenu.screenshotsHeading")}</h4>
    <div class="side-row">
      <button
        type="button"
        class="primary"
        disabled={!cfg.screenshots_enabled}
        onclick={onCapture}
      >
        <Icon name="camera" size={15} />
        {$t("overlayMenu.captureNow")}
      </button>
      <span class="shot-hotkey">F10</span>
    </div>
    <p class="side-hint">{$t("overlayMenu.captureHint")}</p>
    <label class="check-row" style="margin-top:12px;">
      <input
        type="checkbox"
        checked={cfg.screenshots_enabled}
        onchange={(event) => onPatch({ screenshots_enabled: event.currentTarget.checked })}
      />
      {$t("settings.screenshotsEnabled")}
    </label>
    <p class="side-hint">{$t("settings.screenshotsHint")}</p>
    <p class="overlay-save-state" data-state={saveState}>
      {#if saveState === "saving"}
        {$t("overlayMenu.saving")}
      {:else if saveState === "saved"}
        {$t("overlayMenu.saved")}
      {:else}
        {$t("overlayMenu.liveHint")}
      {/if}
    </p>
  </section>

  <ScreenshotGallery
    gameId={game.id}
    {mediaBase}
    {onToast}
    emptyText={$t("detail.screenshotEmpty")}
    hint={$t("detail.screenshotsHint")}
  />
{/if}

<style>
  .overlay-save-state {
    margin: 10px 0 0;
    font-size: 11px;
    color: var(--muted);
  }

  .overlay-save-state[data-state="saving"] {
    color: color-mix(in srgb, var(--accent) 70%, white);
  }

  .overlay-save-state[data-state="saved"] {
    color: var(--ok);
  }

  button.primary {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }
</style>
