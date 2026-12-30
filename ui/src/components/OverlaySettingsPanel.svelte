<script>
  import Dropdown from "./Dropdown.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "../lib/i18n";

  export let cfg = null;
  export let saveState = "idle";
  export let onPatch = () => {};

  $: overlayStyleOptions = [
    { value: "glass", label: $t("settings.overlayStyleGlass") },
    { value: "solid", label: $t("settings.overlayStyleSolid") },
    { value: "outline", label: $t("settings.overlayStyleOutline") },
    { value: "minimal", label: $t("settings.overlayStyleMinimal") },
  ];
  $: overlayToastStyleOptions = [
    { value: "glass", label: $t("settings.overlayStyleGlass") },
    { value: "solid", label: $t("settings.overlayStyleSolid") },
    { value: "outline", label: $t("settings.overlayStyleOutline") },
  ];
  $: overlayLayoutOptions = [
    { value: "default", label: $t("settings.overlayLayoutDefault") },
    { value: "row", label: $t("settings.overlayLayoutRow") },
    { value: "column", label: $t("settings.overlayLayoutColumn") },
  ];
  $: positionOptions = [
    { value: "top_left", label: $t("settings.overlayPositionTopLeft") },
    { value: "top_center", label: $t("settings.overlayPositionTopCenter") },
    { value: "top_right", label: $t("settings.overlayPositionTopRight") },
    { value: "middle_left", label: $t("settings.overlayPositionMiddleLeft") },
    { value: "center", label: $t("settings.overlayPositionCenter") },
    { value: "middle_right", label: $t("settings.overlayPositionMiddleRight") },
    { value: "bottom_left", label: $t("settings.overlayPositionBottomLeft") },
    { value: "bottom_center", label: $t("settings.overlayPositionBottomCenter") },
    { value: "bottom_right", label: $t("settings.overlayPositionBottomRight") },
  ];
</script>

