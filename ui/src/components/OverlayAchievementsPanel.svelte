<script>
  import { onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { locale, t } from "../lib/i18n";
  import Icon from "./Icon.svelte";
  import Spinner from "./Spinner.svelte";

  export let game;

  let data = null;
  let busy = true;
  let error = "";
  let filter = "all";
  let loadedId = null;
  let mounted = true;

  $: items = data
    ? data.items.filter((item) => filter === "all" || (filter === "unlocked" ? item.unlocked : !item.unlocked))
    : [];
  $: percent = data && data.total ? Math.round((data.unlocked / data.total) * 100) : 0;

  $: if (game?.id && loadedId !== game.id) {
    loadedId = game.id;
    data = null;
    error = "";
    filter = "all";
    load(false);
  }

  async function load(silent = true) {
    if (!game?.id) return;
    if (!silent || !data) busy = true;
    if (!silent) error = "";
    try {
      const next = await invoke("game_achievements", { id: game.id });
      if (!mounted || loadedId !== game.id) return;
      data = next ?? null;
      error = "";
    } catch (e) {
      if (!mounted || loadedId !== game.id) return;
      if (!silent || !data) error = String(e);
    } finally {
      if (mounted) busy = false;
    }
  }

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

  const stop = listen("achievements-updated", (event) => {
    if (event.payload === game?.id) load(true);
  });
  const timer = setInterval(() => load(true), 4000);

  onDestroy(() => {
    mounted = false;
    clearInterval(timer);
    stop.then((unlisten) => unlisten()).catch(() => {});
  });
</script>

<section class="side-section ach-overlay">
  <h4><Icon name="trophy" size={16} />{$t("overlayMenu.achievementsHeading")}</h4>
  <p class="side-hint">{$t("overlayMenu.achievementsIntro")}</p>
  {#if busy && !data}
    <p class="side-hint ach-loading"><Spinner size={14} />{$t("detail.achievements.loading")}</p>
  {:else if error && !data}
    <p class="side-hint">{$t("detail.achievements.error")}</p>
    <button class="ghost" onclick={() => load(false)}>{$t("detail.achievements.retry")}</button>
  {:else if !data?.total}
    <p class="side-hint">{$t("detail.achievements.empty")}</p>
  {:else}
    <div class="ach-summary">
      <div
        class="ach-progress"
        role="progressbar"
        aria-label={$t("detail.achievements.progressLabel")}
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
                <Icon name="trophy" size={18} />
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
</section>

<style>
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

  .ach-count {
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
  }

  .ach-progress {
    flex: 1;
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
    grid-template-columns: 40px 1fr auto;
    align-items: center;
    gap: 10px;
    padding: 7px;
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
    width: 40px;
    height: 40px;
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
    font-size: 12.5px;
    line-height: 1.3;
  }

  .ach-text p {
    margin: 2px 0 0;
    color: var(--muted);
    font-size: 11.5px;
    line-height: 1.4;
  }

  .ach-text small {
    display: block;
    margin-top: 4px;
    color: color-mix(in srgb, var(--accent) 75%, var(--muted));
    font-size: 10.5px;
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
