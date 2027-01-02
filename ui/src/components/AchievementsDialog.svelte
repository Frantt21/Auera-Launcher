<script>
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { locale, t } from "../lib/i18n";
  import Icon from "./Icon.svelte";
  import Spinner from "./Spinner.svelte";
  import { modalBackdrop, modalPanelIn, modalPanelOut } from "../lib/transitions";

  export let game;
  export let onClose = () => {};
  export let open = true;

  let data = null;
  let busy = true;
  let error = "";
  let filter = "all";
  let loadedId = null;

  $: items = data
    ? data.items.filter((item) => filter === "all" || (filter === "unlocked" ? item.unlocked : !item.unlocked))
    : [];
  $: percent = data && data.total ? Math.round((data.unlocked / data.total) * 100) : 0;

  $: if (open && game?.id && loadedId !== game.id) {
    loadedId = game.id;
    load();
  }
  $: if (!open) loadedId = null;

  async function load(silent = false) {
    const id = game.id;
    if (!silent) {
      busy = true;
      error = "";
    }
    try {
      const next = await invoke("game_achievements", { id });
      if (game?.id !== id) return;
      data = next;
      error = "";
    } catch (e) {
      if (!silent) error = String(e);
    } finally {
      if (game?.id === id) busy = false;
    }
  }

  onMount(() => {
    let alive = true;
    let stop = null;
    listen("achievements-updated", (event) => {
      if (open && game?.id === event.payload) load(true);
    }).then((unlisten) => {
      if (alive) stop = unlisten;
      else unlisten();
    }).catch(() => {});
    return () => {
      alive = false;
      stop?.();
    };
  });

  function iconOf(item) {
    return item.unlocked ? item.icon ?? item.icon_gray : item.icon_gray ?? item.icon;
  }

  function titleOf(item) {
    return item.hidden && !item.unlocked ? $t("detail.achievements.hidden") : item.title;
  }

  function descOf(item) {
    return item.hidden && !item.unlocked ? $t("detail.achievements.hiddenHint") : item.description;
  }

  function dateOf(timestamp) {
    return new Date(timestamp * 1000).toLocaleDateString($locale || undefined, {
      year: "numeric",
      month: "short",
      day: "numeric",
    });
  }
</script>