{#if cfg}
  <section class="side-section">
    <h4><Icon name="monitor" size={16} />{$t("overlayMenu.nativeOverlay")}</h4>
    <label class="check-row">
      <input
        type="checkbox"
        checked={cfg.vulkan_overlay}
        onchange={(event) => onPatch({ vulkan_overlay: event.currentTarget.checked })}
      />
      {$t("overlayMenu.nativeOverlay")}
    </label>
    <p class="side-hint">{$t("settings.vulkanOverlayHint")}</p>
    {#if !cfg.vulkan_overlay}
      <p class="side-hint overlay-warning">{$t("overlayMenu.nativeDisabled")}</p>
    {/if}
  </section>

  <section class="side-section">
    <h4><Icon name="gauge" size={16} />{$t("settings.overlayHud")}</h4>
    <label class="check-row">
      <input
        type="checkbox"
        checked={cfg.overlay_fps}
        onchange={(event) => onPatch({ overlay_fps: event.currentTarget.checked })}
      />
      {$t("settings.overlayFps")}
    </label>
    <p class="side-hint">{$t("settings.overlayFpsHint")}</p>
    <label class="check-row" style="margin-top:10px;">
      <input
        type="checkbox"
        checked={cfg.overlay_resources}
        onchange={(event) => onPatch({ overlay_resources: event.currentTarget.checked })}
      />
      {$t("settings.overlayResources")}
    </label>
    <p class="side-hint">{$t("settings.overlayResourcesHint")}</p>

    <div class="settings-field" style="margin-top:14px;">
      <span>{$t("settings.overlayStyle")}</span>
      <div class="hud-style-grid" role="group" aria-label={$t("settings.overlayStyle")}>
        {#each overlayStyleOptions as option}
          <button
            type="button"
            class="hud-style-card"
            class:active={(cfg.overlay_style ?? "glass") === option.value}
            aria-pressed={(cfg.overlay_style ?? "glass") === option.value}
            onclick={() => onPatch({ overlay_style: option.value })}
          >
            <span class="hud-style-preview" data-style={option.value}>
              <span class="hud-preview-box">
                <span class="hud-preview-fps">FPS 144</span>
                <span class="hud-preview-res">CPU 37% · RAM 2.0 GB</span>
              </span>
            </span>
            <span class="hud-style-name">{option.label}</span>
            <span class="hud-style-check" aria-hidden="true">
              <Icon name="check" size={12} />
            </span>
          </button>
        {/each}
      </div>
    </div>
    <p class="side-hint">{$t("settings.overlayStyleHint")}</p>

    <label class="settings-field" style="margin-top:14px;">
      <span>{$t("settings.overlayLayout")}</span>
      <Dropdown
        value={cfg.overlay_layout ?? "default"}
        options={overlayLayoutOptions}
        onChange={(value) => onPatch({ overlay_layout: value })}
      />
    </label>
    <p class="side-hint">{$t("settings.overlayLayoutHint")}</p>
  </section>

  <section class="side-section">
    <h4><Icon name="sparkles" size={16} />{$t("overlayMenu.notificationsHeading")}</h4>
    <div class="settings-field">
      <span>{$t("settings.overlayToastStyle")}</span>
      <div class="hud-style-grid" role="group" aria-label={$t("settings.overlayToastStyle")}>
        {#each overlayToastStyleOptions as option}
          <button
            type="button"
            class="hud-style-card"
            class:active={(cfg.overlay_toast_style ?? "glass") === option.value}
            aria-pressed={(cfg.overlay_toast_style ?? "glass") === option.value}
            onclick={() => onPatch({ overlay_toast_style: option.value })}
          >
            <span class="hud-style-preview" data-style={option.value}>
              <span class="hud-preview-box">
                <span class="hud-preview-fps">{$t("settings.overlayToastPreviewTitle")}</span>
                <span class="hud-preview-res">F10 · PNG</span>
              </span>
            </span>
            <span class="hud-style-name">{option.label}</span>
            <span class="hud-style-check" aria-hidden="true">
              <Icon name="check" size={12} />
            </span>
          </button>
        {/each}
      </div>
    </div>
    <p class="side-hint">{$t("settings.overlayToastStyleHint")}</p>

    <div class="settings-field" style="margin-top:14px;">
      <span>
        {$t("settings.overlayToastDuration")} · {((cfg.overlay_toast_duration_ms ?? 3500) / 1000).toFixed(1)} s
      </span>
      <input
        class="settings-range"
        type="range"
        min="1000"
        max="10000"
        step="250"
        value={cfg.overlay_toast_duration_ms ?? 3500}
        oninput={(event) => onPatch({
          overlay_toast_duration_ms: Number(event.currentTarget.value),
        })}
      />
    </div>
    <p class="side-hint">{$t("settings.overlayToastDurationHint")}</p>

    <div class="settings-grid">
      <label class="settings-field">
        <span>{$t("settings.overlayToastPosition")}</span>
        <Dropdown
          value={cfg.overlay_toast_position ?? "top_left"}
          options={positionOptions}
          onChange={(value) => onPatch({ overlay_toast_position: value })}
        />
      </label>
      <label class="settings-field">
        <span>{$t("settings.overlayHudPosition")}</span>
        <Dropdown
          value={cfg.overlay_hud_position ?? "top_left"}
          options={positionOptions}
          onChange={(value) => onPatch({ overlay_hud_position: value })}
        />
      </label>
    </div>
    <p class="side-hint">{$t("settings.overlayPositionHint")}</p>
  </section>

  <p class="overlay-save-state" data-state={saveState}>
    {#if saveState === "saving"}
      {$t("overlayMenu.saving")}
    {:else if saveState === "saved"}
      {$t("overlayMenu.saved")}
    {:else}
      {$t("overlayMenu.liveHint")}
    {/if}
  </p>
{/if}

<style>
  .overlay-warning {
    color: #e6b25e;
  }

  .overlay-save-state {
    margin: 0;
    font-size: 11px;
    color: var(--muted);
  }

  .overlay-save-state[data-state="saving"] {
    color: color-mix(in srgb, var(--accent) 70%, white);
  }

  .overlay-save-state[data-state="saved"] {
    color: var(--ok);
  }
</style>