{#if open}
<div
  class="modal-backdrop"
  onclick={(e) => {
    if (e.target === e.currentTarget) onClose();
  }}
  data-gamepad-action="back"
  data-gamepad-label={$t("common.close")}
  transition:modalBackdrop
>
  <div
    class="modal glass achievements-modal has-head"
    in:modalPanelIn out:modalPanelOut
    role="dialog"
    aria-modal="true"
    aria-label={$t("detail.achievements.dialogTitle", { values: { name: game.title } })}
    tabindex="-1"
  >
    <header class="ach-dialog-head">
      <div class="ach-dialog-title">
        <span class="ach-dialog-icon"><Icon name="trophy" size={22} /></span>
        <div>
          <h3>{$t("detail.achievements.title")}</h3>
          <p>{game.title}</p>
        </div>
      </div>
      <button class="modal-close ach-close" data-gamepad-skip onclick={onClose} aria-label={$t("common.close")} title={$t("common.close")}>
        <Icon name="close" size={18} />
      </button>
    </header>

    <div class="ach-body">
      {#if busy}
        <p class="side-hint ach-loading"><Spinner size={14} />{$t("detail.achievements.loading")}</p>
      {:else if error}
        <p class="side-hint">{$t("detail.achievements.error")}</p>
        <button class="ghost" onclick={load}>{$t("detail.achievements.retry")}</button>
      {:else if !data?.total}
        <p class="side-hint">{$t("detail.achievements.empty")}</p>
      {:else}
        <div class="ach-summary">
          <div
            class="ach-progress"
            aria-label={$t("detail.achievements.progressLabel")}
            role="progressbar"
            aria-valuenow={percent}
            aria-valuemin="0"
            aria-valuemax="100"
          >
            <span style={`width:${percent}%`}></span>
          </div>
          <span class="ach-count">
            {$t("detail.achievements.progress", { values: { unlocked: data.unlocked, total: data.total } })}
          </span>
        </div>

        <div class="ach-filters">
          {#each ["all", "unlocked", "locked"] as option}
            <button class:active={filter === option} onclick={() => (filter = option)}>
              {$t(`detail.achievements.filter.${option}`)}
            </button>
          {/each}
        </div>

        {#if items.length}
          <ul class="ach-list">
            {#each items as item (item.id)}
              <li class="ach-item" class:unlocked={item.unlocked}>
                <div class="ach-icon">
                  {#if iconOf(item)}
                    <img src={iconOf(item)} alt="" loading="lazy" onerror={(e) => (e.currentTarget.style.display = "none")} />
                  {:else}
                    <Icon name="trophy" size={20} />
                  {/if}
                </div>
                <div class="ach-text">
                  <strong>{titleOf(item)}</strong>
                  {#if descOf(item)}
                    <p>{descOf(item)}</p>
                  {/if}
                  {#if item.unlocked && item.unlocked_at}
                    <small>{$t("detail.achievements.unlockedAt", { values: { date: dateOf(item.unlocked_at) } })}</small>
                  {/if}
                </div>
                <span class="ach-state">
                  {item.unlocked ? $t("detail.achievements.unlocked") : $t("detail.achievements.locked")}
                </span>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="side-hint">{$t("detail.achievements.noneFiltered")}</p>
        {/if}
      {/if}
    </div>
  </div>
</div>
{/if}

<style>
  .achievements-modal {
    width: min(760px, 94vw);
    height: min(720px, 86vh);
    max-height: 86vh;
    padding: 0;
  }

  .ach-dialog-head {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 18px 20px 14px;
  }

  .ach-dialog-title {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .ach-dialog-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 42px;
    height: 42px;
    flex: 0 0 auto;
    border-radius: 12px;
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
  }

  .ach-dialog-title h3 {
    margin: 0;
    font-size: 18px;
    line-height: 1.2;
  }

  .ach-dialog-title p {
    margin: 2px 0 0;
    overflow: hidden;
    color: var(--muted);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ach-close {
    flex: 0 0 auto;
  }

  .ach-body {
    flex: 1 1 auto;
    min-height: 0;
    padding: 14px 20px 16px;
    overflow: auto;
  }

  .ach-loading {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  .ach-summary {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 12px;
  }

  .ach-summary .ach-progress {
    flex: 1;
    margin: 0;
  }

  .ach-count {
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
  }

  .ach-progress {
    height: 6px;
    overflow: hidden;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
  }

  .ach-progress span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
    transition: width 0.25s ease;
  }

  .ach-filters {
    display: flex;
    gap: 6px;
    margin-bottom: 10px;
  }

  .ach-filters button {
    padding: 5px 10px;
    border: none;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.06);
    color: var(--muted);
    font: inherit;
    font-size: 11px;
    cursor: pointer;
  }

  .ach-filters button:hover {
    color: var(--text);
  }

  .ach-filters button.active {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    color: var(--text);
  }

  .ach-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0 4px 0 0;
    list-style: none;
  }

  .ach-item {
    display: grid;
    grid-template-columns: 44px 1fr auto;
    align-items: center;
    gap: 10px;
    padding: 8px;
    border-radius: 10px;
    background: rgba(255, 255, 255, 0.04);
  }

  .ach-item.unlocked {
    background: rgba(255, 255, 255, 0.07);
  }

  .ach-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    overflow: hidden;
    border-radius: 8px;
    background: rgba(0, 0, 0, 0.35);
    color: var(--muted);
  }

  .ach-icon img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .ach-item:not(.unlocked) .ach-icon img {
    filter: grayscale(1);
    opacity: 0.55;
  }

  .ach-text {
    min-width: 0;
  }

  .ach-text strong {
    display: block;
    font-size: 13px;
    line-height: 1.3;
  }

  .ach-text p {
    margin: 2px 0 0;
    color: var(--muted);
    font-size: 12px;
    line-height: 1.4;
  }

  .ach-text small {
    display: block;
    margin-top: 4px;
    color: color-mix(in srgb, var(--accent) 75%, var(--muted));
    font-size: 11px;
  }

  .ach-state {
    color: var(--muted);
    font-size: 10px;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    white-space: nowrap;
  }

  .ach-item.unlocked .ach-state {
    color: var(--accent);
  }
</style>
